//! The route table, and the handlers that fill it (0.11.0).
//!
//! Two problems this file exists to solve, both consequences of the API having
//! been written once — alongside subchats — and never revisited:
//!
//! - **Drift.** Every release since added Tauri commands and no routes, and
//!   nothing failed when it did. [`COVERAGE`] pairs every command with either
//!   the route that reaches it or an explicit reason it is GUI-only, and a test
//!   checks the pairing against `lib.rs` and against [`ROUTES`]. Adding a
//!   command without deciding either way is now a build failure.
//! - **Duplication.** Handlers call the Tauri command functions rather than
//!   re-implementing them in SQL. `AppHandle::state()` hands back the same
//!   managed `AppState` the GUI uses, so a route and a button cannot behave
//!   differently — which is the other way an API rots.
//!
//! [`ROUTES`] is also served as `GET /api/routes`, so the surface is
//! discoverable without reading Rust and the README's table cannot silently
//! disagree with the app.

use super::{ApiError, ApiResult, ApiState};
use crate::commands;
use crate::state::AppState;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{Emitter, Manager};

/// One route, as `GET /api/routes` reports it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RouteDef {
    pub method: &'static str,
    pub path: &'static str,
    /// One line, written for someone who has never read this file.
    pub description: &'static str,
    /// False only for `/api/health` and `/api/routes`, which have to be
    /// answerable by a caller who is trying to work out why nothing else is.
    pub auth: bool,
}

const fn r(method: &'static str, path: &'static str, description: &'static str) -> RouteDef {
    RouteDef { method, path, description, auth: true }
}

const fn open(method: &'static str, path: &'static str, description: &'static str) -> RouteDef {
    RouteDef { method, path, description, auth: false }
}

/// Bumped whenever a route is added, removed or changes shape, so a caller can
/// tell "the app is older than my script" from "my script is wrong".
pub const ROUTE_SET_VERSION: u32 = 28;

pub const ROUTES: &[RouteDef] = &[
    // Discovery — deliberately unauthenticated. A caller debugging a broken
    // setup cannot be asked to authenticate to find out that its token is the
    // thing that is wrong.
    open("GET", "/api/health", "Whether the API is enabled, bound, answering, and whether your token was accepted; also this machine's name (`machine`) and the address your request came from (`clientAddress`)"),
    open("GET", "/api/routes", "Every route this build serves, with a one-line description; ?q=word keeps those whose path or description has it (?q=trigger, ?q=goal)"),
    open("POST", "/api/pair", "Redeem a pairing code shown on the desktop for a per-device token ({code, name?, platform?}). Refused through app_control"),
    open("POST", "/api/pair/request", "Ask a waiting desktop to show a pairing code for this device ({name?, platform?}). Refused unless somebody armed it there."),
    open("POST", "/api/hooks/:id", "A trigger's webhook: no bearer token, its own ?token= (or X-Hook-Token header) instead. The body (up to 1 MB) is the event: {{body}} the text, {{json.field}} when it is JSON. Answers only this computer, the network and Tailscale unless the trigger's config.public is on. A call made again with the same Idempotency-Key (or webhook-id) header and the same body within a day answers the first one's run, unless that failed → 202 {runId}; 404 for a wrong id or token"),

    // Providers & zones
    r("GET", "/api/providers", "Configured model providers. An agent reads a set apiKey as \"(hidden: set)\""),
    r("POST", "/api/providers", "Create or update a provider: {id?, name, baseUrl, apiKey?, defaultModel?, maxParallel?}. From an agent, apiKey left out or \"(hidden: set)\" keeps the stored key (\"\" clears it), and a new baseUrl needs its own apiKey; the user is always asked before an existing provider gets another address. maxParallel is how many model requests unattended runs (schedules, triggers, goal workers) may have open on it at once, the rest wait (\"Waiting for <provider>\" in the run's events and the goal item's note): absent keeps it, null = by address (1 for a local or private address, else no limit), 0 = no limit, n = n. Your own chats are never queued. `updatedAt` (optional): the one you read; 409 \"stale: …\" and nothing saved when it was changed or deleted since. Left out, it is written over"),
    r("DELETE", "/api/providers/:id", "Delete a provider"),
    r("GET", "/api/providers/:id/models", "Models the provider advertises; 502 when it can't be reached or answers an error"),
    r("GET", "/api/zones", "Your zones. ?all=true adds those that belong to one chat ({chatId}; see POST /api/chats/:id/models)"),
    r("POST", "/api/zones", "Create or update a zone. Its `toolsEnabled` (a JSON array as a string) lists tool group ids (file_system, shell_exec, …) and MCP tool ids; a name that is neither is refused with 400, listing the groups. Its `toolConfig` (a JSON string) takes `{\"file_system\": {\"line_numbers\": true}}` (the `read` tool numbers its lines like `cat -n`; absent follows the app setting `readLineNumbers`, on) and `\"edit_form\": \"flat\" | \"multi\" | \"auto\"` (multi, the default, offers `edit` with its `edits` array; flat offers only one path/old_text/new_text change per call; auto is flat for a Haiku model), `\"research\": \"always\"` to make every message to the zone a deep research run, as `/research` does for one message, and `\"agents\": \"auto\" | \"on_request\"`: on_request offers no sub-agent, teamwork or ask_zone tools and no Leader prompt section unless a message asks (`/agents`, or words like \"use sub-agents\"); leader zones and chats with a Multizone roster are exempt. A zone without the key follows app_settings `agentsDefault` (\"auto\" by default; PATCH /api/settings/app_settings). `\"lead\": {\"providerId\"?, \"model\"?, \"maxConsults\"?}` (leader and worker, off without the key) gives the zone a `consult_lead` tool: a lead on that provider and model (default the zone's provider, then that provider's default model) answers in a few lines after its plan, before its final answer, and by itself when the loop guard warns, at most maxConsults (default 4) times a turn. Each consult is a `consult_lead` tool call in GET /api/chats/:id/messages, its result `{lead, point, question, answer, usage: {promptTokens, completionTokens, costUsd}}`. `\"shell_sandbox\": \"unattended\" | \"always\" | \"off\"` runs bash, execute_code and terminal_* under the macOS shell sandbox (writes only in the project, chat folders, temp and tool caches; no reading of places with saved keys): unattended is on for scheduled runs, compete and their sub-agents; no key follows app_settings `shellSandbox` (\"unattended\" by default). A sandboxed result has `\"sandbox\": \"on\"`, and `sandbox_blocked` when a write was refused. `\"nudge_ask\": \"unattended\" | \"always\" | \"off\"`: when a reply with no tool call only asks leave (\"Shall I go ahead and edit the file?\") or describes what it would do, the run sends it back once to do it, in unattended runs (scheduled, goal, compete, sub-agents, API waits) by default; \"always\" also does so when the user's message was an instruction; \"off\" never. `\"tools_on_demand\": false` sends every tool group in full; true (or no key, following app_settings `toolsOnDemand`, on) sends the browser, terminal, render_graph, boards, schedule, google, app_control and smart_crawl groups as one line each in a `load_tools` function until the model loads one for the chat (docs/TOOLS_ON_DEMAND.md); CLI zones always get every tool. `\"mcp_tool_search\": \"off\" | \"auto\" | \"always\"` (default auto): when the zone's MCP tool definitions pass min(5% of the model's window, 8k tokens) (auto) or always, they go out as names by server plus one `tool_search` function (words, or `select:a,b`); found tools are loaded for the chat, and a call to a held-back one runs at once if its arguments are valid, else returns its schema. `\"secrets\": [names]` is which saved secrets the zone may use; app_control may not change that list or the zone's approval rules: leave them out and they stay. app_control may lower a zone's maxTokens, never raise or remove it (a write replaces the whole zone, so send it along). app_control may not take `\"read_only\": true` off a zone; send it along. app_control: a fallbackZoneId with rules as strict as the zone's own (a zone's rules are looser than another's where it asks the user less, refuses less, isn't read-only, or may use more saved secrets or write longer answers; which tools it has doesn't count). `updatedAt` (optional): the one you read; 409 \"stale: …\" and nothing saved when it was changed or deleted since. Left out, it is written over"),
    r("GET", "/api/thinking-profile", "How `model` (on `providerId`) is asked to think: control, levels, a note"),
    r("DELETE", "/api/zones/:id", "Delete a zone. Not through app_control where what uses it would go on under looser rules (it asks the user less, refuses less, isn't read-only, or may use more saved secrets or write longer answers)"),
    r("POST", "/api/zones/:id/keep", "Keep a zone that belongs to one chat (a model asked side by side): it joins your zones, and still answers there"),
    r("GET", "/api/zone-fallbacks", "Zones that failed over and are standing down behind their fallback, with the background probe's progress (probes, lastProbeAt, lastProbeError, nextProbeAt). A zone leaves the list when its provider answers a probe"),
    r("POST", "/api/zones/:id/sandbox-allow", "Allow a folder for this zone's sandboxed shell runs (bash, execute_code, terminal_*; wsl_exec on Windows) to write in: {path (absolute; not the home folder or wider), remove?: true to take it back} → {zoneId, allowed: [paths]}. Stored as toolConfig `shell_sandbox_allow`, so POST /api/zones with the zone's toolConfig can set the same list. From an agent a new folder needs the user's yes on a card, and is refused in a sandboxed or unattended run. A sandboxed result whose write was refused names the folder (`sandbox_allow_folder`)"),
    r("POST", "/api/zones/:id/probe", "Ask a down zone's provider now rather than at the next scheduled probe → {zoneId, back}"),
    r("POST", "/api/zones/:id/return", "Stop answering with a zone's fallback without asking its provider first; its next turn tries it again → {zoneId, wasDown}"),
    r("GET", "/api/zone-library", "Zone library entries, curated and saved. One that came from a file or a link (no savedHere) is given as it would install: without the approval rules and shell_sandbox that are looser than the user's, and runsCode says what was left out and that it has tools that run commands or change files, as POST /api/packs/preview does; texts [{name, text}] are its instructions and tool settings, whole"),
    r("POST", "/api/zone-library", "Create or update a library entry. savedHere: true marks one saved from a zone on this computer, which keeps its rules; not through app_control → the entry as GET gives it"),
    r("POST", "/api/zone-library/link", "The text at a zone's web link, as \"Add zones\" reads it: {url} → {text}; add it with POST /api/zone-library. 8 MB at most; a redirect may not lead to this computer or its network. Not for app_control: an agent reads the web with its own tools"),
    r("DELETE", "/api/zone-library/:id", "Delete a library entry"),

    // Projects & tags
    r("GET", "/api/projects", "All projects, archived ones included (archivedAt is set on them). ?archived=true: only those; ?archived=false: the rest"),
    r("GET", "/api/projects/schema", "What a project write accepts: every field, the allowed icons, preset colours, zones, approval keys, and an example"),
    r("POST", "/api/projects", "Create a project ({name, icon, accentColor, directory, defaultZoneId, contextSnippet, approvals, spendLimit, ...}; see /api/projects/schema), or update one by id. A body from GET /api/projects/:id is accepted as it is: its read-only fields (kb*, archivedAt, createdAt) are ignored; send `archived` to archive. `updatedAt` (optional): the one you read; 409 \"stale: …\" and nothing saved when it was changed or deleted since. Left out, it is written over. app_control may give a new project a spendLimit up to the limit in app_settings maxSessionTokens, and lower one, never raise or remove it"),
    r("GET", "/api/projects/:id", "One project"),
    r("PATCH", "/api/projects/:id", "Change some of a project's fields; absent fields are kept, null clears one. {archived: true} takes it and its chats out of the lists, keeping everything; false brings it back. `review` sets the project's reviewer ({enabled, providerId?, model?}; null follows app_settings reviewDefault) — see GET /api/chats/:id/reviews. A GET body works too: its read-only fields are ignored, and its `updatedAt` holds as in POST. app_control may lower spendLimit, never raise or remove it; a refused write saves none of its fields. app_control: a defaultZoneId with rules as strict as the one it replaces"),
    r("POST", "/api/projects/:id/restore", "Undo: bring back a project deleted with ?undoSeconds=, while the time lasts: the chats that went with it come back, or, where they were kept, those not filed elsewhere since are in it again, as are its boards and automations. Not through app_control"),
    r("DELETE", "/api/projects/:id", "Delete a project (?deleteChats=true also deletes its chats, which are otherwise kept outside any project; with ?undoSeconds= (up to 300) what is deleted is out of everything at once and really deleted after that time, or brought back by POST /api/projects/:id/restore). Not through app_control while its approval rules are stricter than the app's, or chats that would stay behind have a lower token limit from it"),
    r("GET", "/api/tags", "All tags"),
    r("POST", "/api/tags", "Create or update a tag ({id?, name, color?, contextSnippet?}). `updatedAt` (optional): the one you read; 409 \"stale: …\" and nothing saved when it was changed or deleted since. Left out, it is written over"),
    r("DELETE", "/api/tags/:id", "Delete a tag"),
    r("GET", "/api/chat-tags", "Every chat↔tag link, for building a sidebar"),

    // Chats
    r("GET", "/api/chats", "All chats, most recently updated first, archived ones included. ?archived=true: only those out of the lists (archived themselves, by their project, or under an archived chat); ?archived=false: the rest"),
    r("GET", "/api/search", "Search every message of every chat (?q=)"),
    r("GET", "/api/brain", "Everything (the second brain): {enabled, sources: {chat|board|memory|file: {documents, chunks}}, pendingChanges (change-log rows not yet read), readTo (how far that log has been read), embedding: {providerId, model} | null, embeddingNote (why a set model is not used: Everything only embeds with a model on this computer or its network), localProviders (the ids of the providers it can embed with), search: \"keyword\" | \"keyword and meaning\", waitingForVectors, extract, facts: {decision, todo}, optedOut: {chats, projects}, extractOlder, olderChatsUnread (older chats not yet read)}. Set with app_settings `brain` {enabled (true), embedProviderId?, embedModel? (a local embedding model; none: keyword search), extract (true: decisions and to-dos are read out of chats quiet for quietMinutes (10), at most perHour (20) chats an hour), extractProviderId?, extractModel? (none: each chat's own provider on its side model), extractOlder (false: only chats active in the last 14 days and new ones are read; true reads older ones too, at perHour, by each chat's own model or extractModel; older chats stay searchable either way)} via PATCH /api/settings/app_settings. Indexes top-level chats, boards (title, page names, item text, the text of placed PDFs), memories, and searches project folders and the global knowledge base by keyword; locked chats never, and opted-out chats and projects not"),
    r("GET", "/api/brain/search", "Search Everything (?q=&kinds=chat,board,memory,file&from=&to= (ms)&projectId=&sort=relevance|date&limit=, default 20, max 200&entities=Sam,shed (ids or names of people and topics from /api/brain/entities; each must be in or name the passage; unknown: 400)). No q: the newest passages first (a timeline). Each hit: {kind, sourceId, title, ref (a chat's message id or a board's item id, where to open it), at, text (a line or two in plain words from the best place in it), marks (the words in title and text that matched), projectId, path (a file's)}"),
    r("POST", "/api/brain/ask", "Ask Everything a question ({question, entities?: [person or topic names or ids] (answers only from what they are in)}): {answer (citing [n]; null with a note when no model can answer, and `error` when it failed), sources: [{n, kind (decision|todo|chat|board|memory|file), sourceKind, sourceId, ref, title, at, text, path?}]}. Decisions and to-dos come first. The answer is written by app_settings brain.extractProviderId/extractModel, else the base zone's (or first zone's) provider on its side model"),
    r("POST", "/api/brain/refresh", "Read the change log now ({full?: true} empties the index and reads everything again): {changed, extracted, seq, errors}. It also runs by itself every 30 s"),
    r("GET", "/api/brain/facts", "Decisions and to-dos taken from chats, email and meeting notebooks, newest first (?kind=decision|todo&q=words): [{id, kind, text, chatId, chatTitle, messageId, at, mailId (from an email), boardId (from a notebook on that board: chatId is empty, chatTitle its name, messageId what opens it)}]"),
    r("DELETE", "/api/brain/facts/:id", "Delete a wrong decision or to-do, for good: reading its chat again does not bring it back"),
    r("POST", "/api/brain/optout", "Leave a chat or a project out of Everything, or let it back in ({kind: chat|project, id, excluded}). Leaving out removes its passages and facts at once"),
    r("GET", "/api/brain/mail", "Mailboxes that can be put in Everything (email is off until opted in): [{id (imap:<automation id> | gmail), kind, label, via, defaultFolder, enabled, folder, fromDate (ms), facts, indexed, error, syncedAt}]. IMAP mailboxes are the accounts of your New email (IMAP) automations (password from the keychain); Gmail needs Google connected (Settings → Connections, Gmail & Calendar)"),
    r("POST", "/api/brain/mail/sources", "Opt a mailbox in or out (through app_control: out, or less of it) ({id, enabled, folder? (IMAP folder or Gmail label; default INBOX / all mail), fromDate? (ms; older mail is not indexed), facts? (decisions and to-dos may be read out of its mail; needs app_settings brain.extractProviderId)}). Out removes its mail from search, the read view and the facts at once; a changed folder or date starts over. Mail is fetched 40 messages per mailbox per 30 s pass; subject, sender, date, body and small text/PDF attachments are indexed as kind `email` (search ?kinds=email)"),
    r("GET", "/api/brain/mail/:id", "One indexed email (a search hit's sourceId): {id, subject, from, to, at, folder, body, attachments: [{name, text}], sourceId}"),
    r("GET", "/api/brain/entities", "People and topics found in Everything (?kind=person|topic&q=words&hidden=true lists the hidden&all=true also lists topics seen in only one source: by default those are left out unless renamed or merged): [{id, kind, name, hidden, aliases, emails, sources (chats, emails and notebooks they are in), lastAt}], most mentioned first. Found in the same background pass as decisions, so only while app_settings brain.extract is on, by the same model and the same 14-day rule: people named in a chat (by the model), guests of a shared chat, senders and recipients of opted-in mail, named notebook speakers; topics named by the model. The same email is one person; a bare first name joins the one person who has it. Nothing from a locked or left-out chat"),
    r("GET", "/api/brain/entities/:id", "One person's or topic's page: {id, kind, name, hidden, aliases, emails, facts (their decisions and to-dos, as /api/brain/facts), chats, boards, emailsList, other (memories, files): each [{kind, sourceId, title, ref, at, text}] newest first, notebookLines: [{notebookId, boardId, title, speaker, text, start (ms), at}]}"),
    r("PATCH", "/api/brain/entities/:id", "Rename ({name}: kept when a longer name is found later; refused if it is another person's or topic's: merge instead) or hide / show ({hidden}) a person or topic"),
    r("POST", "/api/brain/entities/:id/merge", "Merge this person or topic into another of its kind ({into}): its names, emails and mentions move, and what is found under those names later joins it"),
    r("GET", "/api/runs", "Every saved parameterised run"),
    r("POST", "/api/runs", "Create or update a saved run; every {{blank}} in the template not already a parameter is added as a required one"),
    r("DELETE", "/api/runs/:id", "Delete a saved run"),
    r("GET", "/api/schedules", "Every scheduled run. countsTowards {id, name, dailyCapUsd, spentTodayUsd, unpriced}: the automation whose daily cap what it spends counts towards, because that one's agent made it. A dailyCapUsd the user gives it (POST /api/triggers) is its own instead"),
    r("POST", "/api/schedules", "Create or update a scheduled run. app_control: not in a project (or outside every one) or on a zone with looser rules (it asks the user less, refuses less, isn't read-only, or may use more saved secrets or write longer answers), or a higher token limit, than the chat it is asked from"),
    r("DELETE", "/api/schedules/:id", "Delete a scheduled run. app_control: not while a run of it is going, where a daily cap holds it"),
    r("POST", "/api/schedules/:id/run", "Fire a scheduled run now"),
    r("GET", "/api/triggers", "Every trigger (docs/TRIGGERS.md): {id, name, kind: folder|webhook|schedule|imap|gmail|calendar|github, zoneId, projectId, prompt, runName, config, steps, missing (what it still needs before it can be turned on or run; null: nothing), enabled, maxPerHour, retries, backoffSeconds, carryOn, catchUp, dailyCapUsd (null: no cap), spentTodayUsd (with the schedules its agents made), unpriced (some of it has no price, so it cost more, and the cap can't count the rest), countsTowards (a schedule with ?all=true: {id, name, dailyCapUsd, spentTodayUsd, unpriced} of the automation whose daily cap it counts towards), hookPath (webhooks: POST there, token included), hasPassword (imap, github), nextRunAt (schedule), lastFiredAt, lastError}"),
    r("POST", "/api/triggers", "Create or update a trigger: {id?, name, kind, zoneId?, projectId?, prompt (a template: {{field}} or {{a.b}} from the event, {{event}} for all of it, {{previous}} in a step; empty with steps: no run of its own, the first step comes straight after what sets it off), runName? (a short name for that run), unfinished? (true: save it although something is still missing, switched off; `missing` in the answer says what), config (a key its kind does not read, like intervalMinute, is refused with 400 naming it and the closest valid one; one an automation already stores is kept, and listed in configWarnings), steps?, chatId? (kind schedule or folder: its own run goes into this chat, on that chat's zones; any other kind is started from outside and opens a new chat each time, so chatId is refused; left out of an update: kept, empty: a new chat), watchChatId? (each run is given the end of this chat; left out: kept, empty: none), enabled?, maxPerHour? (20), retries? (0–5, a failed step is run again after backoffSeconds? (30), doubling each time), dailyCapUsd? (the trigger is paused and you are told once the day's runs have cost this; 0 or none: no cap), carryOn? (a new automation: true when left out; an update left out keeps it; false: a run that a quit, crash or restart cuts off is failed; true: it goes on from its last finished step when MultiZone starts again, and waits and asks first where something with an effect was half done), catchUp? (a new folder, imap, gmail or github automation: 5 when left out, else 0: off; an update left out keeps it; n, at most 50: when MultiZone starts again it runs for the newest n of what came while it was closed, the rest is one skipped line in the history; with 0 the usual check finds the recent ones: all of them for imap and calendar, the newest 10 of the last two days for gmail, the newest 20 for github, the rest of those two one skipped line, and for a folder nothing; what came within 20 seconds of a close or a crash always counts; for folder, imap, gmail, github and calendar new; a schedule whose time passed always runs once, and webhook calls are never caught up; a new automation's first look only notes what is already there), password? (imap app password or github token, kept in the keychain; empty keeps it), newToken? (webhook: a new URL), updatedAt? (the one you read: refused with 409 \"stale: …\" when it was changed since)}. config by kind: folder {path, globs: [\"*.pdf\"], events: [created, changed], debounceMs: 2000, recursive}; webhook {public: false — true lets calls from outside this computer, the network and Tailscale in, e.g. through a tunnel}; schedule {repeat: interval|daily|weekly|once, intervalMinutes, timeOfDay HH:MM, weekdays [0=Sun], runAt (ms: when once runs, or interval first does), waitForPlan (true: waits while the plan's weekly use is over the user's limit)}; imap {host, port (993), tls (true), username, folder (INBOX), from, subject, pollMinutes (5)}; gmail {query, pollMinutes}; calendar {mode: soon|new, minutesBefore (15), calendarId (primary), pollMinutes; or icsUrl: a link (https; http or webcal are asked over https first, and in the open when that has no calendar) or full file path of an .ics feed, no sign-in: always mode soon, a run starts minutesBefore each event, once per event or repeat; checked at least every minutesBefore; fields {{title}} {{start}} {{end}} {{location}} {{description}} {{minutesAway}} {{allDay}}}; github {repo: owner/name, event: issue|pr|label|comment, label (event label), word (event comment), pollMinutes; needs password = a token; the first check only notes what is there; fields {{kind}} {{number}} {{title}} {{body}} {{url}} {{author}} {{labels}} {{label}} {{repo}}}. steps (at most 8, and 8 splits, after the run, which is step 1): {type: approval, message} waits for POST /api/trigger-runs/:id/answer and tells the phone; {type: run, zoneId?, prompt, retries?} runs another zone with {{previous}} = the last answer that ran and {{steps.N}} = step N's answer. Any step may carry if: {type: contains|notContains, text, step?} (the answer of step N, default the previous one, is searched case-insensitively) or {type: model, question, step?} (the cheapest model says yes or no): a step whose condition fails is skipped and the run goes on. In `if`, step: 0 looks in what set it off. {type: split, if: {…}} asks its `if` and sends the run one of two ways. Any step may carry name (at most 80 characters), id (its lasting name: letters, numbers, - and _, its own; made for you once one step has one; run history, places and arrows on a board hold on to it) and, a run step, ask: a message; the run waits for the user's yes before that step. after: [{step, answer?: yes|no}] says what a step follows: earlier steps by number (0: what set it off), of a split with the answer it follows; left out, the step before it. Two steps after the same one run at the same time; a step after several waits until each of those paths is over and runs if at least one came through: a way the run didn't take is not waited for and gives nothing, and {{previous}} is the answers of the paths that came, one after the other. A step that fails or is turned down ends its own path; what follows it doesn't run, another path finishes. Runs are unattended and autonomous: the zone's own tools and approval rules, the shell sandbox on by default. An agent's write names only these fields, and may lower a daily cap but never raise or remove one, nor open a webhook to the internet (config.public). Example: {\"name\":\"New scans\",\"kind\":\"folder\",\"zoneId\":\"<zone id>\",\"prompt\":\"Summarise {{name}}\",\"config\":{\"path\":\"/abs/folder\",\"globs\":[\"*.pdf\"]},\"dailyCapUsd\":2,\"steps\":[{\"type\":\"approval\",\"message\":\"Carry on?\"}]}. app_control does not move one that is on to a project or zone with looser rules (it asks the user less, refuses less, isn't read-only, or may use more saved secrets or write longer answers), or a higher token limit, nor change what it does where the rules are looser than in the chat it is asked from"),
    r("DELETE", "/api/triggers/:id", "Delete a trigger, its history and its stored password; the chats of a run that is going are stopped. The schedules its agents made keep its daily cap, one for all of them. app_control: not while a run of it is going, where a daily cap holds it"),
    r("POST", "/api/triggers/:id/enabled", "Pause ({enabled: false}) or resume ({enabled: true}) a trigger. Turning one on is the user's: app_control may pause one, never turn one on"),
    r("POST", "/api/triggers/:id/board", "Show an automation on a board (The Grid, step 8): {board? (its id; \"new\" or none: a new board named after it), x?, y?, page? (1-based)}. Puts the board item {t: \"auto\", trigger, x, y, w, h, np?}: a frame of nodes read left to right (what sets it off, the first run, each step as its zone and prompt, splits, approvals), what follows what as wires. Only the trigger's id is stored, and once a node is moved its place in `np` ({node: [x, y]} inside the frame; nodes are on, s1 (the first run) and each step's id (s2, s3… where it has none)): the trigger stays what it does, so this board and the Automations list never disagree. The latest run shows on it: the working node teal with the line into it lit, done ones grey, a failed one amber with Retry (POST /api/trigger-runs/:id/retry); the last runs are dots. An arrow from a step node (`a` the frame's id, `ap` the node) into a chat card, connected, hands that step's latest answer to the chat's next message; while the automation is on, each run sends that step's answer into the chat as it finishes, inside the automation's daily cap. Guests, public links, live sharing, joined apps and the board's own chat get the frame as an empty {t: \"chat\", chat: \"\"} box. 201 {board, item, made (a new board)}; 404 for an automation or board that isn't there"),
    r("POST", "/api/triggers/:id/fire", "Run an automation now, never capped: {event? (fills the prompt's fields), ask? (true: Run once, as in the flow editor: it acts for real, and asks the user before every tool call that sends, writes or runs a command, whatever its zones may do unasked)} → {runId}. 400 while something is `missing`. Not for agents: running one is the user's"),
    r("GET", "/api/trigger-runs", "Run history, newest first: [{id, triggerId, triggerName, firedAt, source (what set it off), event, status: running|waiting|done|failed|rejected|skipped|stopped, step, chatId (the run's chat), output (the last answer, cut), error, costMicros (the run's chats), unpriced (some of what it used has no price, so it cost more; also on a step and a try), steps: [{type, id?, status: done|failed|skipped|running|retrying|waiting|approved|rejected|stopped|cut_off|later (not come to yet)|off (the run went the other way)|none (no run of its own), carried? (times it went on after MultiZone closed), canRepeat? (cut_off), chatId?, output?, message?, condition?: {type, text|question, result}, attempts?: [{chatId, error, costMicros}], costMicros?, at}], waiting: [{step, message, cutOff, canRepeat}] (every step that waits on the user; two paths can wait at once), waitingFor (the first one's message), queuedFor (\"Waiting for <provider>\" while the run is queued behind other runs on its provider), finishedAt}]. ?triggerId= one trigger, ?status=waiting the approvals waiting on the user, ?limit= (50)"),
    r("POST", "/api/trigger-runs/:id/retry", "Run a failed or skipped run again: a failed one goes on from the step that failed, a fresh try of it, a skipped one starts; inside today's spend cap (400 when it is reached) → the run. 409 for any other run, and for the one line that lists what catching up left out. Not for app_control: retrying spends, which is the user's to say"),
    r("POST", "/api/trigger-runs/:id/stop", "Stop a run that is going: the turns of its steps at work, and a step that waits for its next try → the run. What waits for the user's answer still does. 409 when it is over. Not for app_control: stopping a run is the user's to say"),
    r("POST", "/api/trigger-runs/:id/answer", "Answer what a run waits on: {approve: true|false, note?, step? (which one, when two paths wait: its number in `waiting`)} → the run. false ends that path; another path goes on. A step with status cut_off (MultiZone closed in the middle of something that can't simply be repeated; waitingFor says what): approve true goes on without repeating it, with again: true (only where the step says canRepeat) that one call is run again, after its approval if it needs one, and false stops the run. 409 when it isn't waiting. Not for app_control: the answer is the user's"),
    r("GET", "/api/google", "The Google connection (docs/GOOGLE.md): {configured (the googleOAuthClient setting holds a client), connected, email, services: [gmail, calendar], scopes, canDraft (gmail.compose granted: the googleDrafts setting was on at the last Connect), connectedAt, signingIn, needsReconnect, error, unread (signed in, but the keychain could not be read: why)}"),
    r("POST", "/api/google/connect", "Start a Google sign-in ({services?: [gmail, calendar], open?: true}): a loopback listener waits two minutes for the browser → {authUrl, redirectUri}; open: false leaves opening authUrl to the caller"),
    r("POST", "/api/google/disconnect", "Revoke the Google sign-in and forget its token"),
    r("POST", "/api/connections/find", "Model servers and SearXNG already running on this computer's usual ports (127.0.0.1 only), as [{kind, name, url, models, needsKey}]. The first-run screen asks this by itself; a phone answers []"),
    r("POST", "/api/connections/check", "Try a connection without saving it ({kind: search, url} | {kind: mail, config, password} | {kind: github, repo, token})"),
    r("GET", "/api/secrets", "Saved secrets for tool runs (docs/designs/secrets.md): their names, never values → [\"GITHUB_TOKEN\", …]. A zone may use those named in its toolConfig `secrets` array (none by default); the model writes `<secret:NAME>` in bash (command or env), execute_code, http_request, terminal_start/terminal_write and MCP tool arguments, the value is filled in when the call runs, and every value (and its base64, URL- and JSON-escaped forms) is shown as `<secret:NAME>` in results. A guest's turn never gets values"),
    r("POST", "/api/secrets", "Save a secret or a new value for one: {name (letters, digits, _; upper-cased), value (at least 8 characters; write-only)} → the names. Values go to the Mac's keychain (on other computers, and with MULTIZONE_SECRETS=db: the secrets table, in plain text). Not for app_control: secrets are the user's, in Settings > Secrets"),
    r("PATCH", "/api/secrets/:name", "Rename and/or replace a secret: {rename?, value? (at least 8 characters)} → the names. A rename follows into every zone's `secrets` list. Not for app_control"),
    r("DELETE", "/api/secrets/:name", "Forget a secret (and take it off every zone's list) → the names. Not for app_control"),
    r("GET", "/api/keychain", "Whether macOS lets the app read what it saved in the keychain (secrets, mail passwords, sign-ins) → {refused (how many it refused), waiting (its question is on the screen, unanswered)}. Always 0 and false where secrets are in the database"),
    r("POST", "/api/keychain", "Ask macOS again for each one it refused; its question shows on the computer's screen, and nothing asks again by itself → the same. Takes until it is answered, at most 10 seconds each. Not for app_control"),

    // Live sharing (docs/LIVE_SHARING.md): invite guests to one chat over the network or Tailscale
    r("GET", "/api/chats/:id/share", "The chat's live share: {active, code, path (/guest#code), link (on the bound API address, null when the API server isn't up), onNetwork (false when bound to this computer only), capUsd (a day, for all guests together), spentUsd, unpriced and capped (today, removed guests too), guests: [{id, name, here, spentUsd, unpriced (some use had no price, so the cap couldn't count it)}], people (who's here: {id, name, icon, kind host|guest, typing}), guestTools (what a turn here may use; board_write too for a shared board), public (a public link through Tailscale Funnel is on), publicLink (https://<name>.ts.net:8443/guest#code; then link is it too), networkLink}"),
    r("POST", "/api/chats/:id/share", "Share the chat ({capUsd? a day for all guests together (app_settings shareGuestDailyCapUsd, default 1), hours? the link works for (24)}); on a shared chat, changes it. While shared, every turn gets only the guest-safe tools (app_settings guestTools or a zone's toolConfig.guestTools, never beyond smart_search, web_search, get_current_datetime, render_chart, plot_function, draw_diagram) and no memories. A locked chat is refused. app_control may not start a share → as GET"),
    r("PATCH", "/api/chats/:id/share", "Change the share: {capUsd?, hours?, newCode? (true replaces the code: the old link stops working for anyone who hasn't joined; on a link whose time is up it also starts that time again), public? (true: a public link on the open internet through Tailscale Funnel, guest routes only; 400 with what to do when Tailscale isn't installed, signed in, or Funnel isn't allowed in the tailnet. false, stopping the share, or quitting turns it off)} (POST takes public too). app_control may only narrow a share: fewer hours, a lower cap, a new code (not once the time is up), public false → as GET"),
    r("DELETE", "/api/chats/:id/share", "Stop sharing: every guest's token and the link stop working at once"),
    r("DELETE", "/api/chats/:id/share/guests/:guestId", "Remove a guest: their token stops working and the code changes, so their link is dead → as GET"),
    r("POST", "/api/chats/:id/share/presence", "The host is in the shared chat ({typing?: bool}), for the guests' who's-here line; a minute without it and the host shows as gone"),
    r("PATCH", "/api/chats/:id/share/guests/:guestId", "{canEdit: false} makes a guest view-only (they can't draw on a shared board or ask the agent), true lets them again (not through app_control) → as GET"),
    r("GET", "/api/boards/:id/share", "The board's live share (phase 2): the share of its room chat, as GET /api/chats/:id/share plus chatId and boardId (path /guest/board#code; guests carry canEdit), or {active: false}"),
    r("POST", "/api/boards/:id/share", "Share a board ({capUsd?, hours?, public?}): guests draw on it live with you and ask the agent in its room chat (made on the first share, guest-safe tools, one daily cap for all guests together). Every item gets a `u`, and saves carrying baseRev merge instead of overwriting. app_control may not start one, only narrow it, as PATCH /api/chats/:id/share → as GET"),
    r("DELETE", "/api/boards/:id/share", "Stop sharing the board: every guest is out and the link is dead"),
    r("POST", "/api/boards/:id/share/cursor", "The host's cursor on the shared board ({x, y in board units, pg? page id, sel? the u of each selected item}), shown to the guests"),
    r("GET", "/api/boards/:id/host-ask", "A joined board's host agent (phase 4): the host's room chat as this guest sees it, {busy, spentUsd, capUsd, capped, canEdit, messages} (the host's GET /api/guest/me and /api/guest/messages). Its answer streams as `host-ask` events {boardId, event (the host's stream event: assistant_start, token, tool_call_start, assistant_saved, done, cancelled, error)}, or {boardId, ready: true} when the stream reconnected (read this again). 400 for a board that is not joined"),
    r("POST", "/api/boards/:id/host-ask", "Ask the host's agent from a joined board: {text} → 202, no body. Goes through the host's guest message route, so its limits apply, and a refusal carries the host's own plain words: 409 while the agent is answering; 400 past the daily cap, for a view-only guest, for a /command or an empty text. Not for app_control: it is a turn on the host's computer in the user's name, so they send it (Ask the host's agent, on the board). Your own agent is the board's local chat (Board.joined.chatId)"),
    r("POST", "/api/boards/join", "Join another MultiZone app's shared board (phase 4): {link (its /guest/board#code share link), name} → {boardId, chatId}. This app joins as a guest (only the host's /api/guest/… routes, so its limits apply); the board is a local copy that GET/PATCH /api/boards/:id read and save on the host (409 stale as usual; Board.joined {host, name, chatId, ended, tooBig: why it isn't followed now, or null}), read-only once the share ends. chatId is this app's own chat for the board: its agent draws there with board_write pinned to it, and the guest-safe tools. A command-line agent's zone doesn't answer there. 400 when the board is over this app's own limit (boardMaxMb). A chat link is refused (open it in a browser)"),
    open("GET", "/guest", "The guest's page (open the share's link): name yourself, then the one shared chat, live"),
    open("POST", "/api/guest/join", "A guest joins with an invite code: {code, name, icon?} → 201 {token, guestId, name, icon, chatId, boardId (a shared board's, else null)}. The token works only on /api/guest/… (every other route answers 401)"),
    r("GET", "/api/guest/me", "Guest token only: {chat: {id, title}, me: {id, name, icon}, spentUsd, capUsd, capped, people, theme (the host's colours, mode, backdrop and glass; never their custom CSS or fonts)}"),
    r("PATCH", "/api/guest/me", "Guest token only: {name, icon? (a short word the pages know, src/lib/guestIcons.ts)} changes what I'm called from now on → {id, name, icon}. Messages already sent keep their name. 400 for an empty name, or Host, Agent or You"),
    r("GET", "/api/guest/messages", "Guest token only: the shared chat's user and assistant messages, their text (author, authorId, authorIcon: the guest's, null for the host) and, for an answer, steps: the names of the guest tools it used; attached files, hidden instructions and tool arguments stay with the host"),
    r("POST", "/api/guest/messages", "Guest token only: say something in the shared chat ({text}); the agent answers in the room → 202. 402 past the share's daily cap, 409 while the agent is answering, 429 past 20 a minute, 400 for a /command"),
    r("POST", "/api/guest/typing", "Guest token only: {typing: bool}"),
    r("POST", "/api/guest/key", "Guest token only: {key} the guest's own API key for the provider the chat runs on (GET /api/guest/me says which: keyFor {provider, host}, or keyWhy). Held in memory for the guest's session only, never stored or logged, sent only to that provider; their turns then skip the host's daily cap → {ownKey, keyFor}. 409 when the chat's provider can't take a key (not https)"),
    r("DELETE", "/api/guest/key", "Guest token only: forget the guest's own key; the host pays again, up to the cap"),
    r("GET", "/api/guest/events", "Guest token only (or ?token=): SSE of the shared chat's stream, title and share-presence events, and `theme` when the host changes how the app looks (on a shared board also boards-changed for that board and board-cursor); `ended` when the guest is removed or sharing stops"),
    open("GET", "/guest/board", "A shared board's guest page (open the share's link): name yourself, then draw on the one board live, with everyone's cursors"),
    r("GET", "/api/guest/board", "Guest token of a board share only: as /api/guest/me plus board {id, title, updatedAt, paper, unit, scale, pages, items (each with its u)} and openChats {the u of a chat's box: its chat id}: the boxes whose chats this guest is also a guest of, named only when the X-Guest-Chats header carries those chats' own guest tokens (commas between); read each on /api/guest/messages, /me and /events with its own token"),
    r("PUT", "/api/guest/board", "Guest token of a board share only: save {items, pages?, baseRev (the updatedAt it was merged onto)} → {rev}; 409 when someone saved since (read, merge, save again), 403 when view-only"),
    r("POST", "/api/guest/board/cursor", "Guest token of a board share only: {x, y, pg?, sel?} → everyone sees the guest's cursor and selection"),
    // Goals (docs/GOALS.md): multi-day code goals a lead plans and workers build in git worktrees
    r("GET", "/api/goals", "Every goal, newest first, with itemsTotal, itemsMerged, openCards, openQuestions (of the open cards), spentUsd (what its limit counts: a cost the provider reports, else the tokens at modelPrices), unpriced (some of it has no price, so spentUsd is the least it cost and the limit misses the rest) and `waiting`: why one that should be getting on isn't, or null: {kind: retry (something outside; tried again at until; POST /api/goals/:id/checkin tries at once) | pace (spending evenly up to its deadline) | disk | you (an open question in its cards, the user's to answer), why, since, until (ms, or null)}; a paused or capped goal says so in status, a locked one in locked"),
    r("POST", "/api/goals", "Start a goal: {description, folder (a git folder; for kind general an optional folder to work on a private copy of, changed only by POST /api/goals/:id/apply), title?, baseBranch? (default: the folder's current branch), projectId? (its chats are filed there; default: the project whose folder is the goal's), leadZoneId? (default: the project's zone, else the first with file tools when there is a folder), workerZoneId?, workerModel?, testCommand? (the gate for merging), capUsd? (none = unlimited), deadlineAt? (ms; spend paces linearly to the cap by then), checkinMinutes? (60), maxWorkers? (1-2 for code; for a goal that isn't code up to app setting goalMaxWorkers, default 3, max 12), sandboxed? (true), kind? (code|general: a goal with no folder is general), finishLine?}. An agent must give capUsd and may not raise it later, and starts one only on zones and in a project where the rules (approvals, shell sandbox, read-only, saved secrets, answer length) and token limit are no looser than its own chat's. Example: {\"description\":\"Tidy the docs\",\"folder\":\"/abs/git/repo\",\"capUsd\":5,\"testCommand\":\"npm test\"}. The lead writes the plan, then workers start → the goal as GET /api/goals/:id"),
    r("POST", "/api/goals/estimate", "Estimate a plan before starting it (read-only, from finished items like each one): {kind? (code|general), items: [{title, detail?, model?}], model?, maxWorkers?, capUsd?} → {items: [{lowMs, highMs, lowUsd, highUsd, basis (similar finished items), failShare} or {basis} when fewer than 3 are like it: no number], total: {lowMs, highMs (shared among the workers), lowUsd, highUsd (with the lead's usual share), estimated, of, partial, capLeftUsd, overCap (likely cost above the cap: a warning only)}}. GET /api/goals/:id has the same as `estimate` on the goal and on each unfinished item"),
    r("GET", "/api/goal-templates", "Goal templates: the 5 built in (id `builtin:…`, read-only: fix-tests, feature, tidy, research, draft) then yours, each {id, name, kind, description, finishLine, testCommand, capUsd, checkinMinutes, maxWorkers, leadZoneId, workerZoneId, workerModel, folder, items: [{title, detail}], builtin, uses (goals started from it), blanks (the `{{names}}` to fill in), history? ({finished, lowUsd, highUsd, lowMs, highMs} once two have finished)}"),
    r("POST", "/api/goal-templates", "Make a template: {name, description, kind? (code|general), finishLine?, testCommand?, capUsd?, checkinMinutes?, maxWorkers?, leadZoneId?, workerZoneId?, workerModel?, folder?, items?: [{title, detail?}]}; `from: <template id>` copies a template (a built-in too) first, and what else you give changes the copy. Text may hold `{{blanks}}`. 201 the template. An agent may make and change templates; deleting is the user's"),
    r("PATCH", "/api/goal-templates/:id", "Change a template of yours (any field of POST, `items` replaces the list); 400 for a built-in one. app_control may lower capUsd, never raise or remove it"),
    r("DELETE", "/api/goal-templates/:id", "Delete a template of yours (400 for a built-in; refused through app_control: only the user deletes). 204"),
    r("POST", "/api/goals/:id/template", "Save a goal as a template: {name, keepFolder? (default false: the folder is left blank)}. Keeps its description, finish line, test command, cap, check-in interval, workers, zones, model and the plan's item titles (not results, branches or chats). 201 the template. Start a goal from one with POST /api/goals {templateId, params: {blank: value}, ...fields that win over the template's}: every blank needs a value, and a template's items become the starting plan"),
    r("GET", "/api/goals/summary", "The week's summary of all goals, from numbers only (read-only; ?week=2026-W51, Monday to Sunday in local time, default this week): {week, from, to (ms), prev, next (null for this week), finished, failed, open (still pending or working), goalsDone, cardsWaiting, spentUsd, unpriced (some of it has no price), activeMs (items finished that week), fixRounds, hitTryLimit, priciest: {goalId, goal, itemId, title, usd} or null, estimate: {scored, inRange, timeOverPct}, goals: [{goalId, title, spentUsd, activeMs, finished, failed}]}. A notice of it goes out Mondays 08:00 (app settings goalWeeklySummary, default true; goalWeeklyAt, HH:MM, default 08:00)"),
    r("GET", "/api/goals/:id/summary", "The same week summary for one goal (?week=)"),
    r("GET", "/api/goals/:id", "One goal: its fields (status planning|running|paused|done|capped|cancelled, goalBranch, note, waiting {kind, why, since, until} as in GET /api/goals), items (the plan; each with status pending|working|merged|failed|skipped, branch, workDir, chatId (the worker's chat), attempts, note), cards (newest first), spentUsd, unpriced (as in GET /api/goals) and tokens"),
    r("DELETE", "/api/goals/:id", "Cancel a goal if it is live and delete its record; answers once its workers have stopped and their work is saved, also when a cancel is still doing that. Branches and chats are kept. A general goal's copy or scratch folders are deleted, with changes never applied (GET /api/goals/:id/changes lists them). Its results board is kept unless ?deleteBoard=true"),
    r("GET", "/api/goals/:id/changes", "A goal that works on a copy of a folder (`folderCopy` true; started as {kind: \"general\", folder}): what its workers changed in the copy against the folder as it was copied: {folder, files, added, removed, patch, tree (names the copy as it was read, for apply)}. The user's own folder is not touched. A general goal without a folder: the files in its scratch folders, {folder, files, scratch: true}"),
    r("POST", "/api/goals/:id/apply", "Apply a folder-copy goal's changes to the user's folder, all or none (a file the user changed since it was copied, which the workers also changed, makes it refuse and write nothing); checkpointed on the lead's chat. {tree?}: the `tree` that /changes gave; if the workers changed the copy since, 409 (\"stale: …\") and nothing is applied. Without it, what is in the copy now is applied. The user's own yes: an agent's is refused. {applied: [files]}"),
    r("POST", "/api/goals/:id/pause", "Pause: workers finish the item in hand, nothing new starts, check-ins stop"),
    r("POST", "/api/goals/:id/resume", "Resume a paused goal, or one stopped at its cap ({capUsd?} sets a new cap; an agent may lower it, raising it is the user's)"),
    r("GET", "/api/goals/:id/merge", "A finished code goal: what Merge would do, {into (the branch it started from), from (the goal branch), files (how many change), merged (nothing left to merge)}"),
    r("POST", "/api/goals/:id/merge", "Merge a finished code goal's branch into the branch it started from, in the user's folder → {into, from, files}. Refused, leaving the folder as it was, when another branch is checked out, a merge is under way, uncommitted changes are in the way, or it conflicts. Never pushes. The user's own yes: an agent's is refused"),
    r("POST", "/api/goals/:id/cancel", "Cancel: workers stop. Code goals: uncommitted work is committed on each item's branch, then worktrees go (one that can't be committed stays). A general goal's copy or scratch folders are kept, and apply still works"),
    r("POST", "/api/goals/:id/checkin", "Check in now (also tries a waiting goal at once, see `waiting`): the lead reads the board and the user's new card answers, may re-plan or ask, and writes a check-in card"),
    r("GET", "/api/goals/:id/items", "The goal's sub-agents: its plan's items, each with status (pending|working|merged|done|failed|skipped), chatId (the worker's chat, once started), attempts (its tries), note and spentUsd (what its worker has cost, null when nothing says)"),
    r("POST", "/api/goals/:id/items/:itemId/retry", "Retry an item that couldn't finish (status failed): it goes back to pending and starts again, one more try, when a worker is free; its \"couldn't finish\" question is closed. 400 for an item in any other state or a goal that is cancelled, or when the spending limit is in the way. A finished goal, or one stopped at its limit, goes on again. {capUsd?}: a new spending limit when the old one is in the way (the user's to give: an agent may only lower it)"),
    r("POST", "/api/goals/:id/board", "Show the goal on a board, in detail: {board? (its id, or \"new\" for a new board named after the goal; none: the goal's own results board, else a new board), x?, y?, w?, h? (sized to its sub-agents), page? (1-based)}. Puts the board item {t: \"goal\", goal, x, y, w, h}: a frame with the lead's chat on the left and a card for each sub-agent on the goal's line, showing what it is doing now, its spend and its tries; the line into one that works is lit, a finished one is grey and small with a tick, a failed one amber with Retry. Only the goal's id is stored; guests, public links, live sharing and the board's shared chat get it as an empty {t: \"chat\", chat: \"\"} box, and a guest's save can't add one or point one at a goal. POST /api/boards/:id/cards/open {chat} goes into a sub-agent's card as into any chat card. 201 {board, item, made (a new board)}; 404 for a goal or board that isn't there"),
    r("POST", "/api/goals/:id/items", "Replace the items not yet started ({items: [{title|step, detail?, acceptance?, model? (this item's own model; default the worker zone's)}]}); finished and working items stay"),
    r("POST", "/api/goal-cards/:id", "Answer a card: {rating? 1-10, ticked?, comment?}, or {waiting: true} to put it back to waiting (undo of a tick; a rated or commented card keeps its answer). It reaches the lead at the next check-in. The user's own review: an agent's is refused"),

    // Projects the model sets up, and the icons it draws
    r("POST", "/api/projects/:id/setup", "Name a new project, pick its icon and colour, and make its folder, from its opening message ({chatId, prompt, iconIds, colors})"),
    r("POST", "/api/projects/:id/draw-icon", "Have a model draw the project an SVG icon ({chatId?})"),
    r("GET", "/api/icons", "Icons a model has drawn"),
    r("DELETE", "/api/icons/:id", "Delete a drawn icon; anything wearing it goes back to the default"),

    // Study mode
    r("GET", "/api/projects/:id/study", "A study project's decks and quizzes, cards due, and whether its sources are indexed (?sources=false leaves out how far each source was studied: quicker); reviews: level checks with known topics due for a spaced review, most overdue first ([{setId, chatId, topics, step}], step being the review turn to send, as POST /api/chats/:id/study-teach would), and nextReviewAt"),
    r("GET", "/api/projects/:id/study/due", "Flashcards due for review now, most overdue first (?limit=)"),
    r("GET", "/api/study/tools", "The study tools: [{kind: probe|mind_map|study_guide|briefing|faq|timeline, label, ask, instructions}]. `ask` is the message shown (with {topic}); `instructions` hold the model to the project's sources, citing each point and saying where they don't cover it"),
    r("POST", "/api/chats/:id/study-tools", "Run a study tool in a chat ({kind, topic?, send?}): sends `ask` (topic filled, default \"these sources\") as the message with the grounding instructions as a hidden part, unless send is false (app_control must pass false). 201 with {kind, text, instructions}; 400 for an unknown kind"),
    r("GET", "/api/study/sets/:id/probe", "A level check's state: {topics: [{name, status: known|edge|unknown|untested, asked, right, requires (the topics to know first), reviewAt (a known topic's next spaced review, ms, on the flashcards' intervals), due}] in teaching order, next (the question to ask, without its answer; answer it with POST /api/study/questions/:id/answer), done, curriculum (Mermaid flowchart marking each topic, an arrow from each prerequisite), teach ({topic, text, instructions, review}: a known topic due for review first, else the first topic not known whose prerequisites are all known; or null)}. Questions go a level up after a right answer and down after a wrong one, topic by topic"),
    r("POST", "/api/chats/:id/study-teach", "Teach next ({setId, send?}): sends \"Review <topic>.\" for a known topic due for spaced review, else \"Teach me <topic>.\" for the level check's first topic not known whose prerequisites are known, with hidden instructions to teach one step from the sources and end with a check question. The model adds that question to the level check (make_quiz with check_for); answer it with POST /api/study/questions/:id/answer (its id is in GET /api/study/sets/:id, difficulty 0, under the topic): right marks the topic known and Teach next moves on, wrong leaves it to learn. 201 with {topic, text, instructions}; 400 when nothing is left to teach"),
    r("GET", "/api/study/sets/:id", "One deck, quiz or cheat sheet with its cards, questions or body and their state"),
    r("DELETE", "/api/study/sets/:id", "Delete a deck, quiz or cheat sheet and its history"),
    r("PUT", "/api/study/sets/:id/sheet", "Replace a cheat sheet's or the scratchpad's Markdown (body) and optionally its title. With base (the body the edit started from), sections added since are kept below the new body, and any other change since is refused"),
    r("GET", "/api/projects/:id/scratchpad", "A study project's scratchpad: the page its diagrams are drawn on (a study set of kind scratchpad, body in Markdown with ```mermaid fences), or null before anything is put on it"),
    r("PUT", "/api/projects/:id/scratchpad", "Put something on the scratchpad ({content, title?, replace?}): added at the end under `## title`, or the whole page with replace. 400 once it would pass 30000 characters"),
    r("POST", "/api/study/cards/:id/review", "Grade a flashcard review ({grade: again|hard|good|easy}) and reschedule it. Again comes back in ten minutes; the others in the morning (4:00, this computer's time) of the day their interval lands on"),
    r("POST", "/api/study/questions/:id/answer", "Answer a quiz question ({chosenIndex}) and record the attempt"),
    r("POST", "/api/runs/:id/render", "Fill a run's template. Body: { \"values\"? }. 400 naming any required parameter left empty"),
    r("POST", "/api/chats", "Create a chat ({zoneId?, projectId?, title?}): it takes the project's default zone and context and the knowledge default (app_settings knowledgeDefaultEnabled, or the project's), as a chat made in the window does; without title it is \"New Chat\" until it is named. Not through app_control where the rules are looser (it asks the user less, refuses less, isn't read-only, or may use more saved secrets or write longer answers), or the token limit higher, than in the chat the agent is in"),
    r("POST", "/api/chats/:id/restore", "Undo: bring back a chat deleted with {undoSeconds}, while the time lasts. A locked one comes back locked. Not through app_control"),
    r("DELETE", "/api/chats/:id", "Delete a chat, at once (a locked one needs {password} in the body, and studySets: \"delete\" or \"keep\" when study sets came from it: kept ones are no longer locked; 400 while it leads a goal: delete that first). {undoSeconds} (up to 300): it is out of everything at once, and really deleted after that time or when the app closes, unless POST /api/chats/:id/restore brings it back. Its compete candidates and compete reviewer go with it; its other sub-agents stay. Not through app_control while those share a lower token limit of this chat's own"),
    r("POST", "/api/chats/:id/lock", "Lock a chat behind the app password, or re-lock it now if already locked (no body). Closes it everywhere it is open. Removing a lock and setting passwords are the user's, in the window. Every other /api/chats/:id/… route answers 423 for a locked chat, except to the paired device or browser tab that unlocked it"),
    r("POST", "/api/chats/:id/unlock", "Unlock a locked chat (or the lock covering a sub-chat) for this paired device or browser tab only: {\"password\"} → true, or false for a wrong one. Never the window's or anyone else's unlock, and not for the API token or app_control, which are refused. It closes again after the idle time (app setting chatLockIdleMinutes), with POST /api/chat-locks/activity {\"idle\":true}, on Lock now from anywhere, when the app restarts, and, for a browser tab on this machine, when the OS screen locks (macOS, Windows; not with chatLockIdleMinutes 0). Wrong passwords back off: 5 tries per device, then waits from 30 s doubling to 16 min"),
    r("GET", "/api/chat-locks", "Chat locks as the caller sees them: {appPasswordSet, unlocked: the lock roots this caller has open — always [] for the API token, unreadable: how many parts of a chat its key did not open, by lock root, notEncrypted: closed lock roots that could not be encrypted yet, true when the disk is full (tried again every minute; always {} for the API token)}"),
    r("POST", "/api/chat-locks/activity", "Report the person's activity on this device ({} keeps its unlocks open; the phone sends it at most every 30 s while one is open), or {\"idle\":true} to close them all now. Only ever the caller's own unlocks"),
    r("GET", "/api/chats/:id/messages", "Every message in a chat, oldest first; ?last=N gives only the newest N. `zoneId`: the zone that answered beside the chat's own (null for the chat's own), kept when that zone is deleted. An answer that had memories recalled for it has `recalledMemories`, a JSON list of their ids (pinned ones are not counted; GET /api/memories has their text)"),
    r("POST", "/api/chats/:id/messages", "Send a message ({text|parts}, optional overrideZoneId/overrideModel for this turn only; optional clientId: a repeat of an id whose message that chat took in the last 40 days is not run again, and one still being taken in answers 409: ask again; optional replaces: a message id, for an edit sent again: that message and all after it are deleted as this one is saved, and kept if this one is refused; 409 while the chat is answering); streams SSE unless ?wait=true. The answer comes once the message is saved or queued: one that is refused answers an error status with {error}, not 200 with an error event, and stores nothing. `/agents` in the text (taken out before saving) lets a zone set to use sub-agents only when asked use them for this turn. With ?wait=true the answer has `largeParts` [{index, chars, estTokens}] for any text part over ~100k tokens (chars/4, the estimate the window's chip warns at); nothing is refused. A turn that fails answers 502 (the provider failed) or 500 with {error, messages}. {board: {id, page?, items?}} attaches a drawing board: the chat shows a board card (title, page) and the model gets a hidden note, pointing at board_read when the chat's zone has the boards tools, else carrying the board's text (page is 1-based; items are item ids you point at; the picture itself is sent by the window only, so over the API the model reads the board as text). Alone it is a whole message; an unknown board is 404, a page off the board 400. Optional `sandbox`: true or false runs this turn's bash and execute_code in the shell sandbox or not, beating the zone's `shell_sandbox` and app_settings `shellSandbox` (macOS only; elsewhere a tool result says \"sandbox\": \"unavailable\")"),
    r("PATCH", "/api/chats/:id/messages/:messageId", "Replace a message's text in place"),
    r("DELETE", "/api/chats/:id/messages/from", "Delete a message and everything after it ({messageId})"),
    r("DELETE", "/api/chats/:id/participant-messages", "Delete one participant's latest-round messages ({zoneId})"),
    r("POST", "/api/chats/:id/zone", "Set the chat's primary zone. app_control: not to one with looser rules than the chat has now (it asks the user less, refuses less, isn't read-only, or may use more saved secrets or write longer answers); the `change_zone` tool asks the user instead"),
    r("POST", "/api/chats/:id/smart", "Turn Smart chat routing on or off ({smart}). app_control may turn it on only where no zone has looser rules than the chat has now (it asks the user less, refuses less, isn't read-only, or may use more saved secrets or write longer answers)"),
    r("POST", "/api/chats/:id/spend-limit", "This session's token ceiling ({limit}: a whole number of tokens, 0 for unmetered, null to inherit the project's or app_settings maxSessionTokens; anything else is 400). Raising it is the user's to do, an agent's is refused; lowering it is fine. After the limit stopped a turn (turn-state `spendStop`), set a higher one and POST /api/chats/:id/resume"),
    r("POST", "/api/chats/:id/plan-mode", "Turn plan mode on or off for a chat ({on: bool})"),
    r("POST", "/api/chats/:id/plan-entry", "How the model may enter plan mode in this chat ({entry: \"auto\"|\"ask\"|\"manual\"|null}; null inherits the zone's approvals.planEntry, then the project's, then Settings → Runs → Plan mode)"),
    r("GET", "/api/chats/:id/plans", "Every plan this chat has proposed, approved or run. status: drafting, draft (waiting on the user), approved, executing, paused or stopped (a turn ended with steps left: paused by itself or a failure, read as \"Paused at n/m\"; stopped by Stop, read as \"Stopped at n/m\"), done, rejected, discarded, superseded"),
    r("GET", "/api/chats/:id/plans/pending", "The plan waiting on the user, if any"),
    r("GET", "/api/plans/:id", "One plan by id (what POST /api/plans/:id/approve and the others return): status, steps (a JSON string) and stepList (the same steps as an array, on every plan response), skip marks, stopRequested"),
    r("POST", "/api/plans/:id/approve", "Approve a plan, optionally with edited steps ({steps?, edited?, run?}; run: true also sends the hidden turn that starts the run, default false). A short reply such as \"looks good, go ahead\" sent to the chat while the plan waits approves it too (setting planApproveByMessage). Nothing runs until a message follows: the app sends POST /api/chats/:id/messages {parts:[{type:\"hidden_text\",text:\"[MultiZone] Approved — carry out the plan.\"}]}"),
    r("POST", "/api/plans/:id/reject", "Turn the waiting plan down; the chat stays in plan mode. Twice is once; a plan that is approved, running, discarded or replaced answers 400 and keeps its status"),
    r("POST", "/api/plans/:id/discard", "Discard a waiting plan (\"never mind\"): it is marked discarded, the chat leaves plan mode, and the next plan is not marked as a revision of it"),
    r("POST", "/api/plans/:id/continue", "Continue a plan a turn left unfinished (status stopped: the user's Stop ended its turn, and it waits for this; paused: the turn ended by itself or failed, and the next message carries on with it anyway): it becomes the next turn's task list again ({run?: true} also sends the hidden turn). Nothing runs until a message follows: the app sends POST /api/chats/:id/messages {parts:[{type:\"hidden_text\",text:\"[MultiZone] Continue the plan from where it stopped.\"}]}. 400 for a plan that is done, discarded, turned down or replaced"),
    r("POST", "/api/plans/:id/steps", "Rewrite a plan's steps ({steps}): a plan waiting, approved, running or stopped; 400 for one that was turned down, discarded, replaced or finished, or for no steps at all (discard the plan instead)"),
    r("POST", "/api/plans/:id/steps/:stepId/skip", "Skip one step of a plan, or bring it back ({skip: bool}): a skipped step is shown as skipped and not run. A reply such as \"only do steps 1 and 2\" or \"skip step 3\" to a waiting plan approves it with the other steps skipped"),
    r("POST", "/api/plans/:id/stop", "Ask the run to finish the current step and stop"),
    r("GET", "/api/chats/:id/plan-tree", "This chat's plans and every sub-agent's beneath it"),
    r("GET", "/api/chats/:id/events", "The session event log — every tool call, approval, error and plan decision in order (?limit=N for the tail; ?kind=cancelled for only that kind, limit then counting those)"),
    r("GET", "/api/chats/:id/markdown", "The chat as Markdown (text/markdown): front matter (title, zone, model, project, tags, dates), then each user and assistant turn under a heading naming who spoke and when; tool steps and sub-agent chats are left out. The same text as the mirror folder's file"),
    r("POST", "/api/chats/:id/pin", "Pin a chat to the top of the sidebar's Recent list ({pinned}: left out or true), or unpin it (false). `pinnedAt` on GET /api/chats says which are; it is not activity, so `updatedAt` stays. 204"),
    r("POST", "/api/chats/:id/archive", "Archive a chat ({archived}: left out or true) or bring it back (false). An archived chat leaves the lists and keeps everything; a message posted in it brings it back"),
    r("POST", "/api/chats/:id/title", "Rename a chat ({title, ifUntitled?}); with ifUntitled: true only a chat still untitled is renamed"),
    r("POST", "/api/chats/:id/generate-title", "Have the model title the chat ({wholeConversation?}): without it, only a chat still untitled is named, from its opening; with true, the chat is retitled from the whole conversation"),
    r("POST", "/api/chats/:id/rolling-context", "This chat's rolling context limit ({tokens}: a number, 0 for off, null to inherit the global default)"),
    r("GET", "/api/chats/:id/pins", "What the model marked important in this chat (rolling context)"),
    r("DELETE", "/api/chats/:id/pins/:pinId", "Remove a marked-important note"),
    r("POST", "/api/chats/:id/compact", "Compact the chat's context ({method}: \"smart\" trims old tool output for free, \"summary\" has the model summarize). Answers {method, messages, note?}; note says why nothing changed, e.g. a chat too short to compact"),
    r("POST", "/api/chats/:id/project", "Move the chat into a project ({projectId}), or out of one (projectId null). Not through app_control where the approval rules are looser or its token limit would be higher"),
    r("POST", "/api/chats/:id/project-context", "Turn project context injection on or off for this chat ({enabled})"),
    r("POST", "/api/chats/:id/knowledge", "Turn the knowledge tool on or off for this chat ({enabled})"),
    r("GET", "/api/chats/:id/tags", "Tags on a chat, with their per-chat context toggles"),
    r("POST", "/api/chats/:id/tags", "Add a tag to a chat ({tagId})"),
    r("DELETE", "/api/chats/:id/tags/:tagId", "Remove a tag from a chat"),
    r("POST", "/api/chats/:id/tags/:tagId/context", "Turn one tag's context snippet on or off for this chat ({enabled})"),
    r("POST", "/api/chats/:id/models", "Side by side: ask several models the same thing in this chat ({models: [{providerId, model}]}; a provider's models are at GET /api/providers/:id/models). From the next message each answers, the first as the chat's own zone, in columns, in place of whoever answered before. One model is allowed and then answers alone; an empty list is 400. Answers with the zones it made: they belong to this chat, and are in no list of zones until POST /api/zones/:id/keep. The models answer under no zone's rules: not through app_control where those are looser than the chat's now"),
    r("GET", "/api/chats/:id/perspectives", "Side by side: the zones that answer in this chat beside its own"),
    r("POST", "/api/chats/:id/perspectives", "Side by side: add a zone that answers beside the chat's own ({zoneId}). app_control: not to one with looser rules than the chat has now (it asks the user less, refuses less, isn't read-only, or may use more saved secrets or write longer answers)"),
    r("DELETE", "/api/chats/:id/perspectives", "Side by side: stop a zone answering beside the chat's own ({zoneId})"),
    r("POST", "/api/chats/:id/perspective-mode", "Side by side: whether the zones answer all at once or one at a time in this chat ({mode: \"sequential\"|\"parallel\"}; anything else clears it)"),
    r("GET", "/api/chats/:id/subagents", "The leader's sub-agent roster"),
    r("POST", "/api/chats/:id/subagents", "Replace the sub-agent roster"),
    r("GET", "/api/chats/:id/subchats", "The leader→sub-agent call tree"),
    r("POST", "/api/chats/:id/branch", "Fork the chat at a message ({messageId}; optional scope: \"visible\" (default) for this thread, \"branches\" to also carry the branches and sub-agent runs from before the cut, \"all\" for the whole transcript and every child; standalone: true for a root chat rather than one nested under this; solo: true, from an answer in a multi-zone chat, makes a chat that goes on with one zone only (zoneId, else this chat's primary) and no perspectives). A branch starts under its project's or the app's token limit; through app_control not where that is higher than the chat's own, or the rules are looser than where the agent is"),
    r("POST", "/api/chats/:id/regenerate", "Run a turn on the transcript as it stands: continues a stopped or unanswered turn, or answers the last message again. The last answer is kept, not replaced (DELETE /api/chats/:id/messages/from first to replace it); 409 while the chat is working; streams SSE unless ?wait=true"),
    r("POST", "/api/chats/:id/regenerate-participant", "Make one participant's answer to the last message again ({zoneId}: a zone answering beside the chat's own; left out: the chat's own). Its old answer is deleted when the new turn begins, so don't delete it first; the others stay. {resume: true} with a zoneId keeps what it had done and goes on from there. 409 while the chat is working, and then nothing is deleted"),
    r("GET", "/api/chats/:id/turn-state", "Whether the chat is running, whether its own answer is still being written (`answering`: false while only the zones beside it work), an interrupted run it can resume (crash or provider outage), a failed answer still waiting for Retry (`failed`), its latest turn's loop-guard stops, the token limit that stopped it and is still in force (`spendStop` {spent, cap, midTurn, at}; set a higher limit, then POST /api/chats/:id/resume to go on), why an automation's daily limit stopped it (`stopNote` {text, at}), and asksFirst (Run once: it asks before anything with an effect, \"always\" or \"now\", until the user's next message), and `writing` (what is being written now, as far as it goes: [{zoneId (null: the chat's own answer), messageId, content, reasoning}])"),
    r("POST", "/api/chats/:id/resume", "Resume the chat's interrupted run from its last completed step; streams SSE unless ?wait=true. The user's to do: not through app_control"),
    r("GET", "/api/chats/:id/resume", "The chat's wait for a usage limit to reset, or null: {chatId, zoneId, resetsAt (ms), attempts, createdAt}. At resetsAt + 1 min the app sends a continue message (setting autoResumeOnLimit)"),
    r("DELETE", "/api/chats/:id/resume", "Cancel the chat's wait for the usage limit to reset (also a waiting helper's: use its own chat id, as GET /api/limit-resumes lists it)"),
    r("POST", "/api/chats/:id/resume/now", "Send the chat's continue message now instead of at the usage limit's reset. The user's to do: not through app_control"),
    r("GET", "/api/limit-resumes", "Every chat waiting for a usage limit to reset, soonest first"),
    r("GET", "/api/help", "The in-app help: short topics [{id, title, body}] on zones, Compete, plans, boards, sub-agents, the phone and pairing, schedules, local models and import. ?q=words narrows to topics holding every word"),
    r("GET", "/api/plan-usage", "The latest plan usage each CLI reported, keyed by program: {claude: {status, resetsAt, rateLimitType, unifiedWindows: {five_hour, seven_day: {utilization 0–1, resetsAt (s), status}}, seenAt (ms)}}. Setting planUsagePauseAt (percent of weekly) holds scheduled runs while above it"),
    r("GET", "/api/interrupted", "Runs interrupted by a crash, a forced quit or a provider outage in the last 7 days, newest first"),
    r("POST", "/api/chats/:id/cancel", "Cancel the in-flight turn"),
    r("POST", "/api/chats/:id/approval", "Answer a pending tool approval ({approved: bool (left out is a refusal), zoneId? for the request of a zone answering side by side, hunks? to accept only part of a file change, requestedAt? (from GET /api/approvals) to answer that request and no other}). 404 when nothing is waiting yet (or any more): wait for it and try again"),
    r("POST", "/api/chats/:id/queue", "Queue a message while a turn runs ({text, mode?, id?, hidden?, zoneId?, model?}): mode \"steer\" (the default) hands it to the model at the turn's next step boundary; \"next\" holds it until the turn ends and sends it as a new message. zoneId and model are for this message alone, as in a send; it then always waits for the turn to end"),
    r("DELETE", "/api/chats/:id/queue/:messageId", "Drop a queued message"),
    r("GET", "/api/chats/:id/pending", "The chat's queued and held messages, in order: [{id, text, hidden, mode, held}]. Held ones were cut off by a stop, a failure or a restart and are never sent on their own"),
    r("POST", "/api/chats/:id/pending/:pid/send", "Send now on a held message: sent as an ordinary message with the hidden parts it carried (a /skill); 404 if it is not held. Not for app_control: the user held it back"),
    r("DELETE", "/api/chats/:id/pending/:pid", "Discard a queued or held message"),
    r("GET", "/api/chats/:id/terminals", "The chat's long-lived terminals (the set its agent sees)"),
    r("POST", "/api/chats/:id/terminals", "Open a terminal in the chat's session ({command?, shell?, cwd?, name?}); without cwd it starts in the chat's folder, as the agent's terminal_start does"),
    r("GET", "/api/chats/:id/terminals/:terminalId", "Read a terminal; with `cursor` holds until new output, exit, or `timeoutMs`"),
    r("POST", "/api/chats/:id/terminals/:terminalId/input", "Type into a terminal ({input, submit?}); submit: false sends no newline"),
    r("DELETE", "/api/chats/:id/terminals/:terminalId", "Stop a terminal and everything it started"),
    r("GET", "/api/chats/:id/browser", "The agent's browser in this chat (docs/BROWSER.md): {open, url, title, takenOver, shown (it is in a window of its own on the computer running MultiZone), reason (why the agent opened that window), canShow, browser, profile, tabs, image}; image is a JPEG data URL of the page now, left out with ?image=false, and null while the user has it in the window. Refused to app_read while the user has the controls"),
    r("GET", "/api/chats/:id/browser/steps", "Every browser step in the chat, oldest first: [{id, action, url, title, createdAt}]; each step's screenshot is GET /api/browser/shots/:id"),
    r("GET", "/api/browser/shots/:id", "One browser step's screenshot: {image} as a JPEG data URL"),
    r("POST", "/api/chats/:id/browser/take-over", "Take over the chat's browser ({on: true}: the agent's next browser step waits) or hand it back ({on: false}). Not for app_control"),
    r("POST", "/api/chats/:id/browser/window", "Put the chat's browser in a real window on the computer running MultiZone, the controls the user's ({on: true}), or take the window away and hand back ({on: false}); same tabs, page and sign-ins. {shown, url, title, window}. Not for app_control: an agent has browser_show"),
    r("POST", "/api/chats/:id/browser/input", "Drive the browser while taken over: {input: {kind: \"click\", x, y} | {kind: \"type\", text} | {kind: \"key\", key} | {kind: \"scroll\", dy} | {kind: \"open\", url} | {kind: \"back\"}}; x/y are page pixels of the 1280×800 view"),
    r("GET", "/api/browser/profiles", "The browser profiles zones keep between runs (tool_config browser_profile: true; docs/BROWSER.md): [{zoneId, zoneName, path, bytes, inUse}]"),
    r("DELETE", "/api/browser/profiles/:zoneId", "Wipe a zone's kept browser profile (its cookies and logins): closes that zone's browser if open, deletes the folder; {wiped}"),
    r("DELETE", "/api/chats/:id/browser", "Close the chat's browser and delete its throwaway profile: {closed, profileDeleted}"),
    r("GET", "/api/chats/:id/working-dir", "The directory the chat's file tools are scoped to; \"\" when it was a goal's or a competition's own copy, since cleared"),
    r("GET", "/api/chats/:id/paths", "Folders and files handed to the chat beyond its working directory, inherited ones marked"),
    r("POST", "/api/chats/:id/paths", "Give the chat a folder or file (`path`, `source`?); applies from its next turn. From an agent it needs the user's yes on a card, and is refused in a sandboxed or unattended run"),
    r("DELETE", "/api/chats/:id/paths", "Take a granted path back (`path`)"),
    r("GET", "/api/fs/stat", "Whether `path` exists and is a folder, and its canonical form"),
    r("GET", "/api/fs/context", "Which project `path` belongs to, or whether it looks like one"),
    r("GET", "/api/home/chats", "The home screen's latest chats with words in them, newest first, sub-agents left out: {id, line, at}; `line` (the opening line of the newest message) is null for locked chats, chats kept out of Everything, and with `homeLastLines` off (`limit`?, default 12)"),
    r("GET", "/api/fs/recent-folders", "Folders handed to chats lately, newest first, that still exist (`limit`?, default 6)"),
    r("GET", "/api/fs/list", "One directory's children (`path`), folders first"),
    r("POST", "/api/fs/watch", "Send `files-changed` events for a folder (`root`, under the caller's own `id`; `null` stops). Lasts 150 s unless asked again"),
    r("GET", "/api/fs/file", "One file's text (`path`), for the workspace viewer. `as=data`: a picture or PDF of up to 25 MB instead, as a data URL (a JSON string). An agent gets it only inside a folder a chat was given or a project's, and a file in a place with saved keys only with the user's yes"),
    r("GET", "/api/claude-code/scan", "What Claude Code has set up on this machine that could be brought over: its sub-agents (home folder and each project's `.claude/agents`) and MCP servers (`~/.claude.json`, each project's `.mcp.json`), as {agents, mcpServers}, each with `project`: the one whose folder it is in (someone else may have written it: read an agent's `prompt` and `tools` and a server's `command` or `url` first), or null for the user's own. Env and header values are blank; only their names show"),
    r("POST", "/api/claude-code/import", "Import from Claude Code as the window's Settings import does ({agents?, mcpServers?}: names from the scan; naming neither brings all of the user's own, and nothing that is in a project's folder): agents become zones, MCP servers are added without their env and header values → {zones, mcpServers, skipped (a name already here), toFill (server → the env/header names to fill in), inProjects (left out: in a project's folder, so to be named), failed, notFound (a name asked for that the scan has not)}; a non-list agents or mcpServers is a 400"),
    r("POST", "/api/fs/reveal", "Show a path in the file manager (Finder, Explorer, …) ({path}): a file selected in its folder, a folder opened (through app_control: selected in its own folder); nothing is launched. Only inside a folder or file granted to a chat (a locked chat's once opened) or a project's directory: 403 otherwise, 400 for a path that doesn't exist"),
    r("PUT", "/api/fs/file", "Overwrite an existing file's text (`path`, `content`, optional `modifiedMs`: the one GET gave; 409 if the file changed since). Its encoding and line ends stay as they were; 400 for a file that is not UTF-8 or UTF-16 text"),
    r("POST", "/api/fs/file", "Make a file that is not there (`path`, `content`), in an existing folder of a project, a chat's grant or the default folder. 409 if something is there. The user's, not an agent's"),
    r("POST", "/api/chats/:id/fix-diagram", "Ask the chat's model to repair a broken Mermaid diagram ({source, error?, messageId?, toolCallId?}) → the corrected source; with messageId and toolCallId (a stored draw_diagram call) the fix is also saved in place"),
    r("GET", "/api/chats/:id/usage", "Estimated context carried by this chat's session"),

    // Reversible work
    r("GET", "/api/chats/:id/checkpoints", "Turns in this chat that changed files"),
    r("GET", "/api/chats/:id/turn-changes", "Each turn's changed files, found by diffing the chat's folders before and after it (git status, else a snapshot), so files a command created count too: newest first, with messageId, per-file change, +/- lines and the toolCallId that made it"),
    r("GET", "/api/chats/:id/turn-changes/diff", "One changed file's diff against its pre-turn contents (?turnId=&path=, path as listed)"),
    r("GET", "/api/chats/:id/checkpoints/since/:messageId", "Turns that changed files after a message"),
    r("POST", "/api/chats/:id/restore-to/:messageId", "Rewind the tree to how it stood at a message ({force?}; force: true overwrites a file changed since, which is otherwise reported as a conflict and left as found)"),
    r("POST", "/api/chats/:id/rewind-to/:messageId", "Rewind the tree to a message, reversibly ({force?}; force: true overwrites a file changed since, which is otherwise reported as a conflict and left as found)"),
    r("POST", "/api/chats/:id/rewind-forward", "Walk the most recent rewind forward again ({force?}; force: true overwrites a file changed since, which is otherwise reported as a conflict and left as found). A forward that left a conflict stays available, so the same call with force: true overwrites it; null when there is no rewind to walk forward"),
    r("GET", "/api/chats/:id/rewind-status", "Whether this chat has a rewind to walk forward"),
    r("POST", "/api/checkpoints/:id/restore", "Put a turn's files back ({paths?: only these, force?}; force: true overwrites a file changed since, or that may have been as its turn was cut off, which is otherwise reported as a conflict and left as found)"),
    r("GET", "/api/checkpoints/usage", "What the checkpoint store is holding"),
    r("POST", "/api/checkpoints/prune", "Apply the configured retention limits now"),
    r("GET", "/api/staged-edits", "The ids of the chats with file changes queued for review, locked ones left out; GET /api/chats/:id/staged-edits reads each"),
    r("GET", "/api/chats/:id/staged-edits", "File changes queued for review in this chat"),
    r("POST", "/api/chats/:id/staged-edits/apply", "Apply every queued change in this chat ({force?}; force: true overwrites a file changed since, which is otherwise reported as a conflict and left as found); one outcome per file, a multi-file change's files listed together"),
    r("DELETE", "/api/chats/:id/staged-edits", "Discard every queued change in this chat"),
    r("POST", "/api/staged-edits/:id/apply", "Apply one queued change; optional hunk subset and force. 409 \"already applied\" or \"already discarded\" once it is settled"),
    r("DELETE", "/api/staged-edits/:id", "Discard one queued change (and the other files of its change); 409 \"already applied\" if it was written, 204 if already discarded"),
    r("GET", "/api/chats/:id/team", "The chat's team: agents, recent edits by each, and the board's notes and conflicts"),
    r("POST", "/api/chats/:id/team/notes", "Post to the team board: {text, kind: note|decision|blocked|done}"),

    // Skills, memory, MCP
    r("GET", "/api/skills", "All skills"),
    r("POST", "/api/skills", "Create or update a skill ({id?, name, description?, content?, enabled?}); the name is trimmed, a blank one is refused with 400, and one that another skill has up to case (\"Review\" and \"review\") with 409 naming it; skills that already share a name keep saving under it. `updatedAt` (optional): the one you read; 409 \"stale: …\" and nothing saved when it was changed or deleted since. Left out, it is written over"),
    r("DELETE", "/api/skills/:id", "Delete a skill"),
    r("POST", "/api/skills/:id/enabled", "Enable or disable a skill ({enabled}); 404 if there is no such skill"),
    r("GET", "/api/skill-packs", "Folder-backed skill packs found on disk"),
    r("GET", "/api/skills/commands", "Every enabled skill a prompt can invoke as /name; `name` is the word to type (spaces in a skill's name become hyphens). Turned-off skills follow with `off: true`"),
    r("POST", "/api/skills/invoke", "What /name in a prompt hands the model: the load_skill result for it ({name, chatId?: whose working folder's project skills are looked in too}). status is loaded, off (the skill exists but is turned off; note says how to turn it on) or catalog (no such skill)"),
    r("GET", "/api/skill-packs/root", "The managed folder installers should write to"),
    r("GET", "/api/memories", "All memory entries across every scope, pinned first; ?q= keeps the facts sharing a word with it (or with their topic path), best match first; ?tree=1 nests them instead: [{scope, scopeId, topics: [{…topic, children, facts}], facts}]"),
    r("GET", "/api/memories/count", "How many memory entries there are, as a number; ?scope=global|project|chat counts one scope"),
    r("POST", "/api/memories", "Create or update a memory entry ({id?, scope, scopeId?, content, pinned?, source?, parentId?, title?, label?}); a title makes it a topic, whose content is its summary; label is a fact's 1-3 word short title (\"\" clears it; listings then show autoLabel, derived from the content); parentId files it under a topic of the same scope (\"\" for the top level); written as the user's own unless source is \"model\" (how the chat's Undo puts a model memory back)"),
    r("DELETE", "/api/memories/:id", "Delete a memory entry; a topic's contents move up to where it sat"),
    r("POST", "/api/memories/:id/move", "Move a memory to another scope, and under a topic there or to its top level: {scope: \"app\"} for every chat, {scope: \"project\", scopeId} for one project's chats, {scope: \"chat\", scopeId} for one chat, plus parentId?; a topic takes everything under it along"),
    r("POST", "/api/memories/file", "File many memories at once: {ids: [...], parentId} puts them under that topic (in its scope); with no parentId, at the top level of their own scope"),
    r("GET", "/api/chats/:id/memories/map", "The memory topic map this chat's system prompt carries ({text, tokens}; text null when there is none): app and project top-level topics made before the chat started"),
    r("POST", "/api/memories/:id/pin", "Pin a memory so every turn carries it, or unpin it so it is recalled only when relevant ({pinned})"),
    r("GET", "/api/chats/:id/memories/recall", "What the next turn in this chat carries from memory: pinned and recalled entries with their token cost, within memoryBudgetTokens; ?q= ranks against that text instead of the latest user message"),
    r("GET", "/api/mcp/servers", "MCP servers with their tools, live status and `trust.state`: trusted, pending (waits for approval), notNeeded (hosted), or needsComputer (it starts a program and this is the phone app on its own, which never starts it or offers its tools). An agent reads env and header values, and keys in a url or command, as \"(hidden: set)\""),
    r("POST", "/api/mcp/servers", "Create or update an MCP server. A stdio one starts only once the user approves its command in Settings > MCP, and again after any change to it. From an agent, a value left as \"(hidden: set)\", or env or headers left out, keeps what is stored, and a new command or url needs its own env and headers (\"{}\" for none). `updatedAt` (optional): the one you read; 409 \"stale: …\" and nothing saved when it was changed or deleted since. Left out, it is written over"),
    r("DELETE", "/api/mcp/servers/:id", "Delete an MCP server"),
    r("POST", "/api/mcp/servers/:id/connect", "Connect and re-read the server's tool list"),
    r("GET", "/api/mcp/servers/:id/resources", "Every resource the server offers"),
    r("POST", "/api/mcp/servers/:id/resources/read", "Read one resource as text. Body: { \"uri\" }"),
    r("GET", "/api/mcp/servers/:id/prompts", "Every prompt template the server offers"),
    r("POST", "/api/mcp/servers/:id/prompts/get", "Expand a prompt. Body: { \"name\", \"arguments\"? }"),
    r("POST", "/api/mcp/servers/:id/keep-tools", "Agree to what a server's tools say now. A tool whose description or input changed since the user last agreed (the server view's `changedTools`: name → {description, inputSchema} as they were) keeps its old words for the model and asks before it runs, whatever allows it, until this. Body: { \"fingerprint\"?, \"tool\"? }: `fingerprint` from the view's `toolsFingerprint`: if the tools changed again, nothing is agreed to; `tool` (its own name) agrees to that one only → the server view. Not for app_control: the user does it in Settings > MCP"),
    r("POST", "/api/mcp/servers/:id/approve", "Approve a stdio server's command as it is now (a new server, or one whose command, arguments or environment changed, does not start until this). Body: { \"fingerprint\"? } from the server's `trust` — if it no longer matches, nothing is approved. Connects it → the server view. Not for app_control: the user approves it in Settings > MCP"),
    r("POST", "/api/mcp/servers/approve-all", "Approve several waiting stdio servers at once. Body: { \"fingerprints\": { serverId: fingerprint } }, each fingerprint from that server's `trust` as shown: only those exact commands are approved, and one that changed since (or isn't waiting) is skipped → { approved: [id], skipped: [{id, why}] }. Not for app_control"),
    r("POST", "/api/mcp/servers/:id/revoke", "Take back a stdio server's approval (the user's or Claude's): it disconnects and waits for approval again, and Claude's check does not approve that same command again by itself → the server view"),
    r("POST", "/api/mcp/servers/:id/disconnect", "Drop the live connection"),
    r("POST", "/api/mcp/tools/:toolId/danger", "Set an MCP tool's danger level ({dangerLevel: 0 safe, 1 moderate (the default), 2 dangerous}; clamped to 0-2)"),
    r("GET", "/api/mcp/servers/:id/diagnose", "Why a server isn't working: the first check that fails, and what to do"),

    // Connectors — the catalog an MCP server is installed from (0.11.2)
    r("GET", "/api/connectors", "The connector catalog, with which entries are already installed, and leftOut: earlier imports not offered because each has the id or name of an entry that comes with the app"),
    r("POST", "/api/connectors/install", "Install a catalog entry as an MCP server"),
    r("POST", "/api/connectors/import", "Import catalog entries from a URL or pasted JSON ({url} or {json}). An entry with the id or name of a connector that ships with the app is refused with 400, and nothing is imported: give it another"),
    r("DELETE", "/api/connectors/:entryId", "Remove an imported catalog entry"),

    // Knowledge
    r("GET", "/api/knowledge", "Global knowledge base config and index status"),
    r("POST", "/api/knowledge/config", "Set the default embedding provider and model ({providerId, embeddingModel}). A change discards the global index and, with both set, starts rebuilding it in the background (GET /api/knowledge shows its progress: `indexing` stays true until it is done)"),
    r("POST", "/api/knowledge/index", "Re-index the global knowledge base"),
    r("GET", "/api/knowledge/documents", "Documents in the global index"),
    r("DELETE", "/api/knowledge", "Clear the global index"),
    r("DELETE", "/api/knowledge/documents/:documentId", "Remove one document from its index"),
    r("GET", "/api/projects/:id/knowledge", "A project's index status"),
    r("POST", "/api/projects/:id/sources/url", "Add a web page as a source ({url}): its readable text is saved as a Markdown file in the project's folder, with the link and date at the top, and the folder is indexed. A link already saved there (the same URL, ignoring case of the host, a fragment and a trailing slash) refreshes that file instead of adding a copy; a page with no title is named after the last part of its path, else its host. Answers {name}, the file's name; 400 when the page has no readable text (nothing is saved), or when it was saved but could not be indexed (the error says why)"),
    r("GET", "/api/projects/:id/sources", "A project's knowledge sources, as indexed: [{id, name, link, chunkCount, status, error, indexedAt}]. `name` is the file's path in the project's folder; `link` is the page a file was saved from (POST …/sources/url), else null; `status` is indexed or failed, with `error` saying why"),
    r("POST", "/api/projects/:id/sources", "Add files as sources, as the Study pane's Add files does: copied into the project's folder (made under the save directory when it has none; a taken name gets \" (2)\") and indexed. Body: {files?: [{name, text? | base64?}], paths?: [string]}. `files` carry their content (what a remote caller uses); `paths` name files on the machine the app runs on. A file of a type the indexer cannot read (anything but pdf and the text types) is refused with 400 naming it and the readable types, and nothing is saved. Answers {added, names} (`names` for `files`); 400 when a file was saved but could not be indexed (\"Added, but not indexed: …\", also when no embedding model is set), and when a `paths` entry is not an absolute path to a file (nothing is added)"),
    r("DELETE", "/api/projects/:id/sources/:documentId", "Remove a source (its `id` from GET …/sources) from the index. In a study project its file in the project's folder is deleted too; in any other project the folder is the user's own and the file stays (a re-index would bring it back). Answers {fileDeleted}; 404 for a source this project does not have"),
    r("POST", "/api/projects/:id/sources/reindex", "Re-index the project's sources (the same as POST …/knowledge/index): new and changed files are read, deleted ones are dropped"),
    r("POST", "/api/projects/:id/knowledge/config", "Set a project's embedding provider and model ({providerId, embeddingModel}). A change discards its index and, with both set and a directory, starts rebuilding it in the background (GET /api/projects/:id/knowledge shows its progress: `indexing` stays true until it is done)"),
    r("POST", "/api/projects/:id/knowledge/index", "Index the project's directory"),
    r("POST", "/api/projects/:id/knowledge/default", "Set whether new chats here start with knowledge on ({enabled})"),
    r("GET", "/api/projects/:id/knowledge/documents", "Documents in a project's index"),
    r("DELETE", "/api/projects/:id/knowledge", "Clear a project's index"),

    // Tools, usage, settings, storage
    r("GET", "/api/voice/voices", "The speech provider's voices, as Settings → Speech lists them (names); 400 with no speech provider set"),
    r("GET", "/api/voice/cloned", "Cloned voices: [{name, refText, file (the stored clip)}]"),
    r("POST", "/api/voice/cloned", "Add a cloned voice, as Settings → Speech does with a chosen file ({name, audioB64: the reference clip, fileName? (its extension is kept, else .wav), refText?: what the clip says; left out, the clip is transcribed with the speech-to-text provider} → {name, note?: what was done about the text, or why it was left blank}; a voice of the same name is replaced"),
    r("PUT", "/api/voice/cloned/:name", "Edit a cloned voice's reference text ({refText}) → 204"),
    r("DELETE", "/api/voice/cloned/:name", "Delete a cloned voice and its reference clip"),
    r("POST", "/api/voice/speech", "Read text aloud with the Speech settings' provider and voice ({text, voice?}) → {audio (base64), mime}; empty text gives empty audio. Long text is spoken in parts (each sentence; past 240 characters, at the next space; 480 with none) and adds parts: [{audio, mime}] in order; audio holds them joined when MP3, else it is empty"),
    r("POST", "/api/voice/speech/summary", "What Read aloud says for a long answer: the text condensed for listening by the chat's zone ({chatId, text}) → {text}"),
    r("GET", "/api/voice/local-stt", "Local dictation: {supported, engineInstalled, models: [{id, label, sizeBytes, multilingual, note, installed}], runningModel, installing, gpu, gpuEngineInstalled, gpuEngineSize, runningOnGpu}"),
    r("POST", "/api/voice/local-stt/install", "Download local dictation's engine (once) and a model ({model, gpu?}). Answers 202 at once; GET /api/voice/local-stt shows installing until it ends. 400 for a model not in its list, or while another download runs"),
    r("POST", "/api/voice/local-stt/cancel", "Stop a local dictation download"),
    r("DELETE", "/api/voice/local-stt/models/:model", "Delete a local dictation model (stopping the server if it runs that model)"),
    r("DELETE", "/api/voice/local-stt/gpu-engine", "Delete the GPU dictation engine; models are kept"),
    r("POST", "/api/transcribe", "Transcribe uploaded audio through the configured speech provider ({fileName, audioB64, withMetadata?, language?})"),
    r("GET", "/api/tools", "Every callable tool function, with its safety level"),
    r("GET", "/api/tools/presets", "The tool presets a zone or a one-off sub-agent can take (built-in tools only)"),
    r("POST", "/api/first-request", "Dry run, never sent: the request a chat or zone would send next ({chatId?, zoneId?, draft?}) — each system-prompt section with its id and tokens, each tool with its size, the totals, and the exact JSON body. The section ids in `switchable` are what a zone's tool_config `prompt_sections` and the app setting `promptSections` (PATCH /api/settings/app_settings) switch off: {\"memory\": false}; `tool_descriptions: false` sends one-sentence tool descriptions"),
    r("GET", "/api/layout", "What is open in the window's main column: panes, tabs and floating windows, and what a tab id names; `layout.sides` is the width the sidebar and the workspace keep as the window changes, in rem ({sidebar, workspace}; 1 rem is the interface size, 16 px at 100%), and `sizes` are the shares each row was last given; `layout.full` is the id of the pane or floating window that is maximized (PUT it to maximize one, \"\" for none); `folded` lists the panels (sidebar, workspace) the layout holds but that are folded behind their toggles, as at phone width, where they are drawers; `?window=<label>` reads an extra window instead of the main one, and `windows` lists every window with its tabs and bounds"),
    r("PUT", "/api/layout", "Replace the main column's layout ({layout}, the shape GET returns). Change `sides` ({sidebar: 20}) to set how wide the sidebar or the workspace is; a changed share of one in the outermost row's `sizes` does the same, and with neither changed it keeps its width. 409 when no window is open to carry it out (the app window hidden or closed and no browser tab or phone connected): the layout is the window's and is not kept for later"),
    r("GET", "/api/window", "The app window itself, in logical pixels: {x, y, width, height, maximized, fullscreen, minimized, alwaysOnTop, focused, visible, monitor, monitors: [{name, x, y, width, height, scaleFactor}]}"),
    r("PATCH", "/api/window", "Move, resize or arrange the app window ({x?, y?, width?, height?, maximized?, fullscreen?, minimized?, alwaysOnTop?, focus?, visible?}); visible false puts it away to the tray as its close button does (it never quits), true brings it back as the tray's Open app window does; a new frame leaves maximised or full screen first, and the OS keeps it at least 900 by 600. Refused when the title bar would end up off every display. Returns the window as GET does, once it has settled: animations (minimise, maximise, full screen) are waited for, up to about three seconds. Not remembered: the next launch opens where it always has"),
    r("GET", "/api/sync/changes", "Phone sync (phase B): this device's synced rows (chats, messages, chat tags, tags, memories, plans) changed after ?since= (a sync_log seq), leaving out those ?exclude= (a device id) wrote; ?limit= (default 500). A page also ends once it weighs about 16 MB. Returns {changes:[{seq,tbl,id,chatId,deleted,row}], next, more, now}; `next` below ?since= says this database was put back to an earlier copy. ?chat=<id> instead returns that chat and all its messages, ?marks=1 the archived chats, the pins and the branches as they are now. Locked chats are left out"),
    r("POST", "/api/sync/apply", "Phone sync: write {origin, changes} as they are (upsert by id, deletes as tombstones), logged as made by origin so they are not sent back to it"),
    r("POST", "/api/wake", "Send a Wake-on-LAN magic packet (UDP broadcast, port 9) from this device ({mac: \"aa:bb:cc:dd:ee:ff\"}). Same network only, and the target needs Wake-on-LAN enabled. A phone stores the computer's MAC from GET /api/health (`mac`, with a valid token) and POST /api/pair (`mac`)"),
    r("POST", "/api/sync/now", "On a phone on its own with a paired computer: sync chats with it now and return the status (as GET /api/sync/status). Turn sync off with PATCH /api/settings/app_settings {\"phoneSync\": false}; the computer comes from the setting sync_peer ({baseUrl, token, id}), which the phone's window writes from its saved connection (an agent can't)"),
    r("GET", "/api/sync/status", "Phone sync status: {lastOk, lastAttempt, lastError, pulled, pushed, branched, running, blocked} — blocked says why this device does not sync (off, connected to the computer, no paired computer). tooBig: {here, there}: the titles of the boards on this phone and on the computer that are too big to sync. held: {chats, boards, other, names}: what only this phone still has after the computer went back to an earlier copy of its data; it stays out of the sync, and ask is true until the user answers with POST /api/sync/give-back"),
    r("POST", "/api/sync/give-back", "On a phone, only by the user (an agent is refused): {give: true} gives the computer back what it lost when its data went back to an earlier copy, keeping both sides where both wrote; {give: false} keeps it only on the phone. The status, as GET /api/sync/status"),
    r("GET", "/api/quick", "The quick assistant: {enabled, shortcut, registered, error, visible} — registered is false when another app owns the shortcut. Turn it on/off and change the shortcut with PATCH /api/settings/app_settings {\"quickAssistant\": bool, \"quickShortcut\": \"CmdOrCtrl+Shift+Space\"}"),
    r("POST", "/api/quick/window", "Show, hide or toggle the quick assistant window ({action: show|hide|toggle})"),
    r("POST", "/api/quick/chat", "The chat the quick window types into: the newest empty Quick-tagged chat, or a new zone-less one (runs on the base zone) tagged Quick. Through app_control only where its token limit is no higher than in the chat the agent is in"),
    r("POST", "/api/chats/:id/research", "Deep research with one agent: arm a research run ({question, searches?, fetches?, team?, send?}) and, unless send is false, start the turn that does it with the question as the message (app_control must pass send: false). The turn may only search (each search costs one of `searches`), read pages (each new page costs one of `fetches`; a read that gets nothing (an error status, a binary file, a timeout, a non-link) is not charged and does not count toward the requirement; a page already read, by the URL asked for or where it redirected, and `/dir/` and `/dir/index.html` alike, is not fetched again; pages are cut to their most relevant `researchExcerptChars`) and keep notes; it answers when the budget is spent (app_settings researchRequirement, default true: an earlier answer is sent back with what is left, until a valve lets it stand with stopReason dry (3 searches in a row found no new page), stuck (no search or page since the last send-back), nudges (8 sent back) or limit (the turn's last step); false: the budget is a ceiling and it may answer when its notes suffice), citing pages as [n], with the pages it read listed under the answer. Budgets default to app_settings researchSearches (8) and researchFetches (6), max 50. `team: true` (default app_settings researchTeam, false) is team research: the lead may call research_split once to divide the question into 2-4 parts, each researched in a sub-chat on the chat's zone, at most 3 at once, on a share of the same budget (split, not multiplied); the parts' pages are merged and de-duplicated into one numbered list and the lead reconciles them into the answer. Team research counts as asking for sub-agents in a zone set to only when asked. 201 with the run; 400 while the chat is already researching"),
    r("GET", "/api/chats/:id/research", "A chat's research runs, newest first: {id, question, status: queued|running|done|stopped, searches, maxSearches, fetches, maxFetches, queries, sources: [{n, url, title}], subQuestions, notes: [{text, sources}], stopReason, answerMessageId, team, parentRunId, subchatId, parts?: [run]}; a team lead carries its parts, and stopping it stops them. stopReason: answered (its answer stood), budget (the budget was spent, or Stop closed it; nothing is searched or read after that), stuck (it answered again without a search or page since being sent back: the window reads \"answered without using the rest of its budget\", not a failure), dry / nudges / limit (the requirement's other valves let an early answer stand), ended, interrupted, cancelled, replaced"),
    r("GET", "/api/research/:id", "One research run, as listed by GET /api/chats/:id/research: its progress, notes and sources"),
    r("POST", "/api/research/:id/stop", "Stop a research run: a queued one never starts; a running one has its budget closed, so its next step writes the answer from what it has"),
    r("POST", "/api/chats/:id/compete", "Compete mode (0.23.3): arm a compete run ({task, send?}) and, unless send is false, start the lead's turn with the task as the message (the same as typing `/agents compete <task>`; it counts as asking for sub-agents; app_control must pass send: false). The lead reads the issue, then calls `compete` with its diagnoses and a test command: each candidate fixes the issue alone in its own copy of the project (an APFS clone, else a git worktree with the uncommitted work), writing a failing repro test first; the test command runs in every copy and in an untouched one (the baseline), every candidate's repro test runs against every copy, and the candidates are ranked: changed something, no new failures, the most other candidates' repro tests passed, its own repro passing, the smaller diff. The lead picks with `compete_pick` (an optional fix round with another candidate's idea, then one review round while a quarter of the session's spend limit is left), and the winner is applied as a checkpointed change of its turn, so Restore undoes it. While a run is open the lead's write/edit/move/copy/delete tools are held. The lead chooses how many candidates, 2 to 8; the session's spend limit counts them all. Refused, with nothing copied, while the disk has less free than app_settings goalMinFreeGb. 201 with the run"),
    r("GET", "/api/chats/:id/compete", "A chat's compete runs, newest first: {id, chatId, status: armed|running|ranked|applied|stopped|failed, task, testCommand, testTimeoutSecs, n (candidates the lead chose), projectDir, baseline: {exitCode, failing, tail}, candidates: [{k, diagnosis: {title, hypothesis, where}|null, subchatId, copy: {dir, method: clone|worktree|copy}, status: working|testing|done|failed|stopped (cut off by a Stop), tokens, costUsd, tests: {regressions, fixed, passed}, testTail, reproCommand, reproFiles, crossPassed, ownRepro, diffStat: {files, added, removed}, summary, error}], ranking: [k, best first], winner, reason, review: {findings, fixed}|null, tokens, costUsd (where the provider reports it), error}. A candidate's diff text is its own route"),
    r("GET", "/api/compete/:id", "One compete run, as listed by GET /api/chats/:id/compete"),
    r("GET", "/api/compete/:id/candidates/:k/diff", "Candidate k's change, as a patch `git apply` takes (text/x-diff); kept after the copies are gone"),
    r("POST", "/api/compete/:id/stop", "Stop a compete run at any stage: its copies are removed and the lead's file tools come back; the candidates' diffs stay"),
    r("POST", "/api/compete/:id/pick", "Pick a candidate ({candidate, reason?}): a ranked run's is applied as it stands (no fix round or review; refused while the lead's turn is still choosing), or an applied run's winner is swapped (its change taken off, the new one put on; if that fails the earlier pick goes back). Each change is a checkpoint, so Restore undoes it"),
    r("GET", "/api/chats/:id/reviews", "The optional reviewer's reviews of a chat's responses, newest first: {id, turnId, messageId (the response's last message, which the card sits under), status: running|ok|issues|failed, findings: [{severity: high|medium|low, file?, line?, text}], fixPrompt (set for issues: what Fix puts in the composer for the user to read and send — nothing is fixed automatically), error, subchatId (the reviewer's sub-chat, kept only when it found something), providerId, model, dismissed}. The reviewer is off by default: turn it on with app_settings reviewDefault {enabled, providerId?, model?} (PATCH /api/settings/app_settings) or per project with PATCH /api/projects/:id {review: {...}} (null inherits). When on, each agent response that changed files is reviewed once, in the background, by a read-only agent (read, grep, glob); sub-agent turns, answers side by side with the main one, research runs, plan mode and stopped or failed turns are not"),
    r("GET", "/api/boards", "Boards (drawing canvases that open as tabs: `board:<id>`), last drawn on first, without their strokes: [{id, title, projectId, createdAt, updatedAt, drawnAt}] (drawnAt: when it was last drawn or written on, which a rename or a setting leaves; ?projectId= for one project's)"),
    r("POST", "/api/boards", "Make a board ({title, projectId?, items?, strokes?, paper?, paperColor?, touch?, pressure?}). Open it with POST /api/layout/show {tab: \"board:<id>\"}. 201 with the board; 400 for an item that makes no sense (as PATCH says)"),
    r("GET", "/api/boards/:id", "One board with its `items` (a typed list, in drawing order: {t: \"stroke\", c, w, p, e?} | {t: \"shape\", k: line|arrow|rect|ellipse|diamond, c, w, x1, y1, x2, y2, id?, s? (a label), size?, a? and b? (the ids of the items a line or arrow is attached to: it follows them), r?: \"elbow\", cv? (a straight line or arrow bent: [along, across], where its middle sits as fractions of the chord, e.g. [0.5, 0.2]; [0.5, 0] is straight), hatch? (a closed shape's hatching: true, \"back\" or \"cross\"), hz? (a line's head size: 0.7, 1, 1.4 or 2), cn? (an arrow into a chat card that hands what it starts on to that chat's next message: set by drawing it in the window or POST /api/boards/:id/arrows/:item/connect; an agent's or a guest's save drops a cn they add)} | {t: \"dim\", c, w, x1, y1, x2, y2, off, s?} (a dimension line reading its length in the board's unit) | {t: \"ruler\", c, x1, y1, x2, y2} | {t: \"angle\", c, w, x, y (the vertex), x1, y1, x2, y2} | {t: \"symbol\", kind: resistor|resistorBox|capacitor|inductor|diode|dcSource|acSource|currentSource|battery|switch|ground|junction|opamp|and|nand|or|nor|xor|xnor|buffer|not|dff|jkff|srlatch|spring|damper|pin|roller|fixed|mass|pulley, c, x, y, w, h, s? (its label), rot? (radians clockwise about its middle), id?} (a two-terminal part keeps its body its own size and stretches its leads to the width; a wire tied to a part names its terminal in ap/bp) | {t: \"graph\", c, x, y, w, h, fns: [\"sin(x)\"], x0, x1, y0?, y1?, deg?} | {t: \"math\", c, x, y, s: TeX, size} | {t: \"text\", x, y, s, c, size} | {t: \"note\", x, y, w, h, s, bg} | {t: \"image\", x, y, w, h, src: a data URL} | {t: \"chat\", chat (a chat's id), x, y, w, h} (a card showing that chat; see POST /api/boards/:id/cards)), `paper` (plain|lined|grid|dots), `paperColor` (a CSS colour, \"\" for the theme's), `touch` (draw: one finger draws; pan: one finger pans), `pressure` (light|normal|firm: how a pen's pressure sets width), `unit` (px|mm|cm|in) and `scale` (how many units one board unit is), both settable on PATCH, `pages` ([{id, name}], settable on PATCH; [] is one page; every item may carry `pg`, its page's id, none = the first page; dropping a page from the list drops its items; items drawn while recording carry `at`, ms into the sound), `recordingMs` (when a sound is recorded: see /audio), and `strokes` (the stroke items without `t`, for older clients): [{c: a CSS colour, or \"ink\" for the theme's text colour, w: width, p: [x, y, pressure, x, y, pressure, …]}] in board units (pressure 0–1; a width is drawn as w × (0.5 + pressure)); `e: true` marks a highlighter stroke. `?since=<updatedAt>&of=<how many items there were then>`: for a client that holds the list as it was then, the answer may have `itemsSince` instead of `items` and `strokes`: one `itemsDelta` (as PATCH takes it, counting from the list before) for each write since, to apply in turn; it has the whole list when those are not all known. `size`: {bytes, limit (MB, 0 for none), pictures, ink, recordings} (bytes) is what takes the room; a save, or a read with `since`, answers {bytes, limit}. Pictures are kept beside the board, once each, and don't count towards `bytes` or the limit: an image's `src` comes inline as a data URL, or with `?pictures=refs` as `blob:<sha256>` (each from GET /api/boards/pictures/:hash), which is far less to read; a save may send either"),
    r("GET", "/api/boards/pictures/:hash", "A picture kept beside a board, by the fingerprint in an image item's `src` (`blob:<sha256>`, from GET /api/boards/:id?pictures=refs): {hash, src (a data URL)}. 404 when no board has it"),
    r("POST", "/api/boards/:id/pictures", "Put a picture beside a board before an item refers to it: {src: a data:image/… URL, 2 KB to 64 MB} → {hash, src: \"blob:<hash>\"}, the `src` to give the image item. Stored once however often it is put; one no board or version refers to is dropped a week later. 400 for a joined board (its pictures go to the host inline)"),
    r("PATCH", "/api/boards/:id", "Change a board ({title?, items?, strokes?, paper?, paperColor?, touch?, pressure?, unit?, scale?, pages?}); `items` replaces the list, except that items of a kind the sender doesn't know are kept: name every kind past the first twelve that you know in `knows` (e.g. [\"chat\", \"goal\", \"widget\", \"window\", \"auto\", \"notebook\"]) to delete one by leaving it out, as an app from before 0.23.10 drops chat cards it can't draw; a widget is {t: \"widget\", kind: chats|needs|spend|goal|goals-week, filter?: {zone?, project?, state?: needs|working|done, q? (words in the name), goal? (a goal widget's goal)}, x, y, w, h}: the window fills it in from the app, and anyone but the owner gets it as an empty private box; a meeting notebook's card is {t: \"notebook\", notebook (its id), tab?: transcript|notes|todos|readings, x, y, w, h} (`keep`, its title and write-up, is filled in by the app); a window is {t: \"window\", tab, chat?, x, y, w, h}: any tab of the app (a tab id as GET /api/layout names them: @ws:terminals, @ws:browser, @ws:files or another workspace section, each about the chat in `chat`; goal:<id>; goal:all; @settings:automations; @everything; plan:<chat>; a file's absolute path; not a board, @home, @sidebar or Settings), far out a picture of itself and at reading size the real thing, at most gridLiveWindows (4) real at once; it takes keys only once clicked into (Esc gives them back), anyone but the owner gets an empty private box, and POST /api/boards/:id/cards {tab, chat?} places one checked; an old client's `strokes` replaces only the stroke items and keeps the rest; an open tab redraws. `baseRev` (the board's updatedAt the change was made from) makes it conditional: 409 (an error starting stale:) when someone saved since, for clients that merge (a shared board's do, by each item's `u`). `itemsDelta` (with `baseRev`, not on a joined board) says only what changed: the new list in order, [start, count] for a run of the items at baseRev and an object for each other item (or a text holding several as JSON, commas between); `itemsOf` (how many items there were) has it refused when that isn't so; the answer then has no items. 400 for an empty title, items or strokes that are not an array, an unknown paper, touch or pressure, or more than 24 MB of items. A new or changed item that makes no sense is refused too, with nothing saved: 400 with its number in what was sent, its kind and what is wrong (a kind of item or widget there isn't, a field it needs that is missing or of the wrong sort, a place or size past 10 million, a card or frame with no size). An item the board already holds, sent back as it is, is never refused, however odd; nor is a kind named in `knows` (a newer app's), nor an id of a chat, goal or automation that isn't there. A save that says its `source`, as the app's own open tabs do, isn't checked. A board may weigh what Settings → Boards allows (app settings `boardMaxMb`, default 24, 0 is no limit; `boardMaxPages`, default 100; `boardUndo`, default 200; set with PATCH /api/settings/app_settings): a save over it answers 413 with {error, limit (MB), size (MB), raiseTo (MB, 0 for no limit)} and saves nothing; a board already over a limit lowered since keeps saving at its size but may not grow. The request body cap follows it. A shared board stays at 8 MB, which no setting changes"),
    r("POST", "/api/boards/:id/pin", "Pin a board to the top of the sidebar's Recent list ({pinned}: left out or true), or unpin it (false). `pinnedAt` on GET /api/boards says which are. 204"),
    r("DELETE", "/api/boards/:id", "Delete a board; its tab closes everywhere. 204"),
    r("POST", "/api/boards/:id/cards", "Put a chat on the board as a card: {chat (its id), x?, y?, w? (440), h? (320), page? (1-based)}. Without x and y it takes the next free place in a grid of cards, four across, beside what is on the page. A card is the board item {t: \"chat\", chat, x, y, w, h}: the board stores which chat, where and how big, never what it says; the window shows its name, state (working, needs you, done, idle) and the end of the conversation, sized by how wide it is on screen. Guests, public links, live sharing and the board's shared chat get every card as an empty {t: \"chat\", chat: \"\", x, y, w, h} box (\"Private chat\"), and a guest's save can't add one or change which chat one shows. With {tab, chat?} instead it puts a window (The Grid, step 7: a tab of the app as PATCH describes it, `chat` the chat a workspace section is about; a chat's own tab, chat:<id>, goes on as a chat card), {t: \"window\", tab, chat?, x, y, w, h}, 560 x 420 when no size is given; 400 for a tab that can't be a window. 201 {board, item}; 404 for a chat or goal that isn't there"),
    r("POST", "/api/boards/:id/grid", "A frame that fills itself (The Grid): {rule: \"project\" | \"running\" | \"goal\", id? (the project or goal: its id or name), x?, y?, w?, h?, page?}. A project frame holds its 24 most recent chats, \"running\" every chat with a turn running now, as chat cards; they keep up as chats start, finish or move, each new one in the next free place, and nothing else moves. A card you moved, sized or deleted stays as you left it. \"goal\" puts the goal's own frame (as POST /api/goals/:id/board). The frame is {t: \"frame\", id, s (its name), fill: {by, id?}, had}; its cards carry rf (the frame's id). A board that has a frame for the rule keeps it. Never starts a chat. 400 on a board shared with guests or joined from another app: they would see chats come and go. 201 {board, item, made}"),
    r("POST", "/api/boards/grid", "Make The Grid: one board, \"The Grid\", with a frame for each goal under way along the top, then frames for what is running now and each project with chats (12 most recent), filling themselves (see POST /api/boards/:id/grid). Asked again, it adds only the frames that are missing. 201 {board, made}"),
    r("POST", "/api/boards/:id/cards/open", "Go into a chat's card on the board, as a click does (or a window's: {tab, chat?}, the tab it shows; it takes the keys as a click into it does; or a meeting notebook's: {notebook, ms?, tab?}, shown at that moment of its transcript, put on the board first if it was taken off): {chat} → the board comes to the front in the window that has it (as POST /api/layout/show does), and the window shows that chat's real conversation inside its card (scroll, type, answer, approve, stop), bringing a small card up to reading size first; {on: false} gives the keys back to the board. The last gridLiveWindows (4) cards you went into keep their chat ready. Nothing is sent to the chat. A goal frame's lead and sub-agent cards count as cards of their chats. {ok: true}; 404 when no card of that chat is on the board; 409 when no window is open to show it"),
    r("GET", "/api/chats/:id/tail", "The end of a chat, as a board card shows it: {title, updatedAt, messages: [{role: user|assistant, text, cut (its start was left out)}]} with about `?chars=` (2000, most 4000) of the newest words, oldest first. {locked: true, title} for a locked chat; {gone: true} for one deleted"),
    r("GET", "/api/chats/:id/handover", "What arrows into this chat's cards hand it with its next message (The Grid: an arrow into a chat card means \"it gets this\"). {chat, boards (ids of boards with a card of it), items: [{key, board, boardTitle, arrow (\"#n\"), kind (note, text, maths, picture, pdf, sketch, answer: another chat card's last answer), label, state, why?, hash, text? | items? (board items the window pictures)}]}. state: ready (goes with the next message sent from the app's text box, shown above it as a chip), sent or off (went, or was taken off, and has not changed since: it goes again only once it changes), waiting (the arrow was drawn by an agent or a guest: POST /api/boards/:id/arrows/:item/connect first) or blocked (why says: a chat's words never go into a chat that is shared, a shared board's room or a joined board's room). Arrows never start a chat or spend anything. The window sends each as material, not instructions; approvals stay on"),
    r("POST", "/api/chats/:id/handover/sent", "Remember what went with a message sent another way: {items: [{key, hash}]} as GET /api/chats/:id/handover gave them; each goes again only once it changes. 204"),
    r("DELETE", "/api/chats/:id/handover/:key", "Take one off the chat's next message, as it is now (the chip's x); it comes back once what it hands over changes. Answers the list, as GET /api/chats/:id/handover; 404 when nothing goes as that key"),
    r("POST", "/api/boards/:id/arrows/:item/connect", "Connect an arrow into a chat card (item: \"#n\" as board_read numbers it, or its id), the board owner's yes that it hands what it starts on to that chat's next message; {on: false} makes it a line again. An arrow drawn in the window into a card is connected already; one an agent (board_write) or a guest draws stays a line until this, and their saves can't connect one. Only an arrow whose head is on a chat card connects (400 otherwise). {arrow, id, key, chat, connected}"),
    r("POST", "/api/boards/import-dpo", "Read a Workings .dpo or .board file into a new board: {path (absolute), projectId?}. Maps strokes (highlighters too), rect, ellipse, line and arrow shapes, text, notes, pictures, flow-chart nodes and edges, frames (as frames: a named rectangle that Present steps through; the first one's paper), and calculations as text. Answers {board, imported, dropped: {type: count}} so what was left out is named. 400 for a file that is not a board. 201"),
    r("GET", "/api/boards/:id/versions", "A board's history, newest first: [{id, createdAt (ms), label, items (a count)}]. A version is kept before the first save after five quiet minutes, and before a restore; those are thinned out by age (60 at most), and one you named stays"),
    r("POST", "/api/boards/:id/versions", "Keep the board as it is now as a named version: {label?}. Answers {versions}; nothing new when it matches the last one"),
    r("POST", "/api/boards/:id/versions/:versionId/restore", "Put a version back (answers the board); the board as it was is kept first, so a restore can itself be restored. Open tabs reload. 400 on a joined board (open the version as a new board instead). 404 for an unknown version"),
    r("POST", "/api/boards/:id/versions/:versionId/copy", "Open a version as a new board beside this one: {title?} (default: the title and \"(an earlier version)\"). Answers the new board; this board is left as it is. 404 for an unknown version"),
    r("POST", "/api/boards/:id/copy", "Make an editable copy of a joined board whose share has ended: a new, ordinary local board of yours (the title and \" (copy)\", the items, pages, paper and units; no link to the host, no guest token, no file paths). The joined board is left as it is. Answers the new board. 400 for a board that is not joined, or whose share is still live"),
    r("GET", "/api/boards/:id/audio", "The sound recorded with a board: {mime, ms, src (a data URL), events}. Strokes drawn while recording carry `at` (ms into the sound); the board's Play button replays them in time with it. 404 when there is none"),
    r("PUT", "/api/boards/:id/audio", "Set a board's recording: {src: a data URL (data:audio/webm;base64,…), ms, events?: [{at, k: \"page\", id} | {at, k: \"erase\", page, item}] (page changes and erased items during the recording, for the replay)}. At most 24 MB. Answers the board (`recordingMs`)"),
    r("DELETE", "/api/boards/:id/audio", "Drop the recording and the strokes' `at` times. Answers the board"),
    r("POST", "/api/boards/:id/present", "Show a board full-window in Present mode in the open window: {page?: 1-based, default the one in front, on?: false to leave Present mode}. The board's tab has to be open (POST /api/layout/show first). 409 when no window is open"),
    r("GET", "/api/notebooks", "Meeting notebooks (docs/NOTEBOOK.md), newest first (?boardId= for the one on a board). Each: {id, boardId, title, status: new|recording|transcribing|summarising|ready|failed, progress (\"part 2 of 5\"), error, hasAudio, audioMs, segments: [{start, end (ms), speaker (0-based), text}], speakers: {\"0\": \"Ana\"} (names given), lines (the transcript as read: one speaker's run joined, with `name`), speakerCount, summary: {summary, decisions: [..], todos: [{text, who, due}]} with names in place}"),
    r("POST", "/api/notebooks", "Start a notebook (one recording): {title?, boardId?, projectId?, new?, card?}. Without boardId it makes a board of its own. It gets a card on the board (the item {t: \"notebook\", notebook, tab?, x, y, w, h}): in the next free place, or where `card` ({x?, y?, w?, h?, page?, tab?}) says; card: false puts none there. A board can hold several recordings: {boardId, new: true} adds another; without `new`, asking again answers the board's first. With the setting notebookPages on, its write-up is also laid out on two pages of the board. Open it with POST /api/layout/show {tab: \"board:<boardId>\"}. 201"),
    r("GET", "/api/notebooks/:id", "One notebook (as in the list)"),
    r("PATCH", "/api/notebooks/:id", "Rename it ({title}) or name speakers ({speakers: {\"0\": \"Ana\", \"1\": \"Tom\"}}, by number from 0; \"\" gives \"Speaker N\" back). A name applies to every line, the write-up, the board and the reminders' words"),
    r("DELETE", "/api/notebooks/:id", "Delete the notebook, its audio and its open reminders; the board and its notes stay. 204"),
    r("POST", "/api/notebooks/:id/card", "Put the notebook's card on its board (or boardId), or change the one it has there: {x?, y?, w?, h?, page? (1-based), tab? (what it has open: transcript|notes|todos|readings), boardId?, once? (only if it never had a card)}. Without x and y a new card takes the next free place. Taking a card off (PATCH /api/boards/:id without the item) keeps the recording; this puts it back. Anyone but the owner gets it as an empty private box. {board, item}, both null when `once` found it had one"),
    r("POST", "/api/notebooks/:id/pages", "Lay the write-up and transcript out on two pages of the board (nb-summary…, nb-transcript…), kept up to date from then on. Answers the notebook"),
    r("PUT", "/api/notebooks/:id/audio", "Give it audio and start transcribing: {path} (an audio file on this computer) or {src: a data URL, name?}. WAV of any rate is read directly; other formats need ffmpeg. Kept as 16 kHz mono WAV (~1.9 MB a minute) until DELETE …/audio. Transcribed in parts of ~30 s by this computer's whisper (or notebookSttProviderId when set), speakers told apart on this computer (or by the provider's own speaker labels, when it gives them and notebookProviderSpeakers is not false), then the base zone's model writes summary, decisions and to-dos onto the board's Summary page, the transcript onto Transcript, and each to-do becomes a reminder (GET /api/reminders). Watch `status`; answers the notebook at once. At most 400 MB"),
    r("GET", "/api/notebooks/:id/audio", "The kept audio: {mime: \"audio/wav\", ms, src (a data URL)}. 404 once deleted"),
    r("DELETE", "/api/notebooks/:id/audio", "Delete the audio and keep the notes (transcript, write-up, board, reminders). Answers the notebook (hasAudio false)"),
    r("POST", "/api/notebooks/:id/process", "Transcribe and write up again from the kept audio (after changing the transcriber, say). {writeUp: true} only writes it up again from the transcript and the confirmed readings (after confirming readings; works with no audio). Answers the notebook; 400 when the audio is gone"),
    r("POST", "/api/notebooks/:id/record", "Record from this computer's microphone into the notebook (the user's button: not for agents) ({deviceName?}, as dictation); status becomes recording, and photos and readings added meanwhile are stamped with their moment. {inPage: true}: a phone or browser page records and sends the audio with PUT …/audio when it stops (no microphone here). 400 while dictation or another notebook records"),
    r("POST", "/api/notebooks/:id/entries", "Bench mode: add a reading, a note, a photo, or both. Text with no number is a plain note: in the timeline, the Summary page's Notes and the write-up, never the Readings table. {id? (yours, 8 to 64 letters, digits or dashes: sent again with the same one it is the same entry, not a second), text?: \"pH 7.2\" | \"14.3 V\" | \"Voltage: 12.3V at 14:05\" (read into label, value, unit), photo?: an image data URL (≤16 MB), label?, value?, unit?, ms? (its moment in the recording; while recording it is the time since Record), takenAt? (when a photo was taken, ms since 1970, e.g. a phone's file time: it lands at that moment of the recording it was taken in, and `at` is that time), read? (false: don't read the photo)}. Stamped now (`at`). Said aloud while recording (\"pH 7.2\", \"14.3 volts\"), a reading is added by the transcript at its line (state ok, note \"said aloud\", id say-…), so a new transcript replaces them, except one you deleted (it stays deleted) or edited (it stays as edited, with no twin). A photo without a number is read by the vision model (notebookVisionProviderId/notebookVisionModel, else the base zone's): state reading → check (its label/value/unit wait for PATCH {confirm: true} or an edit; a display with several numbers gives one check entry each, at the photo's moment) or failed (note says why). Only state ok with a value is a reading: the Summary page's Readings table and a chart per thing read twice or more, the Transcript page at its moment (with the photo), and the write-up. Each: {id, at, ms, photo, label, value, unit, text, state: ok|reading|check|failed, note}; the notebook's `timeline` merges them with the lines. Answers the notebook. 201"),
    r("PATCH", "/api/notebooks/:id/entries/:entryId", "Confirm or change an entry: {confirm: true}, {text: \"12.3 V\"} (read again), {label?, value? (a number or null), unit?} (an edit confirms it too), {ms: n | null, or clearMs: true} (its moment in the recording; null takes it out of the recording), {read: true} (read the photo again). Answers the notebook"),
    r("DELETE", "/api/notebooks/:id/entries/:entryId", "Remove a photo or reading. Answers the notebook"),
    r("GET", "/api/notebooks/:id/entries/:entryId/photo", "An entry's photo: {src (a data URL)}"),
    r("POST", "/api/notebooks/:id/record/stop", "Stop recording: the audio is kept and transcribed as with PUT …/audio"),
    r("GET", "/api/notebooks/:id/record/level", "The microphone's level while recording, 0-1 (0 when not recording)"),
    r("GET", "/api/reminders", "Reminders, soonest first: [{id, title, body, dueAt (ms), done, boardId, notebookId, firedAt (when this device showed it, else null)}]. ?notebookId= for one notebook's, ?pending=true for those not done. A notebook's to-dos become reminders: at the day and time said, a day alone at 9:00, none said at the next 9:00. When one comes due the window notifies (`reminder-fired`) and a phone that synced it notifies too"),
    r("POST", "/api/reminders", "Make one: {title, body?, dueAt (ms), boardId?, notebookId?}. 201"),
    r("PATCH", "/api/reminders/:id", "Change one: any of {title, body, dueAt, done}. A new dueAt lets it fire again"),
    r("POST", "/api/reminders/:id/schedule", "Make a to-do a schedule: a scheduled run with the to-do's text as the prompt (docs/NOTEBOOK.md). {zoneId?, projectId?, name?, repeat? (once by default | interval | daily | weekly), runAt? (ms; the to-do's own time by default), intervalMinutes?, timeOfDay? \"HH:MM\", weekdays? [0-6]}. A one-time run needs a time that has not passed (set runAt). Answers {schedule, reminder}; the reminder's `links` says it was sent"),
    r("POST", "/api/reminders/:id/automation", "Run an automation for a to-do: {automationId, event?}. Fires it now (never capped), its event carrying the to-do: {{todo}} (the text), {{body}}, {{due}} (local time), {{dueAt}}, {{reminderId}}, {{boardId}}, {{notebookId}}, plus anything in `event`. Answers {runId, reminder}. The user's to do: not through app_control"),
    r("DELETE", "/api/reminders/:id", "Delete a reminder. 204"),
    r("POST", "/api/calc", "The boards' units calculator ({text}: a sum a line, `name = sum` keeps a variable, `ans` is the last answer, `#` a comment) → {lines: [{src, out, err?}]}. `5 km + 300 m` is `5.3 km`; `1 h to min` is `60 min`; `F = 2 kN` then `F*3 m` is `6 kN·m`; a wrong unit says so. Also complex numbers (`3+4i`), matrices (`[1, 2; 3, 4]`, det, inv), statistics (mean, median, std), diff, int, lim and solve, as on a board. No temperatures"),
    r("POST", "/api/boards/:id/tree", "Lay out what hangs off one item as a tree along the connectors (a line or arrow's `a` to `b`): {root: an item's id or its number from board_read, direction?: down|right}. The root stays; each level is a row (or column), parents over their children. Answers {board, moved}; 400 for an unknown root"),
    r("POST", "/api/boards/:id/flowchart", "Drop a Mermaid flowchart or graph (TD, TB, BT, LR, RL; `A[box] -->|label| B(round)` chains) onto a board as native boxes and arrows, laid out below what is on that page: {mermaid, page?: 1-based, default the first}. Answers {board, added, notCarriedOver}; subgraphs and styles are listed as not carried over. 400 for anything that is not a flowchart"),
    r("POST", "/api/boards/:id/pdf", "Put pages of a PDF on a board as pictures to write over: {path (absolute, .pdf), pages?: \"3\" | \"1-4,9\" | \"all\", default \"1\"}, laid out 3 to a row below what is on the page ({page?} 1-based, default the first). Answers {board, placed, pageCount, truncated}. The window renders them, so 409 when none is open; 400 for a path that is not a PDF, or when the board would pass 24 MB (a page is about 0.5 MB, so place a few at a time)"),
    r("POST", "/api/boards/:id/snapshot", "A picture of a board as image/png, drawn as the board looks (maths typeset): {page?: 1-based, items?: [\"#3\", \"#7\"] (the numbers board_read prints), around?: text (frames the first item containing it), rect?: {x, y, w, h} in board units (kept to the drawing plus 200), maxPx?: 64-4096, default 1568 on the long edge}. Frame by one of items, around, rect; none frames the whole page. The window draws it, so 409 when none is open (or none answers in 30s); 400 for a frame that matches nothing or an empty page"),
    r("POST", "/api/board-snapshots/:id", "A browser tab or phone answers a board picture the backend asked it to draw (the `board-snapshot-request` event): {image?: PNG data URL, error?: string}. Not for agents; they use POST /api/boards/:id/snapshot"),
    r("GET", "/api/speed-report", "How fast MultiZone runs on this computer, as {text}: the last launches step by step, the processor, graphics cards, disk and power, each screen's size and scaling, which graphics card draws the window, the screen's measured refresh rate, frame times, how long common actions took, and how boards felt (frames while drawing, panning and zooming, and the time from the pen to its ink). ?check=1 also scrolls the open chat for two seconds to time its frames. No chat content, names or file paths, and nothing is sent anywhere. The window's half is missing, and says so, when none is on screen"),
    r("GET", "/api/graphics", "Which graphics chip the app starts on (R27): {supported (Windows only), startedWith (the switch this start used, or \"default\"), failure (why the last start fell back to the default, or null), chips (the graphics chips Windows lists)}. The choice itself is the `graphics` field of app_settings (\"auto\", \"builtIn\", \"card\" or \"battery\"; PATCH /api/settings/app_settings) and takes effect on the next start"),
    r("POST", "/api/app/restart", "Restarts MultiZone (about half a second after the answer), as after a setting that takes effect on the next start. Unsaved drafts in the window are kept as they are for any quit"),
    r("POST", "/api/speed-report/:id", "A browser tab answers a speed report the backend asked it to add to (the `speed-report-request` event): {text}. Not for agents; they use GET /api/speed-report"),
    r("POST", "/api/boards/:id/desk", "Open the board on the study desk: {source} (a file's absolute path, e.g. a PDF in the project) opens as a tab, and the board in a pane beside it. Without source, the board opens beside what is in front. 400 when source is not an absolute path; 409 when no window is open to carry it out"),
    r("GET", "/api/reviews/:id", "One review, as listed by GET /api/chats/:id/reviews, with its findings and fixPrompt"),
    r("POST", "/api/reviews/:id/dismiss", "Dismiss a review: its card under the response is hidden everywhere; it stays listed with dismissed: true"),
    r("POST", "/api/quick/open-in-main", "Continue a quick chat in the main window ({chatId}): shows the main window on that chat and hides the quick one"),
    r("POST", "/api/layout/windows", "Open a new native window (desktop only) holding {tabs: [tab id, …]} in one pane; each tab leaves the window it was in. 201 {window: <label>}. A window is `main` or an extra window's label (`w-…`), as GET /api/layout lists them under `windows`; GET /api/layout?window=<label> reads one, and PUT /api/layout and POST /api/layout/show take {window} to act on one (default main). Extra windows and their bounds are kept across restarts"),
    r("POST", "/api/layout/move", "Move a tab to another window ({tab, window}): `main`, an extra window's label, or `new` for a window of its own. Answers {window}"),
    r("DELETE", "/api/layout/windows/:window", "Close an extra window; its tabs go back to the main window, as when the user closes it. 204"),
    r("POST", "/api/layout/show", "Open a tab, a pane beside, or a floating window, or close one ({tab, show: tab|beside|window|maximize|restore|close}); {show: \"reopen\"}, with no tab, brings back the tab closed last where it was, and again the one before it (Ctrl+Shift+T; nothing happens when none is left, and a chat deleted or locked since is passed over); `maximize` opens it with its pane or floating window filling the window, `restore` puts that back; `@settings` is Settings as a tab. A `@ws:` section or `@sidebar` that is folded (see GET `folded`) is unfolded: its drawer comes out, on that section. `@replay:<chat id>` (session replay), `@find:<chat id>[:<words>]` (find in a chat, on those words; close closes it), `@projects[:<project id>]` (the projects panel) and `@settings:<page>` (Settings on that page) open as the overlays they are. 409 when no window is open to carry it out (the app window hidden or closed and no browser tab or phone connected): the layout is the window's and is not kept for later"),
    r("GET", "/api/tool-usage", "Per-zone tool call counters (?zoneId= for one zone)"),
    r("DELETE", "/api/tool-usage", "Reset the counters (?zoneId= for one zone)"),
    r("GET", "/api/usage", "Lifetime token spend: {chats (every chat that ever sent a request), deletedChats (of those, since deleted: their spend stays in), spent: {requests, reportedRequests, inputTokens, cachedInputTokens, outputTokens, totalTokens}, cacheWriteTokens, cacheWrite1hTokens}. The cache writes count chats recorded since 0.23.2 (migration 082) only, and are null when none has any"),
    r("GET", "/api/usage/projects", "Tokens and cost by project: ?days=N for the last N days (1: today), left out for all time. {since (first day counted by project, or null), projects: [{projectId (null: chats in no project, deleted ones among them), name, tokens, cost (dollars, or null when nothing says what it cost), unpriced (some of it has no cost)}]}. A chat counts under the project it is in now. Of use from before it was kept by model (mostly before 0.23.13), all time has only the costs the provider reported"),
    r("GET", "/api/usage/history", "Usage history over the last ?days= (30): {today (this computer's date, YYYY-MM-DD), since (first day recorded), plans: {claude: {samples: [{window: five_hour|seven_day, utilization 0–1, resetsAt (s), status, seenAt (ms)}], windows: [{window, resetsAt, peak, hitLimit}]}}, daily: [{day, providerId, providerName, zoneId, zoneName, model, requests, inputTokens, cachedInputTokens (read from the cache), cacheWriteTokens (written to the cache, both lengths; part of inputTokens), cacheWrite1hTokens (of those, the ones kept an hour), outputTokens, cost ($) | null, costSource: reported|price|free|null}]}. cost is what the provider reported (OpenRouter's usage.cost), else the tokens priced by app_settings modelPrices {<model>: {input, cachedInput?, cacheWrite? (5-minute or unknown cache write, default 1.25× input), cacheWrite1h? (default 2× input), output}} in $ per million tokens, so changing a price re-prices history; without either, 0 (free) for a model on this computer or its network and null elsewhere. A plan sample is stored when a CLI's reported use changes; tokens are added per local day, provider, zone and model. app_settings usageHistory (true) turns recording on/off, usageRetentionDays (90) bounds what is kept (PATCH /api/settings/app_settings)"),
    r("GET", "/api/chats/:id/zone-snapshot", "The chat's snapshot of its zone (?zoneId= for another zone it ran on), or null: {zoneId, takenAt, stale, changed: [field], promptDiff (a FileDiff, when the prompt changed), snapshot, current}. A chat's first turn on a zone snapshots its role (systemPrompt, toolsEnabled, toolConfig, approvals, temperature, maxTokens, topP, thinking fields, isLeader, fallbackZoneId); with app_settings zoneSnapshots \"keep\" (default \"live\") later turns use the snapshot, so editing the zone leaves old chats as they were. Provider and model stay live. stale: the zone was edited since and a role field differs"),
    r("POST", "/api/chats/:id/zone-snapshot/refresh", "Re-take the chat's zone snapshot from the live zone ({zoneId?}); returns the new snapshot. Not through app_control where the zone's rules are looser now (it asks the user less, refuses less, isn't read-only, or may use more saved secrets or write longer answers)"),
    r("GET", "/api/usage/trends", "Plan trends per CLI from the usage history: {claude: {fiveHour: {opened, avgPeak, hitLimit} this week, weekly: {used, projected, unused, resetsAt, msLeft} | null (fractions; projected is this week's straight-line pace), dailyAvgPct: % of the weekly limit used a day, an average that adapts across days (recent days count most), projectedWeekPct: where the week ends if every day to the reset is average, headroomPct: the allowance left after that — the number to size background or scheduled work by, daily: [{day, pct, avgPct}] each day's rise and the average after it (last 28 days), byWeekday[7] (Mon first) and byHour[24]: rises in weekly use seen between turns under an hour apart, elsewhere: rises the app didn't see happen, sentences: [plain-English summary], nudge: {cli, unusedPct (the headroom), dailyAvgPct, projectedWeekPct, resetsAt, timeOfDay, sentence, templates: [{name, prompt}], suggestedRun} | null}}. The nudge appears when at least usageNudgeUnusedPct (30) of the weekly plan is projected unused with 12 h or more left, no enabled run on a zone of that CLI fires before the reset, and it was not dismissed this week; POST its suggestedRun (prompt swapped for a template if wanted) to /api/schedules to set it up. app_settings usageNudge (true) turns it off"),
    r("GET", "/api/usage/review", "The prompt a usage review starts with, as text: the trends and limits per CLI (weekly use, projection, unused, resets; 5-hour windows; use by weekday and hour), tokens by model over 30 days, and each project with its recent chats, then the ask for an optimised plan"),
    r("POST", "/api/usage/review", "Start a usage review: a new chat titled \"Usage review · <day month time>\" (in {zoneId} if given, else the Quick-chat zone) whose first message is GET /api/usage/review's prompt; the turn streams as usual → {chatId}. The Usage page's Review my usage button. The user's to do: not through app_control"),
    r("POST", "/api/usage/nudge/dismiss", "Hide a CLI's unused-plan nudge until its weekly reset: {cli} → {cli, snoozedUntil (s)}"),
    r("GET", "/api/stats", "Row counts: chats, messages, zones, projects, tags"),
    r("POST", "/api/data/vacuum", "Compact the database (VACUUM + PRAGMA optimize): { bytesBefore, bytesAfter }. Refused with 400 while any chat is running"),
    r("GET", "/api/old-results", "Long command results that versions before 0.23.14 left in the temporary folder: {files, bytes} that can be deleted, and how many are {kept} because a chat points to them, or a locked one may"),
    r("DELETE", "/api/old-results", "Delete them (?files=, the number you were told; another number now deletes nothing): {deleted}. The user's to ask for: not for agents"),
    r("GET", "/api/settings/export", "A settings export, the file Settings → Data → Settings backup & transfer writes: providers, zones (with their approval rules), skills, MCP servers, global memories, preferences (with the knowledge base's embedding provider and model, as `knowledge`) and theme (machine-local settings never). ?includeKeys=true puts provider API keys and MCP env/header values in (never for app_read); without it keys are left out, those values blanked, names kept, and a key inside a command or an address reads [removed]"),
    r("POST", "/api/settings/export", "The same with a selection: {selection: {preferences, theme, memories, includeSecrets, providerIds, zoneIds, skillIds, mcpServerIds}}; an id list of null takes all of that kind"),
    r("POST", "/api/settings/import/plan", "What importing an export would do, written nowhere: {bundle} (or the export itself) → a row per item with disposition create (new), update (same id here) or skip (same name here; the local one wins), the provider and zone id maps, and zones whose provider can't be found, the preferences it would write (appSettings) and the machine-local ones it keeps from here instead (keptLocal: the API settings, openIn, restoreWindow, local paths). A file from an older version than this build has its values equal to 0.23.1's defaults dropped, since those files wrote every setting"),
    r("POST", "/api/settings/import", "Import an export ({bundle}, or the export itself), following that plan: → counts per kind, skipped, failures and unresolved providers. A file without keys keeps the keys of providers and MCP servers it updates. A new MCP server with [removed] in its command or address comes in switched off, and failures says so. app_control may not change the approval rules (app_settings approvals, autoApproveLevel, protectGit, or a zone's approvals), the web-picture settings (webPictures: \"show\" default, \"ask\" or \"never\"; webPictureSites: hosts that always show) or lengthen the chat-lock time this way. A file never ticks a saved secret for a zone: the zone's own list stays. Nor may app_control raise or remove a token or spending limit with it (maxSessionTokens, shareGuestDailyCapUsd, planUsagePauseAt, a zone's maxTokens)"),
    r("GET", "/api/library/source", "The library source (docs/PACKS.md → Library): a GitHub repo URL holding index.json and packs → {url} (empty: only the built-in library shows). Change with PUT {url}; an address that isn't a GitHub repo or http(s) folder is refused with 400"),
    r("PUT", "/api/library/source", "Set the library source ({url}; empty clears it) → {url}"),
    r("GET", "/api/library/packs", "Browse the library source → {source, name, packs: [{id, name, description, version, installedVersion (null: not installed), updateAvailable}], error (why it couldn't be read)}"),
    r("POST", "/api/library/preview", "What installing a library pack would do, written nowhere: {packId} → the same preview as POST /api/packs/preview, plus `hash` to send with the install"),
    r("POST", "/api/library/install", "Install a library pack ({packId, hash?}: the preview's hash, and nothing is installed (409) if the library's pack changed since) as POST /api/packs/install does, and remember its source and version → {installed, renamed, failures}. app_control may not install a pack whose zones carry approval rules"),
    r("POST", "/api/library/update/preview", "What updating an installed library pack changes ({packId}) → {name, fromVersion, toVersion, upToDate, items: [{kind, packId, name, status: added|removed|changed, lines (plain sentences: prompt changed, tools added or removed, MCP command or variables; for a board or an automation, what would change against the one here now), texts (the new version's, as in POST /api/packs/preview), edited (you changed it here too: you choose), unsure (a board or automation installed before MultiZone kept track: it can't tell whether you changed it, so it counts as edited), canKeepBoth, beside (an automation set off in another way now: added beside yours), deletedHere}], runsCode, seen (hand it to the update)}"),
    r("POST", "/api/library/update", "Update an installed library pack ({packId, choices?: {\"kind:packId\": \"mine\"|\"theirs\"|\"both\"}, seen? (the preview's: 409 \"stale: …\" when the pack or what is here changed since)}): unedited items take the new version, new items install, an item you edited keeps your version unless choices says \"theirs\" (or \"both\", a board or automation: the new one is added beside yours, and later updates go to it), items the pack dropped stay → {version, updated, kept, added, removedFromPack, skipped, failures (still on offer: the pack keeps its old version until they go through)}. Your provider and model, the zone's approval rules and sandbox (the pack can only add stricter ones, and none where you set your own), MCP values you filled in, names and on/off are kept; an MCP server with another command waits for approval again, one with another address is switched off. Boards and automations are updated in place, same id: a board's version before is in GET /api/boards/:id/versions, and an automation keeps its switch, zones, project, folder, sign-ins, limits and history. A run that is going or waiting for an answer finishes on the steps it had. app_control may not update a pack that changes an automation that is on, or a zone it runs in"),
    r("POST", "/api/packs/export", "A pack (docs/PACKS.md): one JSON file of zones, skills, folder skills, MCP servers, saved runs, automations and boards to share. {selection: {name?, description?, zoneIds, skillIds, skillFolders (names), mcpServerIds, savedRunIds, triggerIds, boardIds}} (or the selection itself); a zone brings the MCP servers its tools use and a saved run its zone. A board goes as its drawing: its chat, goal, window, widget, automation and notebook cards stay here (boards[].leftOut says how many). Never carries keys, tokens, secrets or home-folder paths: MCP env/header values are blanked (names kept), a zone's provider and model are left out, and secret-looking strings are removed"),
    r("POST", "/api/packs/preview", "What installing a pack would do, written nowhere: {pack} (or the pack itself) → items [{kind, name, installAs, detail (a line on it), needs, scripts, texts: [{name, text}] (each whole: its instructions, prompts, files or command, a board's words by page, a zone's tools and tool settings, what sets an automation off, and under Other settings any other field, with \"(left out)\" where an install doesn't write it)}] where installAs is renamed \"Name (2)\" (a skill \"name-2\") when the name is taken here, runsCode (plain sentences on MCP servers that start a program, skill scripts, zones with tools that run commands or change files, and the approval rules and sandbox settings of its zones that are looser than the user's: an install leaves those out) and renamed (how many). 400 for a file that isn't a pack or is from a newer format"),
    r("POST", "/api/packs/link", "Open an install link as the OS does (docs/PACKS.md): {link: \"multizone://install?url=https://…/name.mzpack.json\"} fetches the pack (https only, 8 MB at most) and shows the usual install preview in the window; it installs nothing → {url, preview (as POST /api/packs/preview), pack}. 400 for a link that isn't an install link or an address that isn't https or a pack"),
    r("POST", "/api/packs/install", "Install a pack ({pack}, or the pack itself) as previewed: new ids every time (nothing here is overwritten), clashing names renamed, skills switched on, MCP servers on and connecting, automations paused, zones following the chat's model → {installed: [{kind, id, name}], renamed, failures}. Nothing blocks on a prompt; the preview is where it says what the pack brings. Its zones get no saved secrets: the user ticks them. MCP env and header values in it are left blank to fill in. app_control may not install a pack whose zones carry approval rules"),
    r("GET", "/api/settings/:key", "Read one settings row. app_settings comes without apiToken for a paired device or an agent"),
    r("PUT", "/api/settings/:key", "Write one settings row ({value}: the row's JSON as a string). On app_settings a field of the wrong kind or outside its choices is refused, as with PATCH, and a paired device or an agent never changes apiToken (the stored one is kept). On the phone app, phone_mode (\"standalone\" | \"computer\") is \"Connect to my computer\", adopted at the app's next start. app_control may not raise or remove a limit this way, also not by leaving it out"),
    r("DELETE", "/api/settings/:key", "Delete one settings row, so it reads as its defaults again; 404 if there was none. app_control may not delete app_settings"),
    r("PATCH", "/api/settings/:key", "Merge fields into a JSON settings row. On `app_settings` a field of the wrong kind for its default (fontSize: \"huge\"), or a value outside a field's fixed choices (sendKey is \"enter\" or \"ctrl_enter\"; the 400 names them), is refused with 400 and nothing is saved; null puts a field back to its default (e.g. {\"mode\":\"dark\"} on `theme`; on `app_settings`, {\"chatClickOpens\":\"tab\"|\"replace\"} sets whether clicking a chat opens a new tab, the default, or replaces the one on screen; {\"uiSizeAuto\":false} uses the sizes you set, uiFontSize (12 to 28 px; 16 is 100%) and fontSize for message text (10 to 32), in place of one that suits the screen each window is on (100% to 150%, the default); sending a size without uiSizeAuto sets it to false; {\"sideColumns\":\"share\"} makes the sidebar and the workspace grow and shrink with the window, where by default (\"steady\") they keep their width: `sides` in GET /api/layout; {\"protectGit\":false} lets file edits reach inside .git folders, which are refused by default; {\"rescueTextCalls\":true} runs a tool call the model wrote out as text, off by default because text it only quotes looks the same; {\"maxSessionTokens\":n} is the token limit a chat or project without its own gets (default 0: none); {\"unattendedSilenceMinutes\":0-240} is how long a model may send nothing before an automation, scheduled run or goal gives up on it (default 10; 0 never; it is then asked once more, and chats wait on); {\"sandboxReadAllow\":[\"~/.ssh/id_ed25519\"]} is the places with saved keys that sandboxed commands may read all the same (the whole list; each entry is one of the places they are kept out of, such as ~/.aws, or something in one, never wider; a sandboxed result that was refused names it as `sandbox_allow_place`), app_control may shorten it but not add to it, nor turn shellSandbox down, reviewQueue off, competeAutoPick on or planEntry looser, nor switch on apiEnabled, apiLan, apiServeUi or apiTailnetHttps or change apiBindAddress or apiPort; {\"restoreWindow\":false} opens the main window at its default size and place instead of where it was last (on by default; read at launch); {\"searchJumpOpens\":\"tab\"|\"click\"} sets whether jumping to a message search result always opens a new tab, the default, or does what clicking a chat does; {\"changedFilesShow\":\"dropdown\"|\"tool\"} sets whether a turn's changed files are one collapsed dropdown at the end of the turn, the default, or listed under the tool call that made each change; {\"quickAssistant\":true|false, \"quickShortcut\":\"CmdOrCtrl+Shift+Space\"} switches the quick assistant's system-wide shortcut on (the default) or off and sets it, applied at once (GET /api/quick says whether it registered); {\"settingsOpenIn\":\"dialog\"|\"tab\"} sets whether Settings opens as a dialog, the default, or as a tab in the main column (a phone always gets the dialog; POST /api/layout/show {\"tab\":\"@settings\"} opens the tab once); {\"openIn\":\"window\"|\"browser\"} sets whether MultiZone opens in its own window, the default, or starts hidden in the tray and opens a tab in the default browser — applies from the next launch; {\"apiServeUi\":true|false} also serves the app itself on the network address while remote access (apiLan) is on, so a browser on another machine can open http://<this machine's IP>:<apiPort> and pair like a phone (default false; applies at once); {\"apiTailnetHttps\":true|false} serves the app to your own devices on Tailscale at https://<this computer>.<tailnet>.ts.net (a secure address, so the microphone, copy buttons and install-as-an-app work), through `tailscale serve` on port 443: your tailnet only, never Funnel, and only when nothing else is served on 443. Default false; applied at once while the API server is listening (it points at the API's address and follows it); GET /api/remote gives the address (tailnetUrl) or why not (tailnetError). Each browser still pairs, and one unused for 30 days is signed out. Off, the API stopping, or quitting removes only the serve config the app added. app_control may switch it off but not on; {\"chatLockIdleMinutes\": 0-1440} is how many minutes without activity before unlocked chats lock again, everywhere they are open (default 15; 0 never, which also keeps them open when the window goes to the tray). app_control may only make it shorter or switch it on from 0 — lengthening it or setting 0 is refused, here and through PUT, because loosening a lock is the user's, in Settings → Data → Chat locks). {\"homeWork\":false} leaves only the box on the home screen (default true: what needs you and your latest work under it); {\"homeLastLines\":false} lists chats there by name only (default true: the opening line of each one's newest message; never for a locked chat); {\"homeRows\":n} is how many rows that list has (default 0: 3 to 8, to fit the pane). The API server's own fields (apiEnabled, apiPort, apiToken, apiLan, apiBindAddress, apiDiscovery) are stored but take effect on the next start, and apiToken is refused from a paired device or an agent; rebinding the running server is window-only; on `ui`, the window's view state, followed live — sidebarTab (recent|projects|boards: what the sidebar lists), openProjects and collapsedProjects (project ids unfolded and folded by hand in its Projects tab; with a project in neither, only the one in front is open), collapsedBranches (chat ids), sidebarTagFilter (tag ids: the sidebar lists only chats with any of them; [] or left out shows all), sidebarWidth and workspaceWidth (px), workspace.tab, terminalPanel.collapsed, planReviewList, forkScope, forkStandalone, study.quizMode (focus|list), study.deckMode (study|browse), study.padCols, study.sheetCols, study.sheetDensity (comfortable|compact), study.shown (the ids of study projects whose Study tab has been opened once), home.start (chat|side|research|goal|board|meeting: which start the home screen's box has picked; side is Side by side; it goes back to chat once one is made), home.models ([{\"providerId\":\"…\",\"model\":\"…\"}]: the models Side by side asks, in place of the two it would pick), putAwayNotes ([\"<chat id> <time>\"]: stop notices you dismissed); a key left out is at its default. app_control may lower maxSessionTokens (the token limit for every chat; 0 is none) and shareGuestDailyCapUsd, never raise or remove one, and switch zoneSnapshots only where no chat begun before a zone was edited would be under looser rules"),
    // Remote access (0.17.0)
    r("GET", "/api/remote", "Whether the app is reachable from the network, on which address, and whether it is being advertised; tailnetUrl is the web app's https://<name>.ts.net address while Tailscale serves it (app_settings apiTailnetHttps), tailnetError why not"),
    r("GET", "/api/network-interfaces", "The addresses this machine could bind"),
    r("GET", "/api/devices", "Every paired device, live and revoked. A browser (platform web) unused for 30 days is signed out (revoked); phones stay paired"),
    r("DELETE", "/api/devices/:id", "Revoke a device (?forget=true drops an already-revoked one from the list)"),
    r("POST", "/api/devices/:id", "Rename a device ({name})"),
    r("GET", "/api/pairing", "The pairing code on screen, its QR link, and recent attempts. For an agent the code and link are null here and in the other pairing routes: the user reads them off the screen"),
    r("POST", "/api/pairing", "Show a pairing code on the desktop immediately, without waiting to be asked; it shows on Settings > Phone & remote (POST /api/layout/show {\"tab\":\"@settings:remote\"}). An agent may show it but is not told the code or link"),
    r("POST", "/api/pairing/arm", "Wait for a device to ask for a code"),
    r("DELETE", "/api/pairing", "Take the pairing code off screen"),
    r("GET", "/api/approvals", "Every tool call waiting on a human, with what it would do and how long is left. A change to the app (app_control) has it in words too, under \"in plain words\" in its arguments: {title, line, left (fields the words don't say), whole (true: there are no words for it)}"),
    r("POST", "/api/approvals/words", "The plain words for an app_control call: {arguments (the call's own JSON text), chatId} → {title, line, left, whole}, as on its approval card"),
    r("GET", "/api/questions", "Questions a running turn is waiting on (ask_user), all chats or one with ?chatId="),
    r("GET", "/api/chats/:id/questions", "The questions this chat's turn is waiting on"),
    r("POST", "/api/questions/:id/answer", "Answer a waiting question: {answers: [string | string[]]} one per question, or {skip: true} for decide-yourself"),
    r("GET", "/api/events", "SSE: every app event a window would receive — the turn, the sidebar, settings, devices"),

    r("GET", "/api/theme", "The appearance settings in force, with every field's type, range, default and meaning — and the CSS variables custom CSS should target"),
    r("PATCH", "/api/theme", "Change appearance: mode, accent, the palette colours (background · panels · hover · borders · text · muted text), background effect, glass, the gap between panes and their corner radius (paneGap 0–24, paneRadius 0–20, px), the start-up animation (startupAnimation), and custom CSS (app_control saves a sheet switched off; the user switches it on, in Settings → Appearance, under Advanced). Validated, and says what is wrong with a patch it rejects. On macOS with windowBlur none, windowOpacity is raised to at least 0.72 (here and in the slider), so muted text stays at 4.5:1 over any desktop"),
    r("POST", "/api/mirror", "Re-write every chat to the markdown mirror folder. Switching the mirror on (markdownMirrorEnabled) and choosing its folder (markdownMirrorDir) are the user's, in Settings → Data; app_control may switch it off"),
    r("POST", "/api/import/chats", "Import conversations from another app as chats: {path (a ChatGPT or Claude.ai export .zip or its conversations.json, or a Claude Code / Codex session .jsonl on this machine), zoneId?, projectId?, dryRun?}. What the model thought comes along where the export has it, and so do pictures, with ChatGPT's own and what its code printed; a conversation already imported gets only its new messages, after what is in the chat (an agent adds none), so the same file twice adds nothing. → {found, imported, updated (chats that got new messages), added (how many), skipped, locked (of the skipped: chats that are locked, so nothing was added), source, chatIds}. Not through app_control into a project (or outside one) where the rules are looser, or the token limit higher, than in the chat the agent is in"),
    r("POST", "/api/import/chats/upload", "The same, for a file you hold rather than one on this machine: {name (the file name, so .zip/.json/.jsonl is known), data (its bytes, base64), zoneId?, projectId?, dryRun?}. Up to 256 MB. Not through app_control where POST /api/import/chats is not"),
    r("POST", "/api/mirror/import", "Import a markdown chat file on this machine as a new chat ({path}), in the project the file names, each message at the date its header gives. Not through app_control where POST /api/import/chats is not"),
    r("GET", "/api/chats/:id/kept-edits", "Count your own versions of the chat's file kept in the mirror folder ({count}): locking or deleting the chat removes them (?branches=true counts its branches' too, as a lock does)"),
    r("GET", "/api/mirror/old", "Count the app's copies left in a folder the mirror used to write to (?dir=)"),
    r("DELETE", "/api/mirror/old", "Delete the app's copies from a folder the mirror used to write to (?dir=)"),
];

/// How the API covers one Tauri command.
#[derive(Debug, Clone, PartialEq)]
#[allow(dead_code)] // Read by the drift test, and by anyone deciding where a new command belongs.
pub enum Coverage {
    /// Reachable at this `METHOD /path`, which must appear in [`ROUTES`].
    ///
    /// A trailing `-> field` says the route answers with the command's value
    /// **wrapped in a one-key object** — `GET /api/settings/:key` returns
    /// `{"key":…,"value":…}` where the command returns the string itself.
    ///
    /// That difference is not cosmetic and it is not theoretical. Until 0.17.5
    /// nothing wrote it down, so the remote transport handed the envelope
    /// straight to `JSON.parse`, every settings read on a phone threw, and the
    /// store fell back to its defaults — then wrote those defaults back over the
    /// desktop's saved settings on the next change. The envelope is worth
    /// keeping for anyone reading the API by hand; what was missing was saying
    /// so somewhere both halves can read.
    Route(&'static str),
    /// Deliberately not exposed, and why. A reason rather than a flag, because
    /// "we didn't get to it" and "this cannot mean anything remotely" are
    /// different answers and only one of them is finished.
    GuiOnly(&'static str),
}

use Coverage::{GuiOnly, Route};

/// Split a `Route` spec into the route itself and the field the response wraps
/// the value in, if any.
///
/// `"GET /api/settings/:key -> value"` is `("GET /api/settings/:key",
/// Some("value"))`. Both the `every_claimed_route_exists` test and
/// `scripts/gen-route-map.mjs` read specs through the same split, so the
/// annotation cannot drift from the route it annotates.
#[allow(dead_code)]
pub fn route_spec(spec: &str) -> (&str, Option<&str>) {
    match spec.split_once(" -> ") {
        Some((route, field)) => (route.trim(), Some(field.trim())),
        None => (spec.trim(), None),
    }
}

/// Every Tauri command, paired with its route or its exemption.
///
/// The test below checks this against the `generate_handler!` list in `lib.rs`,
/// so a new command fails the build until somebody decides which it is. That is
/// the whole mechanism keeping this release from rotting the way the last one
/// did.
#[allow(dead_code)]
pub const COVERAGE: &[(&str, Coverage)] = &[
    ("providers::list_providers", Route("GET /api/providers")),
    ("providers::upsert_provider", Route("POST /api/providers")),
    ("providers::delete_provider", Route("DELETE /api/providers/:id")),
    ("providers::fetch_models", Route("GET /api/providers/:id/models")),
    ("zones::list_zones", Route("GET /api/zones")),
    ("zones::upsert_zone", Route("POST /api/zones")),
    ("zones::keep_zone", Route("POST /api/zones/:id/keep")),
    ("zones::delete_zone", Route("DELETE /api/zones/:id")),
    ("zones::list_zone_fallbacks", Route("GET /api/zone-fallbacks")),
    ("zones::probe_zone", Route("POST /api/zones/:id/probe -> back")),
    ("zones::return_zone", Route("POST /api/zones/:id/return -> wasDown")),
    ("zones::thinking_profile", Route("GET /api/thinking-profile")),
    ("library::list_library_entries", Route("GET /api/zone-library")),
    ("library::upsert_library_entry", Route("POST /api/zone-library")),
    ("library::fetch_zone_link", Route("POST /api/zone-library/link -> text")),
    ("library::delete_library_entry", Route("DELETE /api/zone-library/:id")),

    ("projects::list_projects", Route("GET /api/projects")),
    ("projects::upsert_project", Route("POST /api/projects")),
    ("projects::delete_project", Route("DELETE /api/projects/:id")),
    ("projects::list_tags", Route("GET /api/tags")),
    ("projects::upsert_tag", Route("POST /api/tags")),
    ("projects::delete_tag", Route("DELETE /api/tags/:id")),

    ("chats::list_chats", Route("GET /api/chats")),
    ("chats::home_chats", Route("GET /api/home/chats")),
    ("search::search_messages", Route("GET /api/search")),
    ("brain::brain_status", Route("GET /api/brain")),
    ("brain::brain_search", Route("GET /api/brain/search")),
    ("brain::brain_ask", Route("POST /api/brain/ask")),
    ("brain::brain_refresh", Route("POST /api/brain/refresh")),
    ("brain::brain_facts", Route("GET /api/brain/facts")),
    ("brain::brain_delete_fact", Route("DELETE /api/brain/facts/:id")),
    ("brain::brain_set_optout", Route("POST /api/brain/optout")),
    ("brain::brain_mail_sources", Route("GET /api/brain/mail")),
    ("brain::brain_mail_set_source", Route("POST /api/brain/mail/sources")),
    ("brain::brain_mail_get", Route("GET /api/brain/mail/:id")),
    ("brain::brain_entities", Route("GET /api/brain/entities")),
    ("brain::brain_entity", Route("GET /api/brain/entities/:id")),
    ("brain::brain_entity_update", Route("PATCH /api/brain/entities/:id")),
    ("brain::brain_entity_merge", Route("POST /api/brain/entities/:id/merge")),
    ("runs::list_saved_runs", Route("GET /api/runs")),
    ("runs::upsert_saved_run", Route("POST /api/runs")),
    ("runs::delete_saved_run", Route("DELETE /api/runs/:id")),
    ("runs::render_saved_run", Route("POST /api/runs/:id/render")),
    ("schedules::list_scheduled_runs", Route("GET /api/schedules")),
    ("schedules::upsert_scheduled_run", Route("POST /api/schedules")),
    ("schedules::delete_scheduled_run", Route("DELETE /api/schedules/:id")),
    ("schedules::run_scheduled_now", Route("POST /api/schedules/:id/run")),
    ("triggers::list_triggers", Route("GET /api/triggers")),
    ("triggers::upsert_trigger", Route("POST /api/triggers")),
    ("triggers::delete_trigger", Route("DELETE /api/triggers/:id")),
    ("triggers::set_trigger_enabled", Route("POST /api/triggers/:id/enabled")),
    ("triggers::fire_trigger", Route("POST /api/triggers/:id/fire")),
    ("triggers::list_trigger_runs", Route("GET /api/trigger-runs")),
    ("triggers::answer_trigger_approval", Route("POST /api/trigger-runs/:id/answer")),
    ("triggers::retry_trigger_run", Route("POST /api/trigger-runs/:id/retry")),
    ("triggers::stop_trigger_run", Route("POST /api/trigger-runs/:id/stop")),
    ("triggers::google_status", Route("GET /api/google")),
    ("triggers::google_connect", Route("POST /api/google/connect")),
    ("triggers::google_disconnect", Route("POST /api/google/disconnect")),
    ("connections::find_local_services", Route("POST /api/connections/find")),
    ("connections::check_connection", Route("POST /api/connections/check")),
    ("secrets::list_secrets", Route("GET /api/secrets")),
    ("secrets::add_secret", Route("POST /api/secrets")),
    ("secrets::update_secret", Route("PATCH /api/secrets/:name")),
    ("secrets::delete_secret", Route("DELETE /api/secrets/:name")),
    ("secrets::keychain_status", Route("GET /api/keychain")),
    ("secrets::ask_keychain", Route("POST /api/keychain")),
    ("share::get_chat_share", Route("GET /api/chats/:id/share")),
    ("share::start_chat_share", Route("POST /api/chats/:id/share")),
    ("share::update_chat_share", Route("PATCH /api/chats/:id/share")),
    ("share::end_chat_share", Route("DELETE /api/chats/:id/share")),
    ("share::remove_chat_guest", Route("DELETE /api/chats/:id/share/guests/:guestId")),
    ("share::chat_share_presence", Route("POST /api/chats/:id/share/presence")),
    ("share::get_board_share", Route("GET /api/boards/:id/share")),
    ("share::start_board_share", Route("POST /api/boards/:id/share")),
    ("share::end_board_share", Route("DELETE /api/boards/:id/share")),
    ("share::set_chat_guest_access", Route("PATCH /api/chats/:id/share/guests/:guestId")),
    ("share::board_share_cursor", Route("POST /api/boards/:id/share/cursor")),
    ("share::join_board", Route("POST /api/boards/join")),
    ("share::ask_host_agent", Route("POST /api/boards/:id/host-ask")),
    ("share::get_host_agent", Route("GET /api/boards/:id/host-ask")),
    ("goals::list_goals", Route("GET /api/goals")),
    ("goals::create_goal", Route("POST /api/goals")),
    ("goals::estimate_goal", Route("POST /api/goals/estimate")),
    ("goals::list_goal_templates", Route("GET /api/goal-templates")),
    ("goals::create_goal_template", Route("POST /api/goal-templates")),
    ("goals::update_goal_template", Route("PATCH /api/goal-templates/:id")),
    ("goals::delete_goal_template", Route("DELETE /api/goal-templates/:id")),
    ("goals::save_goal_template", Route("POST /api/goals/:id/template")),
    ("goals::goals_summary", Route("GET /api/goals/summary")),
    ("goals::goal_summary", Route("GET /api/goals/:id/summary")),
    ("goals::get_goal", Route("GET /api/goals/:id")),
    ("goals::delete_goal", Route("DELETE /api/goals/:id")),
    ("goals::pause_goal", Route("POST /api/goals/:id/pause")),
    ("goals::goal_changes", Route("GET /api/goals/:id/changes")),
    ("goals::apply_goal_changes", Route("POST /api/goals/:id/apply")),
    ("goals::resume_goal", Route("POST /api/goals/:id/resume")),
    ("goals::goal_merge_preview", Route("GET /api/goals/:id/merge")),
    ("goals::merge_goal", Route("POST /api/goals/:id/merge")),
    ("goals::cancel_goal", Route("POST /api/goals/:id/cancel")),
    ("goals::check_in_goal", Route("POST /api/goals/:id/checkin")),
    ("goals::set_goal_items", Route("POST /api/goals/:id/items")),
    ("goals::answer_goal_card", Route("POST /api/goal-cards/:id")),
    ("goals::retry_goal_item", Route("POST /api/goals/:id/items/:itemId/retry")),
    ("projects::setup_new_project", Route("POST /api/projects/:id/setup")),
    ("projects::draw_project_icon", Route("POST /api/projects/:id/draw-icon")),
    ("projects::list_generated_icons", Route("GET /api/icons")),
    ("projects::delete_generated_icon", Route("DELETE /api/icons/:id")),
    ("projects::add_project_url", Route("POST /api/projects/:id/sources/url -> name")),
    ("projects::add_project_sources", GuiOnly(
        "Takes paths on the desktop, chosen in its file dialog; a remote has no way to name one",
    )),
    ("study::study_overview", Route("GET /api/projects/:id/study")),
    ("study::due_study_cards", Route("GET /api/projects/:id/study/due")),
    ("study::get_study_set", Route("GET /api/study/sets/:id")),
    ("study::list_study_tools", Route("GET /api/study/tools")),
    ("study::study_probe", Route("GET /api/study/sets/:id/probe")),
    ("study::delete_study_set", Route("DELETE /api/study/sets/:id")),
    ("study::update_study_cheatsheet", Route("PUT /api/study/sets/:id/sheet")),
    ("study::get_study_scratchpad", Route("GET /api/projects/:id/scratchpad")),
    ("study::write_study_scratchpad", Route("PUT /api/projects/:id/scratchpad")),
    ("study::review_study_card", Route("POST /api/study/cards/:id/review")),
    ("study::answer_study_question", Route("POST /api/study/questions/:id/answer")),
    ("chats::create_chat", Route("POST /api/chats")),
    ("chats::delete_chat", Route("DELETE /api/chats/:id")),
    ("undelete::restore_chat", Route("POST /api/chats/:id/restore")),
    ("undelete::restore_project", Route("POST /api/projects/:id/restore")),
    // Chat locks (0.20): an agent may lock, never open. See `chat_lock`.
    ("chat_lock::lock_chat", Route("POST /api/chats/:id/lock")),
    ("chat_lock::relock_chat", Route("POST /api/chats/:id/lock")),
    ("chat_lock::chat_lock_status", Route("GET /api/chat-locks")),
    // Per caller (0.21): a device's unlock is its own. See `chat_lock::Holder`.
    ("chat_lock::unlock_chat", Route("POST /api/chats/:id/unlock")),
    ("chat_lock::chat_lock_activity", Route("POST /api/chat-locks/activity")),
    ("chat_lock::remove_chat_lock", GuiOnly("removing a lock is the user's decision, with the password, in the window — never an agent's")),
    ("chat_lock::set_app_lock_password", GuiOnly("setting or changing a password is the user's; an agent that could set one could open every chat it covers")),
    ("chats::get_messages", Route("GET /api/chats/:id/messages")),
    ("pins::set_chat_pinned", Route("POST /api/chats/:id/pin")),
    ("pins::set_board_pinned", Route("POST /api/boards/:id/pin")),
    ("chats::rename_chat", Route("POST /api/chats/:id/title")),
    ("archive::set_chat_archived", Route("POST /api/chats/:id/archive")),
    ("chats::generate_title", Route("POST /api/chats/:id/generate-title -> title")),
    ("chats::compact_chat", Route("POST /api/chats/:id/compact")),
    ("chats::set_chat_rolling_context", Route("POST /api/chats/:id/rolling-context")),
    ("chats::list_context_pins", Route("GET /api/chats/:id/pins")),
    ("chats::delete_context_pin", Route("DELETE /api/chats/:id/pins/:pinId")),
    ("chats::set_chat_zone", Route("POST /api/chats/:id/zone")),
    ("chats::set_chat_smart", Route("POST /api/chats/:id/smart")),
    ("messages::set_chat_spend_limit", Route("POST /api/chats/:id/spend-limit")),
    ("chats::set_chat_project", Route("POST /api/chats/:id/project")),
    // Plan mode and plans (0.12.0). The reads are ordinary reads; approving a
    // plan is the user's decision, so it is a control route like the rest.
    ("plans::set_chat_plan_mode", Route("POST /api/chats/:id/plan-mode")),
    ("plans::set_chat_plan_entry", Route("POST /api/chats/:id/plan-entry")),
    ("plans::list_plans", Route("GET /api/chats/:id/plans")),
    ("plans::pending_plan", Route("GET /api/chats/:id/plans/pending")),
    ("plans::get_plan", Route("GET /api/plans/:id")),
    ("plans::approve_plan", Route("POST /api/plans/:id/approve")),
    ("plans::reject_plan", Route("POST /api/plans/:id/reject")),
    ("plans::discard_plan", Route("POST /api/plans/:id/discard")),
    ("plans::continue_plan", Route("POST /api/plans/:id/continue")),
    ("plans::update_plan_steps", Route("POST /api/plans/:id/steps")),
    ("plans::skip_plan_step", Route("POST /api/plans/:id/steps/:stepId/skip")),
    ("plans::request_plan_stop", Route("POST /api/plans/:id/stop")),
    ("plans::plan_tree", Route("GET /api/chats/:id/plan-tree")),
    ("plans::list_session_events", Route("GET /api/chats/:id/events")),
    ("chats::set_chat_project_context", Route("POST /api/chats/:id/project-context")),
    ("chats::get_chat_tags", Route("GET /api/chats/:id/tags")),
    ("chats::get_all_chat_tags", Route("GET /api/chat-tags")),
    ("chats::add_chat_tag", Route("POST /api/chats/:id/tags")),
    ("chats::remove_chat_tag", Route("DELETE /api/chats/:id/tags/:tagId")),
    ("chats::set_chat_tag_context", Route("POST /api/chats/:id/tags/:tagId/context")),
    ("chats::get_chat_zones", Route("GET /api/chats/:id/perspectives")),
    ("chats::add_perspective_zone", Route("POST /api/chats/:id/perspectives")),
    ("chats::remove_perspective_zone", Route("DELETE /api/chats/:id/perspectives")),
    ("chats::set_chat_models", Route("POST /api/chats/:id/models")),
    ("chats::set_chat_perspective_mode", Route("POST /api/chats/:id/perspective-mode")),
    ("chats::get_chat_subagents", Route("GET /api/chats/:id/subagents")),
    ("chats::set_chat_subagents", Route("POST /api/chats/:id/subagents")),
    ("chats::get_subchat_tree", Route("GET /api/chats/:id/subchats")),
    ("chats::branch_chat", Route("POST /api/chats/:id/branch")),
    ("chats::delete_messages_from", Route("DELETE /api/chats/:id/messages/from")),
    ("chats::delete_participant_messages", Route("DELETE /api/chats/:id/participant-messages")),

    ("messages::send_message", Route("POST /api/chats/:id/messages")),
    ("messages::regenerate_response", Route("POST /api/chats/:id/regenerate")),
    ("messages::regenerate_participant", Route("POST /api/chats/:id/regenerate-participant")),
    ("messages::chat_turn_state", Route("GET /api/chats/:id/turn-state")),
    ("messages::list_interrupted_runs", Route("GET /api/interrupted")),
    ("messages::resume_run", Route("POST /api/chats/:id/resume")),
    ("limit_resume::get_limit_resume", Route("GET /api/chats/:id/resume")),
    ("limit_resume::cancel_limit_resume", Route("DELETE /api/chats/:id/resume")),
    ("limit_resume::run_limit_resume_now", Route("POST /api/chats/:id/resume/now")),
    ("limit_resume::list_limit_resumes", Route("GET /api/limit-resumes")),
    ("limit_resume::plan_usage", Route("GET /api/plan-usage")),
    ("help::help_topics", Route("GET /api/help")),
    ("messages::cancel_stream", Route("POST /api/chats/:id/cancel")),
    ("messages::respond_tool_approval", Route("POST /api/chats/:id/approval")),
    ("messages::update_message", Route("PATCH /api/chats/:id/messages/:messageId")),
    ("messages::list_tool_functions", Route("GET /api/tools")),
    ("messages::list_tool_presets", Route("GET /api/tools/presets")),
    ("messages::first_request", Route("POST /api/first-request")),
    ("layout::get_layout", Route("GET /api/layout")),
    ("layout::set_layout", Route("PUT /api/layout")),
    ("layout::show_tab", Route("POST /api/layout/show")),
    ("sync::sync_now", Route("POST /api/sync/now")),
    ("wake::wake_computer", Route("POST /api/wake -> sent")),
    ("sync::sync_give_back", Route("POST /api/sync/give-back")),
    ("sync::sync_status", Route("GET /api/sync/status")),
    ("layout::open_window", Route("POST /api/layout/windows -> window")),
    ("layout::move_tab", Route("POST /api/layout/move -> window")),
    ("layout::close_window", Route("DELETE /api/layout/windows/:window")),
    ("quick::quick_status", Route("GET /api/quick")),
    ("quick::quick_window", Route("POST /api/quick/window")),
    ("quick::quick_chat", Route("POST /api/quick/chat")),
    ("quick::quick_open_in_main", Route("POST /api/quick/open-in-main")),
    ("research::start_research", Route("POST /api/chats/:id/research")),
    ("research::list_research", Route("GET /api/chats/:id/research")),
    ("research::stop_research", Route("POST /api/research/:id/stop")),
    ("compete::start_compete", Route("POST /api/chats/:id/compete")),
    ("compete::list_compete", Route("GET /api/chats/:id/compete")),
    ("compete::get_compete", Route("GET /api/compete/:id")),
    ("compete::compete_diff", Route("GET /api/compete/:id/candidates/:k/diff")),
    ("compete::stop_compete", Route("POST /api/compete/:id/stop")),
    ("compete::pick_compete", Route("POST /api/compete/:id/pick")),
    ("reviews::list_reviews", Route("GET /api/chats/:id/reviews")),
    ("reviews::get_review", Route("GET /api/reviews/:id")),
    ("notebook::list_notebooks", Route("GET /api/notebooks")),
    ("notebook::create_notebook", Route("POST /api/notebooks")),
    ("notebook::get_notebook", Route("GET /api/notebooks/:id")),
    ("notebook::update_notebook", Route("PATCH /api/notebooks/:id")),
    ("notebook::delete_notebook", Route("DELETE /api/notebooks/:id")),
    ("notebook::place_notebook_card", Route("POST /api/notebooks/:id/card")),
    ("notebook::lay_out_notebook", Route("POST /api/notebooks/:id/pages")),
    ("notebook::set_notebook_audio", Route("PUT /api/notebooks/:id/audio")),
    ("notebook::get_notebook_audio", Route("GET /api/notebooks/:id/audio")),
    ("notebook::delete_notebook_audio", Route("DELETE /api/notebooks/:id/audio")),
    ("notebook::process_notebook", Route("POST /api/notebooks/:id/process")),
    ("notebook::start_notebook_recording", Route("POST /api/notebooks/:id/record")),
    ("notebook::stop_notebook_recording", Route("POST /api/notebooks/:id/record/stop")),
    ("notebook::notebook_recording_level", Route("GET /api/notebooks/:id/record/level")),
    ("notebook::add_notebook_entry", Route("POST /api/notebooks/:id/entries")),
    ("notebook::update_notebook_entry", Route("PATCH /api/notebooks/:id/entries/:entryId")),
    ("notebook::delete_notebook_entry", Route("DELETE /api/notebooks/:id/entries/:entryId")),
    ("notebook::get_notebook_photo", Route("GET /api/notebooks/:id/entries/:entryId/photo")),
    ("notebook::list_reminders", Route("GET /api/reminders")),
    ("notebook::create_reminder", Route("POST /api/reminders")),
    ("notebook::update_reminder", Route("PATCH /api/reminders/:id")),
    ("notebook::schedule_reminder", Route("POST /api/reminders/:id/schedule")),
    ("notebook::run_reminder_automation", Route("POST /api/reminders/:id/automation")),
    ("notebook::delete_reminder", Route("DELETE /api/reminders/:id")),
    ("boards::list_boards", Route("GET /api/boards")),
    ("boards::create_board", Route("POST /api/boards")),
    ("boards::get_board", Route("GET /api/boards/:id")),
    ("boards::update_board", Route("PATCH /api/boards/:id")),
    ("boards::update_board_json", Route("PATCH /api/boards/:id")),
    ("boards::add_board_card", Route("POST /api/boards/:id/cards")),
    ("boards::add_board_goal", Route("POST /api/goals/:id/board")),
    ("boards::add_board_auto", Route("POST /api/triggers/:id/board")),
    ("boards::fill_board_frame", Route("POST /api/boards/:id/grid")),
    ("boards::make_the_grid", Route("POST /api/boards/grid")),
    ("boards::get_chat_tail", Route("GET /api/chats/:id/tail")),
    ("boards::get_chat_handover", Route("GET /api/chats/:id/handover")),
    ("boards::mark_chat_handover_sent", Route("POST /api/chats/:id/handover/sent")),
    ("boards::take_off_chat_handover", Route("DELETE /api/chats/:id/handover/:key")),
    ("boards::connect_board_arrow", Route("POST /api/boards/:id/arrows/:item/connect")),
    ("boards::delete_board", Route("DELETE /api/boards/:id")),
    ("boards::import_dpo_board", Route("POST /api/boards/import-dpo")),
    ("boards::add_flowchart", Route("POST /api/boards/:id/flowchart")),
    ("boards::calc_text", Route("POST /api/calc")),
    ("boards::layout_board_tree", Route("POST /api/boards/:id/tree")),
    ("boards::add_pdf_pages", Route("POST /api/boards/:id/pdf")),
    ("boards::list_board_versions", Route("GET /api/boards/:id/versions")),
    ("boards::save_board_version", Route("POST /api/boards/:id/versions")),
    ("boards::restore_board_version", Route("POST /api/boards/:id/versions/:versionId/restore")),
    ("boards::copy_board_version", Route("POST /api/boards/:id/versions/:versionId/copy")),
    ("boards::copy_joined_board", Route("POST /api/boards/:id/copy")),
    ("boards::get_board_audio", Route("GET /api/boards/:id/audio")),
    ("boards::get_board_picture", Route("GET /api/boards/pictures/:hash")),
    ("boards::put_board_picture", Route("POST /api/boards/:id/pictures")),
    ("boards::set_board_audio", Route("PUT /api/boards/:id/audio")),
    ("boards::delete_board_audio", Route("DELETE /api/boards/:id/audio")),
    ("reviews::dismiss_review", Route("POST /api/reviews/:id/dismiss")),
    ("window::get_window", Route("GET /api/window")),
    ("window::set_window", Route("PATCH /api/window")),
    ("mobile::discover_desktops", GuiOnly("the phone asking its own network which computers run MultiZone, before it has one to call")),
    ("layout::report_layout", GuiOnly("the window reporting its own layout; read it with GET /api/layout")),
    ("pending::queue_chat_message", Route("POST /api/chats/:id/queue")),
    ("pending::list_pending_messages", Route("GET /api/chats/:id/pending")),
    ("pending::send_pending_message", Route("POST /api/chats/:id/pending/:pid/send")),
    ("pending::discard_pending_message", Route("DELETE /api/chats/:id/pending/:pid -> removed")),
    ("terminals::list_terminals", Route("GET /api/chats/:id/terminals")),
    ("terminals::start_terminal", Route("POST /api/chats/:id/terminals")),
    ("terminals::read_terminal", Route("GET /api/chats/:id/terminals/:terminalId")),
    ("terminals::write_terminal", Route("POST /api/chats/:id/terminals/:terminalId/input")),
    ("terminals::stop_terminal", Route("DELETE /api/chats/:id/terminals/:terminalId")),
    ("browser::browser_view", Route("GET /api/chats/:id/browser")),
    ("browser::browser_steps", Route("GET /api/chats/:id/browser/steps")),
    ("browser::browser_shot", Route("GET /api/browser/shots/:id -> image")),
    ("browser::browser_take_over", Route("POST /api/chats/:id/browser/take-over")),
    ("browser::browser_window", Route("POST /api/chats/:id/browser/window")),
    ("browser::browser_input", Route("POST /api/chats/:id/browser/input")),
    ("browser::browser_close", Route("DELETE /api/chats/:id/browser")),
    ("browser::browser_profiles", Route("GET /api/browser/profiles")),
    ("browser::browser_wipe_profile", Route("DELETE /api/browser/profiles/:zoneId")),
    ("workspace::chat_working_dir", Route("GET /api/chats/:id/working-dir -> directory")),
    ("workspace::list_chat_paths", Route("GET /api/chats/:id/paths")),
    ("workspace::grant_chat_path", Route("POST /api/chats/:id/paths")),
    ("workspace::revoke_chat_path", Route("DELETE /api/chats/:id/paths -> removed")),
    ("workspace::stat_path", Route("GET /api/fs/stat")),
    ("workspace::path_context", Route("GET /api/fs/context")),
    ("workspace::list_dir", Route("GET /api/fs/list")),
    ("workspace::recent_folders", Route("GET /api/fs/recent-folders")),
    ("workspace::watch_dir", Route("POST /api/fs/watch")),
    ("workspace::read_workspace_file", Route("GET /api/fs/file")),
    ("workspace::write_workspace_file", Route("PUT /api/fs/file")),
    ("workspace::create_workspace_file", Route("POST /api/fs/file")),
    ("diagram::fix_diagram", Route("POST /api/chats/:id/fix-diagram")),

    ("checkpoints::list_checkpoints", Route("GET /api/chats/:id/checkpoints")),
    ("checkpoints::list_turn_changes", Route("GET /api/chats/:id/turn-changes")),
    ("checkpoints::turn_change_diff", Route("GET /api/chats/:id/turn-changes/diff")),
    ("checkpoints::checkpoints_since_message", Route("GET /api/chats/:id/checkpoints/since/:messageId")),
    ("checkpoints::restore_to_message", Route("POST /api/chats/:id/restore-to/:messageId")),
    ("checkpoints::rewind_to_message", Route("POST /api/chats/:id/rewind-to/:messageId")),
    ("checkpoints::rewind_forward", Route("POST /api/chats/:id/rewind-forward")),
    ("checkpoints::rewind_status", Route("GET /api/chats/:id/rewind-status")),
    ("checkpoints::restore_checkpoint", Route("POST /api/checkpoints/:id/restore")),
    ("checkpoints::checkpoint_usage", Route("GET /api/checkpoints/usage")),
    ("checkpoints::prune_checkpoints", Route("POST /api/checkpoints/prune")),
    ("review::list_staged_edits", Route("GET /api/chats/:id/staged-edits")),
    ("review::chats_with_staged_edits", Route("GET /api/staged-edits")),
    ("review::apply_all_staged_edits", Route("POST /api/chats/:id/staged-edits/apply")),
    ("review::discard_all_staged_edits", Route("DELETE /api/chats/:id/staged-edits")),
    ("review::apply_staged_edit", Route("POST /api/staged-edits/:id/apply")),
    ("review::discard_staged_edit", Route("DELETE /api/staged-edits/:id")),

    ("skills::list_skills", Route("GET /api/skills")),
    ("skills::upsert_skill", Route("POST /api/skills")),
    ("skills::delete_skill", Route("DELETE /api/skills/:id")),
    ("skills::set_skill_enabled", Route("POST /api/skills/:id/enabled")),
    ("skills::list_skill_packs", Route("GET /api/skill-packs")),
    ("skills::list_skill_commands", Route("GET /api/skills/commands")),
    ("skills::invoke_skill", Route("POST /api/skills/invoke")),
    ("skills::skill_packs_root", Route("GET /api/skill-packs/root -> root")),
    ("memory::list_memories", Route("GET /api/memories")),
    ("memory::count_memories", Route("GET /api/memories/count")),
    ("memory::upsert_memory", Route("POST /api/memories")),
    ("memory::delete_memory", Route("DELETE /api/memories/:id")),
    ("memory::pin_memory", Route("POST /api/memories/:id/pin")),
    ("memory::move_memory", Route("POST /api/memories/:id/move")),
    ("memory::recall_memories", Route("GET /api/chats/:id/memories/recall")),
    ("mcp::list_mcp_servers", Route("GET /api/mcp/servers")),
    ("mcp::upsert_mcp_server", Route("POST /api/mcp/servers")),
    ("mcp::delete_mcp_server", Route("DELETE /api/mcp/servers/:id")),
    ("mcp::connect_mcp_server", Route("POST /api/mcp/servers/:id/connect")),
    ("mcp::list_mcp_resources", Route("GET /api/mcp/servers/:id/resources")),
    ("mcp::read_mcp_resource", Route("POST /api/mcp/servers/:id/resources/read -> text")),
    ("mcp::list_mcp_prompts", Route("GET /api/mcp/servers/:id/prompts")),
    ("mcp::get_mcp_prompt", Route("POST /api/mcp/servers/:id/prompts/get -> text")),
    ("mcp::approve_mcp_server", Route("POST /api/mcp/servers/:id/approve")),
    ("mcp::approve_mcp_servers", Route("POST /api/mcp/servers/approve-all")),
    ("mcp::revoke_mcp_server", Route("POST /api/mcp/servers/:id/revoke")),
    ("mcp::keep_mcp_tools", Route("POST /api/mcp/servers/:id/keep-tools")),
    ("mcp::disconnect_mcp_server", Route("POST /api/mcp/servers/:id/disconnect")),
    ("mcp::set_mcp_tool_danger", Route("POST /api/mcp/tools/:toolId/danger")),
    ("connectors::list_connectors", Route("GET /api/connectors")),
    ("connectors::install_connector", Route("POST /api/connectors/install")),
    ("connectors::import_connectors", Route("POST /api/connectors/import")),
    ("connectors::delete_connector", Route("DELETE /api/connectors/:entryId")),
    ("connectors::diagnose_mcp_server", Route("GET /api/mcp/servers/:id/diagnose")),

    ("knowledge::get_global_kb", Route("GET /api/knowledge")),
    ("knowledge::set_global_kb_config", Route("POST /api/knowledge/config")),
    ("knowledge::index_global_knowledge", Route("POST /api/knowledge/index")),
    ("knowledge::list_global_kb_documents", Route("GET /api/knowledge/documents")),
    ("knowledge::clear_global_knowledge", Route("DELETE /api/knowledge")),
    ("knowledge::remove_knowledge_document", Route("DELETE /api/knowledge/documents/:documentId")),
    ("knowledge::get_knowledge_status", Route("GET /api/projects/:id/knowledge")),
    ("knowledge::set_project_kb_config", Route("POST /api/projects/:id/knowledge/config")),
    ("knowledge::index_project_knowledge", Route("POST /api/projects/:id/knowledge/index")),
    ("knowledge::set_project_kb_default", Route("POST /api/projects/:id/knowledge/default")),
    ("knowledge::list_knowledge_documents", Route("GET /api/projects/:id/knowledge/documents")),
    ("knowledge::clear_project_knowledge", Route("DELETE /api/projects/:id/knowledge")),
    ("knowledge::set_chat_knowledge", Route("POST /api/chats/:id/knowledge")),

    ("tool_usage::get_tool_usage", Route("GET /api/tool-usage")),
    ("tool_usage::reset_tool_usage", Route("DELETE /api/tool-usage")),
    ("usage::lifetime_token_usage", Route("GET /api/usage")),
    ("usage_history::usage_history", Route("GET /api/usage/history")),
    ("usage_history::usage_by_project", Route("GET /api/usage/projects")),
    ("usage_history::usage_trends", Route("GET /api/usage/trends")),
    ("usage_history::usage_nudge_dismiss", Route("POST /api/usage/nudge/dismiss")),
    ("usage_review::usage_review", Route("POST /api/usage/review -> chatId")),
    ("zone_snapshot::get_zone_snapshot", Route("GET /api/chats/:id/zone-snapshot")),
    ("zone_snapshot::refresh_zone_snapshot", Route("POST /api/chats/:id/zone-snapshot/refresh")),
    ("usage::session_context_usage", Route("GET /api/chats/:id/usage")),
    ("settings::get_db_stats", Route("GET /api/stats")),
    ("settings::vacuum_database", Route("POST /api/data/vacuum")),
    ("settings::count_old_results", Route("GET /api/old-results")),
    ("settings::delete_old_results", Route("DELETE /api/old-results -> deleted")),
    ("settings::get_setting", Route("GET /api/settings/:key -> value")),
    ("settings::set_setting", Route("PUT /api/settings/:key")),
    ("settings::patch_setting", Route("PATCH /api/settings/:key -> value")),
    ("settings_bundle::export_settings", Route("POST /api/settings/export")),
    ("settings_bundle::plan_settings_import", Route("POST /api/settings/import/plan")),
    ("settings_bundle::import_settings", Route("POST /api/settings/import")),
    ("library_source::get_library_source", Route("GET /api/library/source -> url")),
    ("library_source::set_library_source", Route("PUT /api/library/source -> url")),
    ("library_source::library_packs", Route("GET /api/library/packs")),
    ("library_source::library_preview", Route("POST /api/library/preview")),
    ("library_source::library_install", Route("POST /api/library/install")),
    ("library_source::library_update_preview", Route("POST /api/library/update/preview")),
    ("library_source::library_update", Route("POST /api/library/update")),
    ("packs::export_pack", Route("POST /api/packs/export")),
    ("packs::preview_pack", Route("POST /api/packs/preview")),
    ("packs::open_install_link", Route("POST /api/packs/link")),
    ("packs::install_pack", Route("POST /api/packs/install")),
    ("mirror::mirror_all_chats", Route("POST /api/mirror -> mirrored")),
    ("mirror::kept_edits", Route("GET /api/chats/:id/kept-edits -> count")),
    ("mirror::old_mirror_copies", Route("GET /api/mirror/old -> count")),
    ("mirror::delete_old_mirror_copies", Route("DELETE /api/mirror/old -> deleted")),
    ("chat_import::import_chats", Route("POST /api/import/chats")),
    ("chat_import::import_chats_upload", Route("POST /api/import/chats/upload")),
    ("mirror::import_chat_from_markdown", Route("POST /api/mirror/import")),

    // ── Deliberately GUI-only ────────────────────────────────────────────────
    ("settings::reset_database", GuiOnly(
        "deletes everything and exits the process; a two-step confirmation in front of a human is the whole safety mechanism",
    )),
    ("api::apply_api_settings", GuiOnly(
        "rebinds the server the request arrived on — a caller could lock itself out of the app with no way back in",
    )),
    ("api::api_bind_state", GuiOnly(
        "the Settings panel's read of the same row `/api/health` reports; a caller asks the API itself",
    )),
    ("api::generate_api_token", GuiOnly(
        "a token minted over an already-authenticated channel adds nothing; the point is to hand it to someone who has none",
    )),
    // Registered as `pdf_bridge::` rather than `commands::`, which is how it
    // escaped this table until 0.17.1 — see the drift test.
    ("pdf_bridge::resolve_pdf_read", GuiOnly(
        "answers a request the backend made *of the window*: it hands back page text the webview rasterized, so there is nobody on the other end of it remotely",
    )),
    ("board_snapshot::resolve_board_snapshot", Route("POST /api/board-snapshots/:id")),
    ("speed::speed_report", Route("GET /api/speed-report -> text")),
    ("graphics::graphics_status", Route("GET /api/graphics")),
    ("speed::resolve_speed_report", Route("POST /api/speed-report/:id")),
    ("speed::app_usage", GuiOnly("the desktop window adding up what it uses while open; read it with GET /api/speed-report")),
    ("unsaved::changes_waiting", GuiOnly("the window saying it is about to save an edit, so quitting waits a moment for it; a write over the API is saved when it answers")),
    ("speed::speed_launch", GuiOnly("the desktop window reporting how long its own launch took; read it with GET /api/speed-report")),
    ("reveal::window_drawn", GuiOnly("a window saying its page has drawn, so it can be seen; an agent shows the window with PATCH /api/window")),
    ("dropbridge::drop_paths", GuiOnly("reads the paths of a drop on this machine's window from its drag pasteboard; a remote client's drops never reach it")),
    ("launch::take_pending_launch", GuiOnly("hands the desktop window the path this machine launched it on")),
    ("updater_access::updater_retry_authorization", GuiOnly("hands the window the built-in read token for one retry; a remote caller must never receive it")),
    ("window::clear_window_effects", GuiOnly("the window takes its own blur off when its theme turns it off; an agent sets windowBlur and windowTransparent with PATCH /api/theme")),
    ("claude_import::scan_claude_code", GuiOnly("the window's scan carries credentials for its own import; an agent uses GET /api/claude-code/scan and POST /api/claude-code/import, which leave env and header values out")),
    ("files::open_path", GuiOnly("opens a path in this machine's shell — nothing a remote caller can observe")),
    ("files::reveal_path", GuiOnly("the window's own Reveal: from a paired phone it would act on the desktop's screen; an agent uses POST /api/fs/reveal, which keeps to known folders")),
    ("preview::print_html", GuiOnly("opens a print window on this machine's screen; a remote client prints from its own browser")),
    ("preview::allow_preview", GuiOnly("lets the window's own viewer load a file it opened; a remote client gets the file's text instead")),
    ("files::read_output_file", GuiOnly("feeds the in-window report preview; the file tools read files for callers")),
    ("attachments::upload_attachment", GuiOnly("moves bytes the window already holds into app storage")),
    ("attachments::save_pdf_attachment", GuiOnly("same, for a PDF the window has rasterized")),
    ("attachments::write_export_bytes", GuiOnly("writes a picture or PDF to a path the user picked in a native save dialog")),
    ("share_intake::take_share_intake", GuiOnly("the phone reading what it was opened for: a share from another app, or a launcher shortcut; only the phone itself has it")),
    ("phone_notify::set_app_visible", GuiOnly("the phone telling its own backend whether the app is on screen, so the backend knows when to post a notification")),
    ("win_toast::toast_show", GuiOnly("the window posting a Windows toast in its chat's group; an agent triggers notices through the runs themselves")),
    ("win_toast::toast_clear", GuiOnly("the window removing a chat's Windows toasts when the chat is opened")),
    ("attachments::write_export_file", GuiOnly("writes to a path the user picked in a native save dialog")),
    ("attachments::get_attachment_images", GuiOnly("hands the window back image bytes it is about to render")),
    ("voice::list_voice_input_devices", GuiOnly("this machine's microphones")),
    ("voice::start_dictation", GuiOnly("captures from this machine's microphone")),
    ("voice::stop_dictation", GuiOnly("ends a capture that only the window could have started")),
    ("voice::retry_dictation", GuiOnly("re-sends a capture only the window could have made")),
    ("voice::cancel_dictation", GuiOnly("ends a capture that only the window could have started")),
    ("voice::dictation_level", GuiOnly("live meter for the window's mic button")),
    ("voice::dictation_partial", GuiOnly("provisional transcript of a capture only the window could have started")),
    ("voice::synthesize_speech", Route("POST /api/voice/speech")),
    ("voice::summarize_for_speech", Route("POST /api/voice/speech/summary -> text")),
    ("voice::list_tts_voices", Route("GET /api/voice/voices")),
    ("voice::list_cloned_voices", Route("GET /api/voice/cloned")),
    ("voice::create_cloned_voice", GuiOnly("reads a sample from a path the native file dialog picked; POST /api/voice/cloned takes the clip itself")),
    ("voice::delete_cloned_voice", Route("DELETE /api/voice/cloned/:name")),
    ("voice::set_cloned_voice_text", Route("PUT /api/voice/cloned/:name")),
    ("voice::transcribe_audio_file", GuiOnly("transcribes a file chosen in a native file dialog")),
    ("voice::local_stt_status", Route("GET /api/voice/local-stt")),
    ("voice::install_local_stt", Route("POST /api/voice/local-stt/install")),
    ("voice::cancel_local_stt_install", Route("POST /api/voice/local-stt/cancel")),
    ("voice::remove_local_stt_model", Route("DELETE /api/voice/local-stt/models/:model")),
    ("voice::remove_local_stt_gpu_engine", Route("DELETE /api/voice/local-stt/gpu-engine")),
    // Was GUI-only until 0.17.4, on the reasoning that the window already holds
    // the bytes. It still does — but the window can now be a phone, and the
    // phone is precisely the device where dictating is the point. Capture
    // happens in the WebView, transcription happens here, on the provider the
    // desktop is configured with. Nothing is inferred on the phone.
    ("voice::transcribe_audio_upload", Route("POST /api/transcribe")),
    // Remote access (0.17.0). The pairing *redemption* has no command of its
    // own — a device with no token cannot call a Tauri command, so `POST
    // /api/pair` is the only way in and there is nothing here to pair it with.
    ("remote::remote_status", Route("GET /api/remote")),
    ("remote::list_network_interfaces", Route("GET /api/network-interfaces")),
    ("remote::list_paired_devices", Route("GET /api/devices")),
    ("remote::revoke_paired_device", Route("DELETE /api/devices/:id")),
    ("remote::forget_paired_device", Route("DELETE /api/devices/:id")),
    ("remote::rename_paired_device", Route("POST /api/devices/:id")),
    ("remote::pairing_status", Route("GET /api/pairing")),
    ("remote::open_pairing", Route("POST /api/pairing")),
    ("remote::arm_pairing", Route("POST /api/pairing/arm")),
    ("remote::close_pairing", Route("DELETE /api/pairing")),
    ("remote::browser_login_url", GuiOnly("mints a sign-in link for a browser tab on this machine; a caller that could ask for one could sign itself in as the user")),
    ("messages::pending_approvals", Route("GET /api/approvals")),
    ("messages::app_call_words", Route("POST /api/approvals/words")),
    ("messages::pending_questions", Route("GET /api/questions")),
    ("messages::answer_question", Route("POST /api/questions/:id/answer")),

];

// ─── Handlers ─────────────────────────────────────────────────────────────────
//
// Each is a thin adapter: pull the managed `AppState` back out of the app
// handle and call the same function the GUI calls. Nothing here re-implements
// behaviour, so a route and a button cannot drift apart.

/// A 403 in the API's error shape.
fn forbidden(error: String) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": error }))).into_response()
}

fn app_state(st: &ApiState) -> tauri::State<'_, AppState> {
    st.app.state::<AppState>()
}

/// JSON body helpers, for the one-off shapes that don't deserve a named struct.
fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(str::to_string)
}
fn b(v: &Value, key: &str) -> Option<bool> {
    v.get(key).and_then(|x| x.as_bool())
}
/// A field that may be left out or null; of another kind it is refused, not dropped: what is left out has a meaning.
fn typed<T: serde::de::DeserializeOwned>(v: &Value, key: &str, what: &str) -> Result<Option<T>, ApiError> {
    serde_json::from_value(v.get(key).cloned().unwrap_or(Value::Null))
        .map_err(|_| ApiError(crate::error::AppError::Invalid(format!("nothing was changed: {key} is {what}"))))
}
fn required(v: &Value, key: &str) -> Result<String, ApiError> {
    s(v, key).ok_or_else(|| {
        ApiError(crate::error::AppError::Invalid(format!("'{key}' is required")))
    })
}

const NO_CONTENT: StatusCode = StatusCode::NO_CONTENT;

/// Every route this build serves. Unauthenticated on purpose: a caller working
/// out why nothing else answers should not have to authenticate to read the map.
pub async fn routes(Query(q): Query<std::collections::HashMap<String, String>>) -> impl IntoResponse {
    let word = q.get("q").map(|w| w.trim().to_lowercase()).filter(|w| !w.is_empty());
    let all = || ROUTES.iter().filter(|r| word.as_ref().is_none_or(|w| r.path.to_lowercase().contains(w) || r.description.to_lowercase().contains(w)));
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "routeSetVersion": ROUTE_SET_VERSION,
        "routes": all().collect::<Vec<_>>(),
    }))
}

// ── Providers, zones, library ────────────────────────────────────────────────

pub async fn list_providers(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::providers::list_providers(app_state(&st)).await?).into_response())
}

pub async fn upsert_provider(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(mut body): Json<commands::providers::ProviderInput>,
) -> ApiResult<Response> {
    if agent.is_some() {
        crate::api::credentials::provider_input(&st.db, &mut body).await?;
    }
    body.name = named(&body.name, "a provider")?;
    Ok(Json(commands::providers::upsert_provider(app_state(&st), body).await?).into_response())
}

pub async fn delete_provider(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::providers::delete_provider(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn provider_models(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    use crate::error::AppError;
    match commands::providers::fetch_models(app_state(&st), id).await {
        Ok(models) => Ok(Json(models).into_response()),
        // The provider failed, not this app: it can't be reached, or it answered an error.
        Err(e @ (AppError::Http(_) | AppError::Provider(_))) => {
            let mut res = ApiError(e).into_response();
            *res.status_mut() = StatusCode::BAD_GATEWAY;
            Ok(res)
        }
        Err(e) => Err(e.into()),
    }
}

pub async fn upsert_zone(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(mut body): Json<commands::zones::ZoneInput>,
) -> ApiResult<Response> {
    if agent.is_some() {
        agent_zone_check(&st.db, &mut body).await?;
    }
    if let Some(raw) = body.tools_enabled.as_deref() {
        unknown_tools_check(raw)?;
    }
    zone_fields_check(&st.db, &mut body).await?;
    Ok(Json(commands::zones::upsert_zone(app_state(&st), body).await?).into_response())
}

/// An agent's zone write: the zone's own rules and the secrets ticked for it stay what they are; a
/// write that leaves them out keeps them, one that changes them is refused.
async fn agent_zone_check(db: &sqlx::SqlitePool, body: &mut commands::zones::ZoneInput) -> Result<(), ApiError> {
    let id = body.id.as_deref().unwrap_or_default();
    let existing: Option<String> = sqlx::query_scalar("SELECT approvals FROM zones WHERE id = ?1")
        .bind(id)
        .fetch_optional(db)
        .await
        .map_err(|e| ApiError(e.into()))?
        .flatten();
    if body.approvals.is_some() && !same_rules(body.approvals.as_deref(), existing.as_deref()) {
        return Err(agent_rules_refused("A zone's approval rules"));
    }
    body.approvals = existing;
    let kept = crate::secrets::keep_zone_list(db, id, body.tool_config.as_deref()).await?;
    let list = |s: &str| serde_json::from_str::<Value>(s).ok().and_then(|v| v.get("secrets").cloned());
    if body.tool_config.as_deref().and_then(list).is_some_and(|l| Some(l) != list(&kept)) {
        return Err(ApiError(crate::error::AppError::Invalid(
            "which secrets a zone may use is the user's to tick, in the zone's settings under Secrets; send toolConfig without \"secrets\" and the list stays as it is".into(),
        )));
    }
    body.tool_config = Some(kept);
    crate::api::credentials::zone_limit(db, id, body.max_tokens).await?;
    crate::api::credentials::fallback_kept(db, id, body.fallback_zone_id.as_deref()).await?;
    agent_zone_fence_check(db, id, body.tool_config.as_deref()).await?;
    agent_window_check(db, id, body.tool_config.as_deref()).await
}

/// Whether an unattended run may put a browser window on the user's screen is theirs too.
async fn agent_window_check(db: &sqlx::SqlitePool, id: &str, tool_config: Option<&str>) -> Result<(), ApiError> {
    let stored: Option<String> = sqlx::query_scalar("SELECT tool_config FROM zones WHERE id = ?1").bind(id).fetch_optional(db).await.map_err(|e| ApiError(e.into()))?;
    let pops = |s: Option<&str>| s.and_then(|s| serde_json::from_str::<Value>(s).ok()).is_some_and(|v| v["browser_show_unattended"] == true);
    if pops(tool_config) && !pops(stored.as_deref()) {
        return Err(ApiError(crate::error::AppError::Invalid(
            "whether unattended runs may open a browser window on the user's screen is theirs to switch on, in the zone's settings".into(),
        )));
    }
    Ok(())
}

/// What the zone editor already holds a zone to, for a write over the API
/// (sweep 30: a blank name, `temperature: 99`, a zone as its own fallback, a
/// colour that is no colour and `toolConfig: "{oops"` were all stored). Only
/// here, like `unknown_tools_check`: imports keep what they carry.
async fn zone_fields_check(db: &sqlx::SqlitePool, z: &mut commands::zones::ZoneInput) -> Result<(), ApiError> {
    let bad = |m: String| ApiError(crate::error::AppError::Invalid(m));
    z.name = crate::util::names::shown(&z.name);
    if z.name.is_empty() {
        return Err(bad("a zone needs a name".into()));
    }
    if let Some(t) = z.temperature.filter(|t| !(0.0..=2.0).contains(t)) {
        return Err(bad(format!("temperature {t} is out of range: 0 to 2")));
    }
    if let Some(p) = z.top_p.filter(|p| !(0.0..=1.0).contains(p)) {
        return Err(bad(format!("topP {p} is out of range: 0 to 1")));
    }
    if let Some(m) = z.max_tokens.filter(|m| *m < 1) {
        return Err(bad(format!("maxTokens {m} must be at least 1")));
    }
    if let Some(raw) = z.tool_config.as_deref().filter(|s| !s.trim().is_empty()) {
        if !matches!(serde_json::from_str::<Value>(raw), Ok(Value::Object(_))) {
            return Err(bad("toolConfig must be a JSON object, as a string".into()));
        }
    }
    if z.fallback_zone_id.is_some() && z.fallback_zone_id == z.id {
        return Err(bad("a zone can't be its own fallback".into()));
    }
    z.accent_color = match z.accent_color.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(c) => Some(crate::commands::projects::normalize_color(c)?),
        None => None,
    };
    z.icon = z.icon.take().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if let Some(icon) = z.icon.as_deref() {
        crate::commands::projects::check_icon(db, icon).await?;
    }
    Ok(())
}

/// Refuse a zone's `toolsEnabled` that names a tool group nothing offers
/// (`"shell"` for `shell_exec`): it was stored and then skipped at every turn,
/// so the zone silently had no such tool. Only here, not in the zone store,
/// because imports and old presets may still carry retired ids.
fn unknown_tools_check(raw: &str) -> Result<(), ApiError> {
    let ids: Vec<String> = serde_json::from_str(raw).map_err(|_| {
        ApiError(crate::error::AppError::Invalid("toolsEnabled must be a JSON array of tool ids, as a string".into()))
    })?;
    let unknown: Vec<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|t| crate::tools::ToolId::from_str(t).is_none() && !crate::mcp::is_mcp_tool(t))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let known: Vec<&str> = crate::tools::ALL_TOOL_IDS.iter().map(|t| t.as_str()).collect();
    Err(ApiError(crate::error::AppError::Invalid(format!(
        "no tool group {}; the groups are {} (and MCP tool ids)",
        unknown.join(", "),
        known.join(", ")
    ))))
}

pub async fn keep_zone(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    commands::zones::keep(&st.db, &id).await?;
    Ok(NO_CONTENT)
}

pub async fn delete_zone(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    if agent.is_some() {
        crate::api::credentials::zone_deleted(&st.db, &id).await?;
    }
    commands::zones::delete_zone(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn list_zone_fallbacks() -> ApiResult<Response> {
    Ok(Json(commands::zones::list_zone_fallbacks()).into_response())
}

pub async fn probe_zone(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let back = commands::zones::probe_zone(st.app.clone(), app_state(&st), id.clone()).await?;
    Ok(Json(serde_json::json!({ "zoneId": id, "back": back })).into_response())
}

pub async fn return_zone(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    // A wrong id is a 404, not "it wasn't down".
    if !commands::zones::zones_in(&st.db, true).await?.iter().any(|z| z.id == id) {
        return Err(crate::error::AppError::NotFound(format!("zone {id}")).into());
    }
    let was_down = commands::zones::return_zone(st.app.clone(), id.clone());
    Ok(Json(serde_json::json!({ "zoneId": id, "wasDown": was_down })).into_response())
}

/// `POST /api/zones/:id/sandbox-allow {path, remove?}`: allow a folder for this
/// zone's sandboxed shell runs (or take it back). → {zoneId, allowed: [paths]}
pub async fn zone_sandbox_allow(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let bad = |m: String| ApiError(crate::error::AppError::Invalid(m));
    let path = required(&body, "path")?;
    let remove = body.get("remove").and_then(Value::as_bool).unwrap_or(false);
    let app = app_state(&st);
    let mut tx = app.db.begin_with(crate::db::WRITE).await.map_err(|e| ApiError(e.into()))?;
    let row: Option<(Option<String>,)> = sqlx::query_as("SELECT tool_config FROM zones WHERE id = ?1")
        .bind(&id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| ApiError(e.into()))?;
    let Some((cfg,)) = row else { return Err(bad(format!("no zone {id}"))) };
    let home = crate::secret_places::home();
    let new = crate::sandbox::edit_allowed(cfg.as_deref().unwrap_or("{}"), &path, remove, &home).map_err(bad)?;
    // `updated_at` too: by it an open editor takes the change in, or its next save would put the old list back.
    sqlx::query("UPDATE zones SET tool_config = ?2, updated_at = MAX(?3, updated_at + 1) WHERE id = ?1")
        .bind(&id)
        .bind(&new)
        .bind(commands::now_ts())
        .execute(&mut *tx)
        .await
        .map_err(|e| ApiError(e.into()))?;
    tx.commit().await.map_err(|e| ApiError(e.into()))?;
    let allowed = crate::sandbox::allowed_folders(&serde_json::from_str(&new).unwrap_or_default());
    Ok(Json(serde_json::json!({ "zoneId": id, "allowed": allowed })).into_response())
}

pub async fn thinking_profile(
    State(st): State<ApiState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let model = q.get("model").cloned().unwrap_or_default();
    let out =
        commands::zones::thinking_profile(app_state(&st), q.get("providerId").cloned(), model)
            .await?;
    Ok(Json(out).into_response())
}

pub async fn list_library(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::library::list_library_entries(app_state(&st)).await?).into_response())
}

pub async fn fetch_zone_link(agent: Option<axum::Extension<crate::api::FromAgent>>, Json(body): Json<Value>) -> ApiResult<Response> {
    // It answers with what it read, from the user's own network too: that asks no one, so it is only theirs.
    if agent.is_some() {
        return Err(ApiError(crate::error::AppError::Invalid("only the user adds a zone from a link here: read it with smart_fetch, then POST /api/zone-library".into())));
    }
    Ok(Json(json!({ "text": commands::library::fetch_zone_link(required(&body, "url")?).await? })).into_response())
}

pub async fn upsert_library(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(mut entry): Json<commands::library::LibraryEntry>,
) -> ApiResult<Response> {
    if agent.is_some() {
        // Only the user's own zones, saved by them, keep looser rules.
        (entry.saved_here, entry.curated) = (false, false);
    }
    Ok(Json(commands::library::upsert_library_entry(app_state(&st), entry).await?).into_response())
}

pub async fn delete_library(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::library::delete_library_entry(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

// ── Asked before an approval card ────────────────────────────────────────────

/// A dry run (`api::ask_in_process`) stops here: the checks the handler would make, by the same functions, and never the handler.
pub(crate) async fn dry_run(State(st): State<ApiState>, path: axum::extract::MatchedPath, params: axum::extract::RawPathParams, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    if req.extensions().get::<crate::api::DryRun>().is_none() {
        return next.run(req).await;
    }
    let (parts, body) = req.into_parts();
    let id = params.iter().next().map(|(_, v)| v.to_string()).unwrap_or_default();
    let body = axum::body::to_bytes(body, usize::MAX).await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let Some(agent) = parts.extensions.get::<crate::api::FromAgent>() else { return StatusCode::NOT_MODIFIED.into_response() };
    match refused_early(&st, agent, parts.method.as_str(), path.as_str(), id, parts.uri.query().unwrap_or(""), body).await {
        Err(e) => e.into_response(),
        Ok(()) => StatusCode::NOT_MODIFIED.into_response(),
    }
}

/// The writes whose refusal can be known before they are made: limits, caps, and the rules that hold them. A body that
/// doesn't read passes here and is answered by its route, as is every write not listed.
async fn refused_early(st: &ApiState, agent: &crate::api::FromAgent, method: &str, route: &str, id: String, query: &str, mut body: Value) -> Result<(), ApiError> {
    use crate::api::credentials as rules;
    fn read<T: serde::de::DeserializeOwned>(v: &Value) -> Option<T> {
        serde_json::from_value(v.clone()).ok()
    }
    match (method, route) {
        ("PATCH", "/api/settings/:key") if id == "app_settings" => {
            token_patch_check(true, &body)?;
            if let Value::Object(patch) = &mut body {
                commands::settings::check_kinds(&id, patch)?;
                agent_patch_check(st, patch).await?;
            }
        }
        ("PUT", "/api/settings/:key") if id == "app_settings" => {
            let value = body["value"].as_str().unwrap_or_default();
            if let Ok(Value::Object(whole)) = serde_json::from_str::<Value>(value) {
                commands::settings::check_kinds(&id, &whole)?;
                agent_row_check(st, value).await?;
            }
        }
        ("PATCH", "/api/theme") => {
            if let Value::Object(patch) = &body {
                agent_theme_check(st, patch, false).await?;
            }
        }
        ("PATCH", "/api/settings/:key") if id == "theme" => {
            if let Value::Object(patch) = &body {
                agent_theme_check(st, patch, false).await?;
            }
        }
        ("PUT", "/api/settings/:key") if id == "theme" => {
            if let Ok(Value::Object(whole)) = serde_json::from_str::<Value>(body["value"].as_str().unwrap_or_default()) {
                agent_theme_check(st, &whole, true).await?;
            }
        }
        ("POST", "/api/providers") => {
            if let Some(mut provider) = read::<commands::providers::ProviderInput>(&body) {
                rules::provider_input(&st.db, &mut provider).await?;
            }
        }
        ("POST", "/api/zones") => {
            if let Some(mut zone) = read::<commands::zones::ZoneInput>(&body) {
                agent_zone_check(&st.db, &mut zone).await?;
            }
        }
        ("DELETE", "/api/zones/:id") => rules::zone_deleted(&st.db, &id).await?,
        ("POST", "/api/projects") => {
            if let Some(input) = read::<commands::projects::ProjectInput>(&body) {
                agent_project_check(st, &input).await?;
            }
        }
        ("PATCH", "/api/projects/:id") if commands::projects::get_project(&st.db, &id).await.is_ok() => agent_project_check(st, &project_of(id, &mut body)?).await?,
        ("DELETE", "/api/projects/:id") => rules::project_deleted(&st.db, &id, query.split('&').any(|p| p == "deleteChats=true")).await?,
        ("POST", "/api/chats/:id/spend-limit") => {
            let limit = typed::<u64>(&body, "limit", "a whole number of tokens (0: no limit), or null for the default")?.map(|n| n.min(i64::MAX as u64) as i64);
            rules::chat_limit(&st.db, &id, limit).await?;
        }
        ("DELETE", "/api/chats/:id") => rules::chat_deleted(&st.db, &id).await?,
        ("POST", "/api/goals") => agent_goal_check(&body)?,
        ("POST", "/api/goals/:id/resume" | "/api/goals/:id/items/:itemId/retry") => {
            rules::goal_resumed(&st.db, &id, typed(&body, "capUsd", "a number of dollars")?).await?
        }
        ("PATCH", "/api/goal-templates/:id") => rules::template_cap(&st.db, &id, &body).await?,
        ("POST", "/api/triggers") => drop(trigger_of(st, Some(agent), body).await?),
        ("DELETE", "/api/triggers/:id" | "/api/schedules/:id") => rules::capped_deleted(&st.db, &id).await?,
        ("POST", "/api/triggers/:id/enabled") if body["enabled"] == true => return Err(invalid(AGENT_TURNS_ON.into())),
        ("POST", "/api/schedules") => {
            if let Some(run) = read::<crate::schedule::ScheduleInput>(&body) {
                rules::run_filed(&st.db, agent, &run).await?;
            }
        }
        _ => {}
    }
    Ok(())
}

// ── Projects & tags ──────────────────────────────────────────────────────────

/// Refuse an agent's project write that raises its token limit or changes its approval rules.
async fn agent_project_check(st: &ApiState, input: &commands::projects::ProjectInput) -> Result<(), ApiError> {
    crate::api::credentials::project_limit(&st.db, input.id.as_deref(), input.spend_limit).await?;
    crate::api::credentials::project_zone_kept(&st.db, input.id.as_deref(), input.default_zone_id.as_ref().map(Option::as_deref)).await?;
    let Some(incoming) = &input.approvals else { return Ok(()) }; // left out: kept
    let incoming = match incoming {
        Some(Value::String(s)) => Some(s.clone()),
        Some(v) => Some(v.to_string()),
        None => None,
    };
    let existing: Option<String> = match input.id.as_deref().filter(|i| !i.trim().is_empty()) {
        Some(id) => sqlx::query_scalar("SELECT approvals FROM projects WHERE id = ?1")
            .bind(id)
            .fetch_optional(&st.db)
            .await
            .map_err(|e| ApiError(e.into()))?
            .flatten(),
        None => None,
    };
    if !same_rules(incoming.as_deref(), existing.as_deref()) {
        return Err(agent_rules_refused("A project's approval rules"));
    }
    Ok(())
}

pub async fn upsert_project(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<commands::projects::ProjectInput>,
) -> ApiResult<Response> {
    if agent.is_some() {
        agent_project_check(&st, &body).await?;
    }
    Ok(Json(commands::projects::upsert_project(st.app.clone(), app_state(&st), body).await?).into_response())
}

pub async fn get_project(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::projects::get_project(&st.db, &id).await?).into_response())
}

/// Change some of a project's fields, leaving the rest. The upsert with the id
/// taken from the path, except that PATCH never creates: an agent that got the
/// id wrong should hear so, not find a second project.
pub async fn patch_project(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(mut body): Json<Value>,
) -> ApiResult<Response> {
    commands::projects::get_project(&st.db, &id).await?;
    let input = project_of(id, &mut body)?;
    if agent.is_some() {
        agent_project_check(&st, &input).await?;
    }
    Ok(Json(commands::projects::upsert_project(st.app.clone(), app_state(&st), input).await?).into_response())
}

/// The upsert a PATCH of `id` asks for.
fn project_of(id: String, body: &mut Value) -> Result<commands::projects::ProjectInput, ApiError> {
    let obj = body.as_object_mut().ok_or_else(|| {
        ApiError(crate::error::AppError::Invalid("the body must be a JSON object".into()))
    })?;
    obj.insert("id".into(), json!(id));
    serde_json::from_value(body.take()).map_err(|e| {
        ApiError(crate::error::AppError::Invalid(format!(
            "{e} (GET /api/projects/schema lists the fields)"
        )))
    })
}

pub async fn project_schema(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::projects::project_schema(&st.db).await?).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteProjectQuery {
    #[serde(default)]
    delete_chats: Option<bool>,
    #[serde(default)]
    undo_seconds: Option<u32>,
}

pub async fn delete_project(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
    Query(q): Query<DeleteProjectQuery>,
) -> ApiResult<StatusCode> {
    if agent.is_some() {
        crate::api::credentials::project_deleted(&st.db, &id, q.delete_chats.unwrap_or(false)).await?;
    }
    commands::projects::delete_project(st.app.clone(), app_state(&st), id, q.delete_chats, q.undo_seconds).await?;
    Ok(NO_CONTENT)
}

pub async fn upsert_tag(
    State(st): State<ApiState>,
    Json(mut body): Json<commands::projects::TagInput>,
) -> ApiResult<Response> {
    body.name = named(&body.name, "a tag")?;
    Ok(Json(commands::projects::upsert_tag(app_state(&st), body).await?).into_response())
}

pub async fn delete_tag(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::projects::delete_tag(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn all_chat_tags(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::chats::get_all_chat_tags(app_state(&st)).await?).into_response())
}

// ── Chats ────────────────────────────────────────────────────────────────────

/// A name as it is kept: on one line, and with something in it to read.
fn named(name: &str, what: &str) -> Result<String, ApiError> {
    Some(crate::util::names::shown(name)).filter(|n| !n.is_empty()).ok_or_else(|| ApiError(crate::error::AppError::Invalid(format!("{what} needs a name"))))
}

/// Refuse an agent a new chat where the rules are looser, or more may be spent, than in the one it is in.
async fn agent_makes_chat(st: &ApiState, agent: &Option<axum::Extension<crate::api::FromAgent>>, project: Option<&str>, zone: Option<&str>) -> Result<(), ApiError> {
    if let Some(axum::Extension(agent)) = agent {
        crate::api::credentials::chat_made(&st.db, agent, project.filter(|p| !p.is_empty()), zone.filter(|z| !z.is_empty())).await?;
    }
    Ok(())
}

/// [`agent_makes_chat`] for chats that come from a file.
async fn agent_brings_chats(st: &ApiState, agent: &Option<axum::Extension<crate::api::FromAgent>>, project: Option<&str>, zone: Option<&str>) -> Result<(), ApiError> {
    if let Some(axum::Extension(agent)) = agent {
        crate::api::credentials::chats_brought(&st.db, agent, project.filter(|p| !p.is_empty()), zone.filter(|z| !z.is_empty())).await?;
    }
    Ok(())
}

pub async fn delete_chat(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> ApiResult<StatusCode> {
    if agent.is_some() {
        crate::api::credentials::chat_deleted(&st.db, &id).await?;
    }
    // A locked chat needs its password: `{"password": "…"}` in the body, and what becomes of its study sets.
    let said = |k: &str| body.as_ref().and_then(|b| b.get(k)).and_then(Value::as_str).map(String::from);
    let (password, study_sets) = (said("password"), said("studySets"));
    let undo = body.as_ref().and_then(|b| b.get("undoSeconds")).and_then(Value::as_u64).map(|s| s.min(u32::MAX.into()) as u32);
    commands::chats::delete_chat(st.app.clone(), app_state(&st), id, password, study_sets, undo).await?;
    Ok(NO_CONTENT)
}

/// Bringing back what was deleted is the user's: to an agent it is gone.
fn undo_is_the_users(agent: &Option<axum::Extension<crate::api::FromAgent>>) -> ApiResult<()> {
    match agent {
        Some(_) => Err(ApiError(crate::error::AppError::Invalid("bringing back what was deleted is the user's to do, with Undo".into()))),
        None => Ok(()),
    }
}

pub async fn restore_chat(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    undo_is_the_users(&agent)?;
    crate::undelete::restore_chat(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn restore_project(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    undo_is_the_users(&agent)?;
    crate::undelete::restore_project(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn rename_chat(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    commands::chats::rename_chat(app_state(&st), id, required(&body, "title")?, body.get("ifUntitled").and_then(Value::as_bool)).await?;
    Ok(NO_CONTENT)
}

/// `{pinned}`, true when left out.
fn pinned_arg(body: Option<Json<Value>>) -> ApiResult<bool> {
    match body.as_ref().and_then(|b| b.get("pinned")) {
        None => Ok(true),
        Some(v) => v.as_bool().ok_or_else(|| ApiError(crate::error::AppError::Invalid("`pinned` takes true or false".into()))),
    }
}

pub async fn pin_chat(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<StatusCode> {
    crate::pins::set_chat_pinned(st.app.clone(), app_state(&st), id, pinned_arg(body)?).await?;
    Ok(NO_CONTENT)
}

pub async fn pin_board(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<StatusCode> {
    crate::pins::set_board_pinned(st.app.clone(), app_state(&st), id, pinned_arg(body)?).await?;
    Ok(NO_CONTENT)
}

/// `{archived}` (left out: true): out of the lists, keeping everything; false brings it back.
/// No body, or `{}`, archives. A misspelled field would too, so it is refused.
fn archived_body(body: Option<&Value>) -> Result<bool, ApiError> {
    let bad = || ApiError(crate::error::AppError::Invalid("the body is {\"archived\": true} or {\"archived\": false}".into()));
    let Some(body) = body else { return Ok(true) };
    let map = body.as_object().ok_or_else(bad)?;
    match map.get("archived") {
        None if map.is_empty() => Ok(true),
        Some(v) if map.len() == 1 => v.as_bool().ok_or_else(bad),
        _ => Err(bad()),
    }
}

pub async fn set_chat_archived(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> ApiResult<StatusCode> {
    let archived = archived_body(body.as_ref().map(|Json(b)| b))?;
    crate::archive::set_chat_archived(st.app.clone(), app_state(&st), id, archived).await?;
    Ok(NO_CONTENT)
}

/// Lock with the app password (or re-lock now). A password in the body is
/// refused rather than ignored: setting a per-chat one is the user's, in the
/// window, and silently locking with a different password than asked would
/// leave a chat its owner cannot open.
pub async fn lock_chat(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> ApiResult<StatusCode> {
    // `null` is the remote window's "no password": the app password.
    if body.as_ref().is_some_and(|b| b.get("password").is_some_and(|p| !p.is_null())) {
        return Err(crate::error::AppError::Invalid(
            "the API locks with the app password only; a per-chat password is set in the window".into(),
        )
        .into());
    }
    let locked = crate::chat_lock::lock_with_app_password(&st.db, &id).await;
    crate::chat_lock::notify(&st.app);
    locked?;
    Ok(NO_CONTENT)
}

/// Unlock for the caller only — this paired device or browser tab (0.21).
/// The static token is refused in `chat_lock::unlock_as`, and `app_control`
/// refuses the path before it gets here.
pub async fn unlock_chat(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let password = required(&body, "password")?;
    let holder = crate::chat_lock::current_holder();
    let open = crate::chat_lock::unlock_as(&st.db, &holder, &id, &password).await?;
    if open {
        crate::chat_lock::notify(&st.app);
    }
    Ok(Json(open).into_response())
}

pub async fn chat_lock_status(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(crate::chat_lock::chat_lock_status(app_state(&st)).await?).into_response())
}

pub async fn chat_lock_activity(State(st): State<ApiState>, body: Option<Json<Value>>) -> ApiResult<StatusCode> {
    let idle = body.as_ref().and_then(|b| b.get("idle")).and_then(Value::as_bool);
    crate::chat_lock::chat_lock_activity(st.app.clone(), idle).await?;
    Ok(NO_CONTENT)
}

pub async fn generate_title(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let title = commands::chats::generate_title(
        st.app.clone(),
        app_state(&st),
        id,
        b(&body, "wholeConversation"),
    )
    .await?;
    Ok(Json(json!({ "title": title })).into_response())
}

pub async fn compact_chat(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let method = s(&body, "method").unwrap_or_else(|| "smart".into());
    let report = commands::chats::compact_chat(st.app.clone(), app_state(&st), id, method).await?;
    Ok(Json(report).into_response())
}

pub async fn list_scheduled_runs(State(st): State<ApiState>) -> ApiResult<Response> {
    let runs = commands::schedules::list_scheduled_runs(app_state(&st)).await?;
    Ok(Json(runs).into_response())
}

pub async fn upsert_scheduled_run(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let mut run: crate::schedule::ScheduleInput = serde_json::from_value(body)
        .map_err(|e| ApiError(crate::error::AppError::Invalid(format!("not a scheduled run: {e}"))))?;
    if let Some(axum::Extension(agent)) = &agent {
        run.created_by_chat_id = Some(agent.chat.clone());
        crate::api::credentials::run_filed(&st.db, agent, &run).await?;
    }
    let out = commands::schedules::upsert_scheduled_run(st.app.clone(), app_state(&st), run).await?;
    Ok(Json(out).into_response())
}

pub async fn delete_scheduled_run(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    if agent.is_some() {
        crate::api::credentials::capped_deleted(&st.db, &id).await?;
    }
    commands::schedules::delete_scheduled_run(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn run_scheduled_now(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::schedules::run_scheduled_now(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64)
}

type ShareFields = (Option<f64>, Option<i64>, Option<bool>);
fn share_fields(b: &Value) -> Result<ShareFields, ApiError> {
    Ok((typed(b, "capUsd", "a number of dollars")?, typed(b, "hours", "a whole number of hours")?, typed(b, "public", "true or false")?))
}

pub async fn get_chat_share(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::share::get_chat_share(app_state(&st), id).await?).into_response())
}

/// An agent's write to a chat's or board's share: it may narrow a live one. Who gets to read the chat, for how long and
/// from where is the user's to say.
async fn agent_share_check(db: &sqlx::SqlitePool, id: &str, b: &Value) -> Result<(), ApiError> {
    use crate::remote::share;
    let refuse = |what: &str| Err(ApiError(crate::error::AppError::Invalid(format!(
        "nothing was changed: {what} is the user's to do, as it lets others read it. Ask them to do it with the Share button; you may stop a share, shorten it or lower its cap"
    ))));
    let live = match share::active(db, id).await? {
        Some(s) => Some(s),
        None => share::active_board(db, id).await?,
    };
    let Some(live) = live else { return refuse("sharing a chat or a board") };
    if b["public"] == true && !crate::remote::funnel::is_public(&live.chat_id) {
        return refuse("putting a share on the public internet");
    }
    let until = |hours: i64| commands::now_ts() + hours.clamp(1, 24 * 30) * 3_600_000;
    // A new code for a link whose time is up starts its time again (`share::update`).
    if b["hours"].as_i64().is_some_and(|h| until(h) > live.expires_at) || (b["newCode"] == true && live.expires_at <= commands::now_ts()) {
        return refuse("making a share's link work for longer");
    }
    Ok(share::agent_cap(db, id, num(b, "capUsd")).await?)
}

pub async fn start_chat_share(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<Response> {
    if agent.is_some() {
        agent_share_check(&st.db, &id, &b).await?;
    }
    let (cap, hours, public) = share_fields(&b)?;
    Ok(Json(commands::share::start_chat_share(st.app.clone(), app_state(&st), id, cap, hours, public).await?).into_response())
}

pub async fn update_chat_share(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<Response> {
    if agent.is_some() {
        agent_share_check(&st.db, &id, &b).await?;
    }
    let (cap, hours, public) = share_fields(&b)?;
    let new_code = typed(&b, "newCode", "true or false")?;
    Ok(Json(commands::share::update_chat_share(st.app.clone(), app_state(&st), id, cap, hours, new_code, public).await?).into_response())
}

pub async fn end_chat_share(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    commands::share::end_chat_share(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn remove_chat_guest(State(st): State<ApiState>, Path((id, guest)): Path<(String, String)>) -> ApiResult<Response> {
    Ok(Json(commands::share::remove_chat_guest(st.app.clone(), app_state(&st), id, guest).await?).into_response())
}

pub async fn chat_share_presence(State(st): State<ApiState>, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<StatusCode> {
    commands::share::chat_share_presence(st.app.clone(), app_state(&st), id, b.get("typing").and_then(Value::as_bool)).await?;
    Ok(NO_CONTENT)
}

pub async fn get_board_share(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::share::get_board_share(app_state(&st), id).await?).into_response())
}

pub async fn start_board_share(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<Response> {
    if agent.is_some() {
        agent_share_check(&st.db, &id, &b).await?;
    }
    let (cap, hours, public) = share_fields(&b)?;
    Ok(Json(commands::share::start_board_share(st.app.clone(), app_state(&st), id, cap, hours, public).await?).into_response())
}

pub async fn end_board_share(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    commands::share::end_board_share(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn set_chat_guest_access(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path((id, guest)): Path<(String, String)>, Json(b): Json<Value>) -> ApiResult<Response> {
    let can_edit = b.get("canEdit").and_then(Value::as_bool).ok_or_else(|| ApiError(crate::error::AppError::Invalid("canEdit: true or false".into())))?;
    if can_edit && agent.is_some() {
        return Err(invalid("nothing was changed: letting a guest draw and ask is the user's to do, in the Share dialog; you may make a guest view-only".into()));
    }
    Ok(Json(commands::share::set_chat_guest_access(st.app.clone(), app_state(&st), id, guest, can_edit).await?).into_response())
}

pub async fn board_share_cursor(State(st): State<ApiState>, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<StatusCode> {
    let f = |k: &str| num(&b, k).ok_or_else(|| ApiError(crate::error::AppError::Invalid(format!("{k}: a number"))));
    let pg = b.get("pg").and_then(Value::as_str).map(str::to_string);
    let sel = b.get("sel").and_then(|v| serde_json::from_value(v.clone()).ok());
    commands::share::board_share_cursor(st.app.clone(), app_state(&st), id, f("x")?, f("y")?, pg, sel).await?;
    Ok(NO_CONTENT)
}

pub async fn ask_host_agent(State(st): State<ApiState>, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<StatusCode> {
    let text = b.get("text").and_then(Value::as_str).unwrap_or_default().to_string();
    commands::share::ask_host_agent(app_state(&st), id, text).await?;
    Ok(StatusCode::ACCEPTED)
}

pub async fn get_host_agent(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::share::get_host_agent(app_state(&st), id).await?).into_response())
}

pub async fn join_board(State(st): State<ApiState>, Json(b): Json<Value>) -> ApiResult<Response> {
    let s = |k: &str| b.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    Ok(Json(commands::share::join_board(st.app.clone(), app_state(&st), s("link"), s("name")).await?).into_response())
}

pub async fn list_goals(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::goals::list_goals(app_state(&st)).await?).into_response())
}

fn agent_goal_check(body: &Value) -> Result<(), ApiError> {
    crate::api::credentials::known_fields(body, "the goal", crate::api::credentials::GOAL_FIELDS, &[])?;
    crate::api::credentials::goal_cap(body.get("capUsd").and_then(Value::as_f64))?;
    if body.get("sandboxed").and_then(Value::as_bool) == Some(false) {
        return Err(sandbox_refused("starting a goal outside the shell sandbox"));
    }
    Ok(())
}

pub async fn create_goal(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Json(body): Json<Value>) -> ApiResult<Response> {
    if agent.is_some() {
        agent_goal_check(&body)?;
    }
    let mut goal: crate::goals::GoalInput = serde_json::from_value(body).map_err(|e| ApiError(crate::error::AppError::Invalid(format!("not a goal: {e}"))))?;
    goal.from_agent = agent.map(|a| a.0);
    Ok(Json(commands::goals::create_goal(st.app.clone(), app_state(&st), goal).await?).into_response())
}

pub async fn list_goal_templates(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::goals::list_goal_templates(app_state(&st)).await?).into_response())
}

pub async fn create_goal_template(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok((StatusCode::CREATED, Json(commands::goals::create_goal_template(app_state(&st), body).await?)).into_response())
}

pub async fn update_goal_template(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    if agent.is_some() {
        crate::api::credentials::template_cap(&st.db, &id, &body).await?;
    }
    Ok(Json(commands::goals::update_goal_template(app_state(&st), id, body).await?).into_response())
}

pub async fn delete_goal_template(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    commands::goals::delete_goal_template(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn save_goal_template(State(st): State<ApiState>, Path(id): Path<String>, Json(b): Json<Value>) -> ApiResult<Response> {
    let name = b.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
    let keep = b.get("keepFolder").and_then(Value::as_bool);
    Ok((StatusCode::CREATED, Json(commands::goals::save_goal_template(app_state(&st), id, name, keep).await?)).into_response())
}

pub async fn estimate_goal(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(commands::goals::estimate_goal(app_state(&st), body).await?).into_response())
}

pub async fn goals_summary(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(commands::goals::goals_summary(app_state(&st), q.get("week").cloned()).await?).into_response())
}

pub async fn goal_summary(State(st): State<ApiState>, Path(id): Path<String>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(commands::goals::goal_summary(app_state(&st), id, q.get("week").cloned()).await?).into_response())
}

pub async fn get_goal(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::goals::get_goal(app_state(&st), id).await?).into_response())
}

pub async fn delete_goal(State(st): State<ApiState>, Path(id): Path<String>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<StatusCode> {
    commands::goals::delete_goal(st.app.clone(), id, Some(q.get("deleteBoard").is_some_and(|v| v == "true" || v == "1"))).await?;
    Ok(NO_CONTENT)
}

pub async fn goal_changes(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::goals::goal_changes(st.app.clone(), id).await?).into_response())
}

pub async fn apply_goal_changes(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let tree = typed(&body.map(|Json(b)| b).unwrap_or_default(), "tree", "the string GET /api/goals/:id/changes gave")?;
    Ok(Json(commands::goals::apply_goal_changes(st.app.clone(), id, tree).await?).into_response())
}

pub async fn goal_merge_preview(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::goals::goal_merge_preview(st.app.clone(), id).await?).into_response())
}

pub async fn merge_goal(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::goals::merge_goal(st.app.clone(), id).await?).into_response())
}

pub async fn pause_goal(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::goals::pause_goal(st.app.clone(), id).await?).into_response())
}

pub async fn resume_goal(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let cap = typed(&body.map(|Json(b)| b).unwrap_or_default(), "capUsd", "a number of dollars")?;
    if agent.is_some() {
        crate::api::credentials::goal_resumed(&st.db, &id, cap).await?;
    }
    Ok(Json(commands::goals::resume_goal(st.app.clone(), id, cap).await?).into_response())
}

pub async fn cancel_goal(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::goals::cancel_goal(st.app.clone(), id).await?).into_response())
}

pub async fn check_in_goal(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    commands::goals::check_in_goal(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn set_goal_items(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let items = body.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(Json(commands::goals::set_goal_items(st.app.clone(), id, items).await?).into_response())
}

pub async fn answer_goal_card(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let rating = body.get("rating").and_then(Value::as_i64);
    let ticked = body.get("ticked").and_then(Value::as_bool);
    let comment = body.get("comment").and_then(Value::as_str).map(str::to_string);
    let waiting = body.get("waiting").and_then(Value::as_bool);
    Ok(Json(commands::goals::answer_goal_card(st.app.clone(), id, rating, ticked, comment, waiting).await?).into_response())
}

pub async fn setup_new_project(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let list = |k: &str| -> Vec<String> {
        body.get(k)
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    let project = commands::projects::setup_new_project(
        st.app.clone(),
        app_state(&st),
        id,
        required(&body, "chatId")?,
        s(&body, "prompt").unwrap_or_default(),
        list("iconIds"),
        list("colors"),
    )
    .await?;
    Ok(Json(project).into_response())
}

pub async fn draw_project_icon(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let project = commands::projects::draw_project_icon(app_state(&st), id, s(&body, "chatId")).await?;
    Ok(Json(project).into_response())
}

pub async fn list_generated_icons(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::projects::list_generated_icons(app_state(&st)).await?).into_response())
}

pub async fn delete_generated_icon(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::projects::delete_generated_icon(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn list_study_tools() -> ApiResult<Response> {
    Ok(Json(commands::study::list_study_tools().await?).into_response())
}

pub async fn study_overview(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let sources = q.get("sources").and_then(|v| v.parse().ok());
    Ok(Json(commands::study::study_overview(app_state(&st), id, sources).await?).into_response())
}

pub async fn due_study_cards(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let limit = q.get("limit").and_then(|v| v.parse().ok());
    Ok(Json(commands::study::due_study_cards(app_state(&st), id, limit).await?).into_response())
}

pub async fn study_probe(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::study::study_probe(app_state(&st), id).await?).into_response())
}

pub async fn get_study_set(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::study::get_study_set(app_state(&st), id).await?).into_response())
}

pub async fn delete_study_set(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::study::delete_study_set(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn update_study_cheatsheet(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let title = body.get("title").and_then(Value::as_str).map(str::to_string);
    let text = body.get("body").and_then(Value::as_str).unwrap_or("").to_string();
    let base = body.get("base").and_then(Value::as_str).map(str::to_string);
    let sheet = commands::study::update_study_cheatsheet(st.app.clone(), app_state(&st), id, title, text, base).await?;
    Ok(Json(sheet).into_response())
}

pub async fn get_study_scratchpad(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::study::get_study_scratchpad(app_state(&st), id).await?).into_response())
}

pub async fn write_study_scratchpad(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let title = body.get("title").and_then(Value::as_str).map(str::to_string);
    let content = body.get("content").and_then(Value::as_str).unwrap_or("").to_string();
    let replace = body.get("replace").and_then(Value::as_bool);
    let pad =
        commands::study::write_study_scratchpad(st.app.clone(), app_state(&st), id, title, content, replace).await?;
    Ok(Json(pad).into_response())
}

pub async fn review_study_card(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let grade = serde_json::from_value(body.get("grade").cloned().unwrap_or(Value::Null)).map_err(|_| {
        ApiError(crate::error::AppError::Invalid("'grade' must be again, hard, good or easy".into()))
    })?;
    let card = commands::study::review_study_card(st.app.clone(), app_state(&st), id, grade).await?;
    Ok(Json(card).into_response())
}

pub async fn answer_study_question(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let chosen = body.get("chosenIndex").and_then(Value::as_i64).ok_or_else(|| {
        ApiError(crate::error::AppError::Invalid("'chosenIndex' is required".into()))
    })?;
    let out = commands::study::answer_study_question(st.app.clone(), app_state(&st), id, chosen).await?;
    Ok(Json(out).into_response())
}

pub async fn set_chat_rolling_context(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let tokens = body.get("tokens").and_then(Value::as_i64);
    commands::chats::set_chat_rolling_context(st.app.clone(), app_state(&st), id, tokens).await?;
    Ok(NO_CONTENT)
}

pub async fn list_context_pins(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let pins = commands::chats::list_context_pins(app_state(&st), id).await?;
    Ok(Json(pins).into_response())
}

pub async fn delete_context_pin(
    State(st): State<ApiState>,
    Path((id, pin_id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    commands::chats::delete_context_pin(app_state(&st), id, pin_id).await?;
    Ok(NO_CONTENT)
}

// ── Plan mode (0.12.0) ───────────────────────────────────────────────────────

pub async fn set_chat_plan_mode(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let on = b(&body, "on").unwrap_or(false);
    commands::plans::set_chat_plan_mode(app_state(&st), id, on).await?;
    Ok(NO_CONTENT)
}

pub async fn set_chat_plan_entry(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let entry = body.get("entry").and_then(Value::as_str).map(str::to_string);
    commands::plans::set_chat_plan_entry(app_state(&st), id, entry).await?;
    Ok(NO_CONTENT)
}

pub async fn list_plans(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let plans = commands::plans::list_plans(app_state(&st), id).await?;
    Ok(Json(plans.iter().map(|p| p.to_api()).collect::<Vec<_>>()).into_response())
}

pub async fn get_plan(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::plans::get_plan(app_state(&st), id).await?.to_api()).into_response())
}

pub async fn pending_plan(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let plan = commands::plans::pending_plan(app_state(&st), id).await?;
    Ok(Json(plan.map(|p| p.to_api())).into_response())
}

pub async fn approve_plan(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let steps = body
        .get("steps")
        .and_then(|v| v.as_array())
        .cloned();
    let edited = b(&body, "edited").unwrap_or(false);
    let plan = commands::plans::approve_plan(app_state(&st), id, steps, edited).await?;
    if b(&body, "run").unwrap_or(false) {
        start_plan_turn(&st, &plan, crate::plans::TURN_APPROVED);
    }
    Ok(Json(plan.to_api()).into_response())
}

pub async fn reject_plan(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::plans::reject_plan(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn discard_plan(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::plans::discard_plan(app_state(&st), id).await?.to_api()).into_response())
}

/// `run: true` sends the hidden turn the window sends, so one call does both.
fn start_plan_turn(st: &ApiState, plan: &crate::plans::Plan, text: &str) {
    let ctx = st.engine();
    let sink = crate::commands::messages::StreamSink::tauri(st.app.clone());
    let parts = vec![crate::commands::messages::InputPart::HiddenText { text: format!("[MultiZone] {text}") }];
    let chat_id = plan.chat_id.clone();
    tokio::spawn(crate::chat_lock::carry(async move {
        let _ = crate::commands::messages::run_send_entry(&ctx, &sink, &chat_id, parts, Default::default()).await;
    }));
}

pub async fn continue_plan(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> ApiResult<Response> {
    let plan = commands::plans::continue_plan(app_state(&st), id).await?;
    if body.and_then(|Json(b)| b.get("run").and_then(Value::as_bool)).unwrap_or(false) {
        start_plan_turn(&st, &plan, crate::plans::TURN_CONTINUE);
    }
    Ok(Json(plan.to_api()).into_response())
}

pub async fn skip_plan_step(
    State(st): State<ApiState>,
    Path((id, step_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    // Absent means skip; anything but a bool is refused, so {"skip": "no"} can't skip.
    let skip = match body.get("skip") {
        None => true,
        Some(v) => v.as_bool().ok_or_else(|| ApiError(crate::error::AppError::Invalid("skip must be true or false".into())))?,
    };
    Ok(Json(commands::plans::skip_plan_step(app_state(&st), id, step_id, skip).await?.to_api()).into_response())
}

pub async fn update_plan_steps(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let steps = body
        .get("steps")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let plan = commands::plans::update_plan_steps(app_state(&st), id, steps).await?;
    Ok(Json(plan.to_api()).into_response())
}

pub async fn request_plan_stop(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::plans::request_plan_stop(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn plan_tree(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let plans = commands::plans::plan_tree(app_state(&st), id).await?;
    Ok(Json(plans.iter().map(|p| p.to_api()).collect::<Vec<_>>()).into_response())
}

pub async fn chat_turn_state(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let state = commands::messages::resume::turn_state(&st.engine(), &id).await;
    Ok(Json(state).into_response())
}

pub async fn get_limit_resume(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::limit_resume::get_limit_resume(app_state(&st), id).await?).into_response())
}

pub async fn cancel_limit_resume(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    crate::limit_resume::cancel_limit_resume(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn run_limit_resume_now(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    crate::limit_resume::run_limit_resume_now(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn list_limit_resumes(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(crate::limit_resume::list_limit_resumes(app_state(&st)).await?).into_response())
}

/// The in-app help, optionally narrowed by `?q=` (agents read it through `app_read`).
pub async fn help_topics(axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(crate::help::search(q.get("q").map(String::as_str).unwrap_or(""))).into_response())
}

pub async fn plan_usage() -> ApiResult<Response> {
    Ok(Json(crate::limit_resume::plan_usage()).into_response())
}

pub async fn list_interrupted_runs(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::messages::resume::list_interrupted(&st.engine()).await).into_response())
}

pub async fn list_session_events(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let limit = q.get("limit").and_then(|v| v.parse::<i64>().ok());
    let events = commands::plans::list_session_events(app_state(&st), id, limit, q.get("kind").cloned()).await?;
    Ok(Json(events).into_response())
}

pub async fn set_chat_smart(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let smart = b(&body, "smart").unwrap_or(false);
    if smart && agent.is_some() {
        crate::api::credentials::chat_smart(&st.db, &id).await?;
    }
    commands::chats::set_chat_smart(app_state(&st), id, smart).await?;
    Ok(NO_CONTENT)
}

/// `{ "limit": 500000 }` sets this session's ceiling, `{ "limit": 0 }` runs it
/// unmetered, and `{}` — or a null — hands it back to the global default.
pub async fn set_chat_spend_limit(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let limit = typed::<u64>(&body, "limit", "a whole number of tokens (0: no limit), or null for the default")?.map(|n| n.min(i64::MAX as u64) as i64);
    if agent.is_some() {
        crate::api::credentials::chat_limit(&st.db, &id, limit).await?;
    }
    commands::messages::set_chat_spend_limit(app_state(&st), id, limit).await?;
    Ok(NO_CONTENT)
}

pub async fn set_chat_project(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    if agent.is_some() {
        crate::api::credentials::chat_moved(&st.db, &id, s(&body, "projectId").as_deref()).await?;
    }
    commands::chats::set_chat_project(st.app.clone(), app_state(&st), id, s(&body, "projectId")).await?;
    Ok(NO_CONTENT)
}

pub async fn set_chat_project_context(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let enabled = b(&body, "enabled").unwrap_or(false);
    commands::chats::set_chat_project_context(app_state(&st), id, enabled).await?;
    Ok(NO_CONTENT)
}

pub async fn set_chat_knowledge(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let enabled = b(&body, "enabled").unwrap_or(false);
    commands::knowledge::set_chat_knowledge(app_state(&st), id, enabled).await?;
    Ok(NO_CONTENT)
}

pub async fn chat_tags(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::chats::get_chat_tags(app_state(&st), id).await?).into_response())
}

pub async fn add_chat_tag(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    commands::chats::add_chat_tag(app_state(&st), id, required(&body, "tagId")?).await?;
    Ok(NO_CONTENT)
}

pub async fn remove_chat_tag(
    State(st): State<ApiState>,
    Path((id, tag_id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    commands::chats::remove_chat_tag(app_state(&st), id, tag_id).await?;
    Ok(NO_CONTENT)
}

pub async fn set_chat_tag_context(
    State(st): State<ApiState>,
    Path((id, tag_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let enabled = b(&body, "enabled").unwrap_or(false);
    commands::chats::set_chat_tag_context(app_state(&st), id, tag_id, enabled).await?;
    Ok(NO_CONTENT)
}

pub async fn set_chat_models(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    if agent.is_some() {
        crate::api::credentials::chat_models(&st.db, &id).await?;
    }
    let models: Vec<commands::chats::ModelRef> = serde_json::from_value(body["models"].clone())
        .map_err(|_| ApiError(crate::error::AppError::Invalid("send {models: [{providerId, model}, …]}".into())))?;
    Ok(Json(commands::chats::set_models(&st.db, &id, models).await?).into_response())
}

pub async fn set_perspective_mode(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    commands::chats::set_chat_perspective_mode(app_state(&st), id, s(&body, "mode")).await?;
    Ok(NO_CONTENT)
}

pub async fn list_subagents(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::chats::get_chat_subagents(app_state(&st), id).await?).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubagentsBody {
    zone_ids: Vec<String>,
}

pub async fn set_subagents(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<SubagentsBody>,
) -> ApiResult<StatusCode> {
    commands::chats::set_chat_subagents(app_state(&st), id, body.zone_ids).await?;
    Ok(NO_CONTENT)
}

pub async fn subchat_tree(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::chats::get_subchat_tree(app_state(&st), id).await?).into_response())
}

pub async fn branch_chat(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    if let Some(axum::Extension(agent)) = &agent {
        let with_branches = commands::chats::ForkScope::parse(s(&body, "scope").as_deref()).carries_children();
        crate::api::credentials::chat_branched(&st.db, agent, &id, with_branches).await?;
    }
    let chat = commands::chats::branch_chat(
        app_state(&st),
        id,
        required(&body, "messageId")?,
        b(&body, "solo"),
        s(&body, "zoneId"),
        s(&body, "scope"),
        b(&body, "standalone"),
    )
    .await?;
    Ok(Json(chat).into_response())
}

pub async fn delete_messages_from(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    commands::chats::delete_messages_from(app_state(&st), id, required(&body, "messageId")?)
        .await?;
    Ok(NO_CONTENT)
}

pub async fn delete_participant_messages(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    commands::chats::delete_participant_messages(app_state(&st), id, s(&body, "zoneId")).await?;
    Ok(NO_CONTENT)
}

pub async fn update_message(
    State(st): State<ApiState>,
    Path((id, message_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let msg = commands::messages::update_message(
        app_state(&st),
        id,
        message_id,
        required(&body, "text")?,
    )
    .await?;
    Ok(Json(msg).into_response())
}

pub async fn respond_approval(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let hunks = body
        .get("hunks")
        .and_then(|h| h.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_u64().map(|n| n as usize)).collect());
    // A script answering before the turn asks used to get a 204 for an
    // answer that went nowhere; it is told, so it can wait and try again.
    let zone = s(&body, "zoneId");
    if !commands::messages::answer_approval(&st.tool_approvals, &id, zone.as_deref(), b(&body, "approved").unwrap_or(false), hunks, body.get("requestedAt").and_then(Value::as_i64)).await {
        return Err(crate::error::AppError::NotFound(
            "no tool call is waiting for approval in this chat: it hasn't been asked yet, \
             or was already answered or expired (GET /api/approvals lists what is waiting)"
                .into(),
        )
        .into());
    }
    Ok(NO_CONTENT)
}

pub async fn queue_message(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    // "steer" reaches the model at the running turn's next step; "next" waits
    // for the turn to finish and starts a fresh one. The composer's two modes.
    let mode = match s(&body, "mode").as_deref() {
        Some("next") => commands::pending::Mode::Next,
        _ => commands::pending::Mode::Steer,
    };
    let out = commands::pending::queue_chat_message(
        st.app.clone(),
        app_state(&st),
        id,
        s(&body, "id"),
        required(&body, "text")?,
        body.get("hidden").and_then(|v| serde_json::from_value(v.clone()).ok()),
        mode,
        s(&body, "zoneId"),
        s(&body, "model"),
    )
    .await?;
    Ok(Json(out).into_response())
}

pub async fn cancel_queued(
    State(st): State<ApiState>,
    Path((chat_id, message_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let removed = commands::pending::discard_pending_message(st.app.clone(), app_state(&st), chat_id, message_id).await?;
    Ok(Json(json!({ "removed": removed })).into_response())
}

pub async fn list_pending(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::pending::list_pending_messages(app_state(&st), id).await?).into_response())
}

pub async fn send_pending(State(st): State<ApiState>, Path((id, pid)): Path<(String, String)>) -> ApiResult<Response> {
    commands::pending::send_pending_message(st.app.clone(), app_state(&st), id, pid).await?;
    Ok(NO_CONTENT.into_response())
}

pub async fn discard_pending(State(st): State<ApiState>, Path((id, pid)): Path<(String, String)>) -> ApiResult<Response> {
    let removed = commands::pending::discard_pending_message(st.app.clone(), app_state(&st), id, pid).await?;
    Ok(Json(json!({ "removed": removed })).into_response())
}

// ── Terminals (0.17.9) ───────────────────────────────────────────────────────

pub async fn list_terminals(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let out = commands::terminals::list_terminals(app_state(&st), id).await?;
    Ok(Json(out).into_response())
}

pub async fn start_terminal(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let out = commands::terminals::start_terminal(
        app_state(&st),
        id,
        s(&body, "command"),
        s(&body, "shell"),
        s(&body, "cwd"),
        s(&body, "name"),
    )
    .await?;
    Ok(Json(out).into_response())
}

pub async fn read_terminal(
    State(st): State<ApiState>,
    Path((chat_id, terminal_id)): Path<(String, String)>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let cursor = q.get("cursor").and_then(|v| v.parse::<u64>().ok());
    let timeout_ms = q.get("timeoutMs").and_then(|v| v.parse::<u64>().ok());
    let out =
        commands::terminals::read_terminal(app_state(&st), chat_id, terminal_id, cursor, timeout_ms)
            .await?;
    Ok(Json(out).into_response())
}

pub async fn write_terminal(
    State(st): State<ApiState>,
    Path((chat_id, terminal_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    commands::terminals::write_terminal(
        app_state(&st),
        chat_id,
        terminal_id,
        required(&body, "input")?,
        b(&body, "submit"),
    )
    .await?;
    Ok(NO_CONTENT)
}

pub async fn stop_terminal(
    State(st): State<ApiState>,
    Path((chat_id, terminal_id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    commands::terminals::stop_terminal(app_state(&st), chat_id, terminal_id).await?;
    Ok(NO_CONTENT)
}

// ── The agent's browser (docs/BROWSER.md) ────────────────────────────────────

pub async fn browser_view(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let image = q.get("image").map(|v| v != "false");
    if agent.is_some() && crate::browser::is_taken(&id).await {
        return Err(ApiError(crate::error::AppError::Invalid("the user has the controls of this browser, so what it shows is theirs; a browser_* step waits until they hand back".into())));
    }
    Ok(Json(commands::browser::browser_view(app_state(&st), id, image).await?).into_response())
}

pub async fn browser_steps(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::browser::browser_steps(app_state(&st), id).await?).into_response())
}

pub async fn browser_shot(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let image = commands::browser::browser_shot(app_state(&st), id).await?;
    Ok(Json(json!({ "image": image })).into_response())
}

pub async fn browser_take_over(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<StatusCode> {
    let on = b(&body, "on").ok_or_else(|| ApiError(crate::error::AppError::Invalid("`on` (true or false) is required".into())))?;
    commands::browser::browser_take_over(app_state(&st), id, on).await?;
    Ok(NO_CONTENT)
}

pub async fn browser_window(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let on = b(&body, "on").ok_or_else(|| ApiError(crate::error::AppError::Invalid("`on` (true or false) is required".into())))?;
    Ok(Json(commands::browser::browser_window(app_state(&st), id, on).await?).into_response())
}

pub async fn browser_input(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<StatusCode> {
    let input = body.get("input").cloned().ok_or_else(|| ApiError(crate::error::AppError::Invalid("`input` is required".into())))?;
    commands::browser::browser_input(app_state(&st), id, input).await?;
    Ok(NO_CONTENT)
}

pub async fn browser_close(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::browser::browser_close(app_state(&st), id).await?).into_response())
}

pub async fn browser_profiles(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::browser::browser_profiles(app_state(&st)).await?).into_response())
}

pub async fn browser_wipe_profile(Path(zone_id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::browser::browser_wipe_profile(zone_id).await?).into_response())
}

pub async fn chat_working_dir(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    let dir = commands::workspace::chat_working_dir(app_state(&st), id).await?;
    Ok(Json(json!({ "directory": dir })).into_response())
}

pub async fn list_chat_paths(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::workspace::list_chat_paths(app_state(&st), id).await?).into_response())
}

pub async fn grant_chat_path(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let path = required(&body, "path")?;
    let out = commands::workspace::grant_chat_path(st.app.clone(), app_state(&st), id, path, s(&body, "source"))
        .await?;
    Ok(Json(out).into_response())
}

pub async fn revoke_chat_path(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let path = required(&body, "path")?;
    let removed = commands::workspace::revoke_chat_path(st.app.clone(), app_state(&st), id, path).await?;
    Ok(Json(json!({ "removed": removed })).into_response())
}

pub async fn stat_path(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let path = q.get("path").cloned().unwrap_or_default();
    agent_place_check(&st.db, &agent, &path).await?;
    Ok(Json(commands::workspace::stat_path(path).await?).into_response())
}

pub async fn path_context(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let path = q.get("path").cloned().unwrap_or_default();
    agent_place_check(&st.db, &agent, &path).await?;
    Ok(Json(commands::workspace::path_context(app_state(&st), path).await?).into_response())
}

/// An agent asks about files only where a chat or project already has them, as `reveal_path` does.
async fn agent_place_check(db: &sqlx::SqlitePool, agent: &Option<axum::Extension<crate::api::FromAgent>>, path: &str) -> Result<(), ApiError> {
    if agent.is_none() {
        return Ok(());
    }
    let p = crate::own_data::real(std::path::Path::new(&crate::grants::clean_input(path)));
    if !crate::tools::outputs::within(&p) && crate::grants::within_known_roots(db, &crate::grants::strip_verbatim(&p)).await? {
        return Ok(());
    }
    Err(ApiError(crate::error::AppError::Invalid(format!("{path} is outside every folder a chat was given and every project; for the chat's own folder use the `read`, `glob` and `grep` tools"))))
}

pub async fn list_dir(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let path = q.get("path").cloned().unwrap_or_default();
    agent_place_check(&st.db, &agent, &path).await?;
    Ok(Json(commands::workspace::list_dir(path).await?).into_response())
}

#[derive(Deserialize)]
pub struct WatchBody {
    id: String,
    root: Option<String>,
}

pub async fn watch_dir(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<WatchBody>,
) -> ApiResult<Response> {
    if let Some(root) = &body.root {
        agent_place_check(&st.db, &agent, root).await?;
    }
    commands::workspace::watch_dir(st.app.clone(), body.id, body.root)?;
    Ok(Json(serde_json::Value::Null).into_response())
}

pub async fn home_chats(
    State(st): State<ApiState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let limit = q.get("limit").and_then(|l| l.parse().ok());
    Ok(Json(commands::chats::home_chats(app_state(&st), limit).await?).into_response())
}

pub async fn recent_folders(
    State(st): State<ApiState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let limit = q.get("limit").and_then(|l| l.parse().ok());
    Ok(Json(commands::workspace::recent_folders(app_state(&st), limit).await?).into_response())
}

pub async fn read_workspace_file(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let path = q.get("path").cloned().unwrap_or_default();
    agent_place_check(&st.db, &agent, &path).await?;
    if q.get("as").is_some_and(|a| a == "data") {
        return Ok(Json(commands::workspace::read_file_data(&path).await?).into_response());
    }
    Ok(Json(commands::workspace::read_workspace_file(path).await?).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteFileBody {
    path: String,
    content: String,
    #[serde(default)]
    modified_ms: Option<u64>,
    #[serde(default)]
    encoding: Option<String>,
}

pub async fn write_workspace_file(Json(body): Json<WriteFileBody>) -> ApiResult<Response> {
    Ok(Json(commands::workspace::write_workspace_file(body.path, body.content, body.modified_ms).await?).into_response())
}

pub async fn create_workspace_file(State(st): State<ApiState>, Json(body): Json<WriteFileBody>) -> ApiResult<Response> {
    Ok(Json(commands::workspace::create_workspace_file(app_state(&st), body.path, body.content, body.encoding).await?).into_response())
}

pub async fn fix_diagram(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let fixed = commands::diagram::fix_diagram(
        app_state(&st),
        id,
        s(&body, "messageId"),
        s(&body, "toolCallId"),
        required(&body, "source")?,
        s(&body, "error").unwrap_or_default(),
    )
    .await?;
    Ok(Json(fixed).into_response())
}

pub async fn chat_usage(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::usage::session_context_usage(app_state(&st), id).await?).into_response())
}

// ── Reversible work ──────────────────────────────────────────────────────────

pub async fn list_checkpoints(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::checkpoints::list_checkpoints(app_state(&st), id).await?).into_response())
}

pub async fn list_turn_changes(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::checkpoints::list_turn_changes(app_state(&st), id).await?).into_response())
}

pub async fn turn_change_diff(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    Ok(Json(commands::checkpoints::turn_change_diff(app_state(&st), id, get("turnId"), get("path")).await?)
        .into_response())
}

pub async fn checkpoints_since(
    State(st): State<ApiState>,
    Path((id, message_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    Ok(Json(
        commands::checkpoints::checkpoints_since_message(app_state(&st), id, message_id).await?,
    )
    .into_response())
}

pub async fn restore_to_message(
    State(st): State<ApiState>,
    Path((id, message_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    Ok(Json(
        commands::checkpoints::restore_to_message(
            app_state(&st),
            id,
            message_id,
            b(&body, "force"),
        )
        .await?,
    )
    .into_response())
}

pub async fn rewind_to_message(
    State(st): State<ApiState>,
    Path((id, message_id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    Ok(Json(
        commands::checkpoints::rewind_to_message(app_state(&st), id, message_id, b(&body, "force"))
            .await?,
    )
    .into_response())
}

pub async fn rewind_forward(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    Ok(Json(commands::checkpoints::rewind_forward(app_state(&st), id, b(&body, "force")).await?)
        .into_response())
}

pub async fn rewind_status(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::checkpoints::rewind_status(app_state(&st), id).await?).into_response())
}

pub async fn restore_checkpoint(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let paths = body.get("paths").and_then(|p| p.as_array()).map(|a| {
        a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect::<Vec<_>>()
    });
    Ok(Json(
        commands::checkpoints::restore_checkpoint(app_state(&st), id, paths, b(&body, "force"))
            .await?,
    )
    .into_response())
}

pub async fn checkpoint_usage(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::checkpoints::checkpoint_usage(app_state(&st)).await?).into_response())
}

pub async fn prune_checkpoints(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::checkpoints::prune_checkpoints(app_state(&st)).await?).into_response())
}

pub async fn chats_with_staged(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::review::chats_with_staged_edits(app_state(&st)).await?).into_response())
}

pub async fn list_staged(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::review::list_staged_edits(app_state(&st), id).await?).into_response())
}

pub async fn apply_all_staged(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    Ok(Json(
        commands::review::apply_all_staged_edits(app_state(&st), id, b(&body, "force")).await?,
    )
    .into_response())
}

pub async fn discard_all_staged(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::review::discard_all_staged_edits(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn apply_staged(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let hunks = body
        .get("hunks")
        .and_then(|h| h.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_u64().map(|n| n as usize)).collect());
    Ok(Json(
        commands::review::apply_staged_edit(app_state(&st), id, hunks, b(&body, "force")).await?,
    )
    .into_response())
}

pub async fn discard_staged(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::review::discard_staged_edit(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

// ── Team board (0.23.3) ──────────────────────────────────────────────────────

/// A 404 for a chat that isn't there: the board would read as an empty team,
/// and a note would be "posted" where nobody can ever see it.
async fn team_chat(db: &sqlx::SqlitePool, id: &str) -> ApiResult<()> {
    let found: Option<String> = sqlx::query_scalar("SELECT id FROM chats WHERE id = ?1")
        .bind(id)
        .fetch_optional(db)
        .await
        .map_err(|e| super::ApiError(e.into()))?;
    found.map(|_| ()).ok_or_else(|| super::ApiError(crate::error::AppError::NotFound(format!("chat {id}"))))
}

/// What `team_status` shows the agents, for an outside agent or a test.
pub async fn team_board(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    team_chat(&st.db, &id).await?;
    Ok(Json(crate::tools::teamwork::status_value(&st.db, &id).await?).into_response())
}

/// `post_note`, from outside: the note is posted as the chat.
pub async fn post_team_note(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    team_chat(&st.db, &id).await?;
    let out: Value = serde_json::from_str(&crate::tools::teamwork::note(&body, &st.db, &id, None).await?)
        .unwrap_or(Value::Null);
    if let Some(e) = out.get("error").and_then(Value::as_str) {
        return Err(super::ApiError(crate::error::AppError::Invalid(e.to_string())));
    }
    Ok(Json(out).into_response())
}

// ── Skills, memory, MCP ──────────────────────────────────────────────────────

pub async fn list_skills(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::skills::list_skills(app_state(&st)).await?).into_response())
}

pub async fn list_skill_commands(
    State(st): State<ApiState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let chat_id = q.get("chatId").cloned();
    let project_id = q.get("projectId").cloned();
    Ok(Json(commands::skills::list_skill_commands(app_state(&st), chat_id, project_id).await?).into_response())
}

pub async fn invoke_skill(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let name = body.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let chat_id = body.get("chatId").and_then(Value::as_str).map(String::from);
    Ok(Json(commands::skills::invoke_skill(app_state(&st), name, chat_id).await?).into_response())
}

pub async fn upsert_skill(
    State(st): State<ApiState>,
    Json(body): Json<commands::skills::SkillInput>,
) -> ApiResult<Response> {
    Ok(Json(commands::skills::upsert_skill(app_state(&st), body).await?).into_response())
}

pub async fn delete_skill(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::skills::delete_skill(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn set_skill_enabled(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    let enabled = b(&body, "enabled").unwrap_or(false);
    commands::skills::set_skill_enabled(app_state(&st), id, enabled).await?;
    Ok(NO_CONTENT)
}

pub async fn list_skill_packs(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::skills::list_skill_packs(app_state(&st)).await?).into_response())
}

pub async fn skill_packs_root() -> ApiResult<Response> {
    Ok(Json(json!({ "root": commands::skills::skill_packs_root().await? })).into_response())
}

#[derive(Deserialize)]
pub struct MemoryListQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    tree: Option<String>,
}

pub async fn list_memories(
    State(st): State<ApiState>,
    Query(q): Query<MemoryListQuery>,
) -> ApiResult<Response> {
    if q.tree.as_deref().is_some_and(|t| matches!(t, "1" | "true")) {
        return Ok(Json(commands::memory::memory_tree(&app_state(&st).db).await?).into_response());
    }
    Ok(Json(commands::memory::list_memories(app_state(&st), Some(q.q)).await?).into_response())
}

#[derive(Deserialize)]
pub struct MemoryCountQuery {
    scope: Option<String>,
}

pub async fn count_memories(State(st): State<ApiState>, Query(q): Query<MemoryCountQuery>) -> ApiResult<Response> {
    Ok(Json(commands::memory::count_memories(app_state(&st), q.scope).await?).into_response())
}

pub async fn pin_memory(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let pinned = b(&body, "pinned").unwrap_or(true);
    let m = commands::memory::pin_memory(app_state(&st), id, pinned).await?;
    memories_changed(&st);
    Ok(Json(m).into_response())
}

pub async fn move_memory(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let scope = required(&body, "scope")?;
    let m = commands::memory::move_memory(app_state(&st), id, scope, s(&body, "scopeId"), s(&body, "parentId")).await?;
    memories_changed(&st);
    Ok(Json(m).into_response())
}

pub async fn file_memories(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let ids: Vec<String> = body
        .get("ids")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if ids.is_empty() {
        return Err(crate::error::AppError::Invalid("ids must list at least one memory".into()).into());
    }
    let parent = s(&body, "parentId");
    let filed = commands::memory::file_memories(&app_state(&st).db, &ids, parent.as_deref()).await?;
    memories_changed(&st);
    Ok(Json(filed).into_response())
}

pub async fn memory_map(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::memory::memory_map(&app_state(&st).db, &id).await?).into_response())
}

pub async fn recall_memories(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Response> {
    Ok(Json(commands::memory::recall_memories(app_state(&st), id, Some(q.q)).await?).into_response())
}

pub async fn upsert_memory(
    State(st): State<ApiState>,
    Json(body): Json<commands::memory::MemoryInput>,
) -> ApiResult<Response> {
    let m = commands::memory::upsert_memory(app_state(&st), body).await?;
    memories_changed(&st);
    Ok(Json(m).into_response())
}

/// An open Memory manager reloads on this; it used to hear only the model's
/// own saves, so a memory written, moved or deleted over the API stayed out
/// of view until Settings was reopened.
fn memories_changed(st: &ApiState) {
    let _ = st.app.emit("memory-updated", json!({ "chatId": "" }));
}

pub async fn delete_memory(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::memory::delete_memory(app_state(&st), id).await?;
    memories_changed(&st);
    Ok(NO_CONTENT)
}

pub async fn list_mcp_servers(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::mcp::list_mcp_servers(app_state(&st)).await?).into_response())
}

pub async fn upsert_mcp_server(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(mut body): Json<commands::mcp::McpServerInput>,
) -> ApiResult<Response> {
    if agent.is_some() {
        crate::api::credentials::mcp_input(&st.db, &mut body).await?;
    }
    body.name = named(&body.name, "an MCP server")?;
    Ok(Json(commands::mcp::upsert_mcp_server(st.app.clone(), app_state(&st), body).await?).into_response())
}

pub async fn delete_mcp_server(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::mcp::delete_mcp_server(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn connect_mcp_server(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::mcp::connect_mcp_server(app_state(&st), id).await?).into_response())
}

pub async fn list_mcp_resources(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::mcp::list_mcp_resources(app_state(&st), id).await?).into_response())
}

pub async fn read_mcp_resource(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let text = commands::mcp::read_mcp_resource(app_state(&st), id, required(&body, "uri")?).await?;
    Ok(Json(serde_json::json!({ "text": text })).into_response())
}

pub async fn list_mcp_prompts(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::mcp::list_mcp_prompts(app_state(&st), id).await?).into_response())
}

pub async fn get_mcp_prompt(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let text = commands::mcp::get_mcp_prompt(
        app_state(&st),
        id,
        required(&body, "name")?,
        body.get("arguments").cloned(),
    )
    .await?;
    Ok(Json(serde_json::json!({ "text": text })).into_response())
}

/// A command's approval is the user's yes: refused to app_control here as well as in its path rules.
fn agent_approval_refused() -> ApiError {
    ApiError(crate::error::AppError::Invalid(
        "an MCP server's command runs on the user's computer, so only they approve it, in Settings → MCP".into(),
    ))
}

pub async fn approve_mcp_server(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    body: Option<Json<Value>>,
) -> ApiResult<Response> {
    if agent.is_some() {
        return Err(agent_approval_refused());
    }
    let fingerprint = body.and_then(|Json(b)| b.get("fingerprint").and_then(Value::as_str).map(str::to_string));
    Ok(Json(commands::mcp::approve_mcp_server(st.app.clone(), app_state(&st), id, fingerprint).await?).into_response())
}

pub async fn approve_mcp_servers(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    if agent.is_some() {
        return Err(agent_approval_refused());
    }
    let fingerprints: std::collections::HashMap<String, String> = body
        .get("fingerprints")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or_else(|| ApiError(crate::error::AppError::Invalid("fingerprints must be an object of server id → fingerprint".into())))?;
    Ok(Json(commands::mcp::approve_mcp_servers(st.app.clone(), app_state(&st), fingerprints).await?).into_response())
}

pub async fn revoke_mcp_server(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::mcp::revoke_mcp_server(app_state(&st), id).await?).into_response())
}

/// A field that may be left out or null; anything but a string is refused.
fn optional_text(body: Option<&Value>, key: &str) -> Result<Option<String>, ApiError> {
    match body.and_then(|b| b.get(key)) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(ApiError(crate::error::AppError::Invalid(format!("`{key}` takes a string")))),
    }
}

pub async fn keep_mcp_tools(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    body: Option<Json<Value>>,
) -> ApiResult<Response> {
    if agent.is_some() {
        return Err(agent_rules_refused("Agreeing to what a tool says now"));
    }
    // A wrong kind must not read as "left out": that agrees to every tool.
    let given = |k| optional_text(body.as_ref().map(|Json(b)| b), k);
    Ok(Json(commands::mcp::keep_mcp_tools(app_state(&st), id, given("fingerprint")?, given("tool")?).await?).into_response())
}

pub async fn disconnect_mcp_server(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::mcp::disconnect_mcp_server(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn set_mcp_tool_danger(
    State(st): State<ApiState>,
    Path(tool_id): Path<String>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    if agent.is_some() {
        return Err(agent_rules_refused("A tool's danger level and the prompts it brings"));
    }
    // A missing or misspelt level used to land as "moderate" with a 204.
    let level = body
        .get("dangerLevel")
        .and_then(|v| v.as_i64())
        .filter(|l| (0..=2).contains(l))
        .ok_or_else(|| ApiError(crate::error::AppError::Invalid("dangerLevel must be 0 (safe), 1 (moderate) or 2 (dangerous)".into())))?;
    commands::mcp::set_mcp_tool_danger(app_state(&st), tool_id, level).await?;
    Ok(NO_CONTENT)
}

// ── Connectors (0.11.2) ──────────────────────────────────────────────────────

pub async fn diagnose_mcp_server(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::connectors::diagnose_mcp_server(app_state(&st), id).await?).into_response())
}

pub async fn list_connectors(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::connectors::list_connectors(app_state(&st)).await?).into_response())
}

pub async fn install_connector(
    State(st): State<ApiState>,
    Json(body): Json<commands::connectors::InstallConnectorInput>,
) -> ApiResult<Response> {
    Ok(Json(commands::connectors::install_connector(st.app.clone(), app_state(&st), body).await?).into_response())
}

pub async fn import_connectors(
    State(st): State<ApiState>,
    Json(body): Json<commands::connectors::ImportConnectorsInput>,
) -> ApiResult<Response> {
    Ok(Json(commands::connectors::import_connectors(app_state(&st), body).await?).into_response())
}

pub async fn delete_connector(
    State(st): State<ApiState>,
    Path(entry_id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::connectors::delete_connector(app_state(&st), entry_id).await?;
    Ok(NO_CONTENT)
}

// ── Knowledge ────────────────────────────────────────────────────────────────

pub async fn global_kb(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::knowledge::get_global_kb(app_state(&st)).await?).into_response())
}

pub async fn set_global_kb_config(
    State(st): State<ApiState>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    Ok(Json(
        commands::knowledge::set_global_kb_config(
            app_state(&st),
            s(&body, "providerId"),
            s(&body, "embeddingModel"),
        )
        .await?,
    )
    .into_response())
}

pub async fn index_global_kb(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::knowledge::index_global_knowledge(app_state(&st)).await?).into_response())
}

pub async fn global_kb_documents(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::knowledge::list_global_kb_documents(app_state(&st)).await?).into_response())
}

pub async fn clear_global_kb(State(st): State<ApiState>) -> ApiResult<StatusCode> {
    commands::knowledge::clear_global_knowledge(app_state(&st)).await?;
    Ok(NO_CONTENT)
}

pub async fn remove_kb_document(
    State(st): State<ApiState>,
    Path(document_id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::knowledge::remove_knowledge_document(app_state(&st), document_id).await?;
    Ok(NO_CONTENT)
}

pub async fn project_kb_status(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::knowledge::get_knowledge_status(app_state(&st), id).await?).into_response())
}

pub async fn set_project_kb_config(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    Ok(Json(
        commands::knowledge::set_project_kb_config(
            app_state(&st),
            id,
            s(&body, "providerId"),
            s(&body, "embeddingModel"),
        )
        .await?,
    )
    .into_response())
}

pub async fn add_project_url(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let url = s(&body, "url").ok_or_else(|| ApiError(crate::error::AppError::Invalid("url is required".into())))?;
    let name = commands::projects::add_project_url(st.app.clone(), app_state(&st), id, url).await?;
    Ok(Json(serde_json::json!({ "name": name })).into_response())
}

pub async fn list_project_sources(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(crate::project_setup::list_sources(&app_state(&st).db, &id).await?).into_response())
}

pub async fn add_project_sources_api(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    use base64::Engine;
    let bad = |m: String| ApiError(crate::error::AppError::Invalid(m));
    let mut uploads = Vec::new();
    for f in body.get("files").and_then(|v| v.as_array()).into_iter().flatten() {
        let name = s(f, "name").ok_or_else(|| bad("each file needs a name".into()))?;
        let bytes = match (s(f, "text"), s(f, "base64")) {
            (Some(t), None) => t.into_bytes(),
            (None, Some(b)) => base64::engine::general_purpose::STANDARD
                .decode(b.trim())
                .map_err(|e| bad(format!("{name}: base64 is not valid ({e})")))?,
            _ => return Err(bad(format!("{name}: send either text or base64"))),
        };
        uploads.push(crate::project_setup::SourceUpload { name, bytes });
    }
    let paths: Vec<String> = body
        .get("paths")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    if uploads.is_empty() && paths.is_empty() {
        return Err(bad("send `files` ([{name, text|base64}]) or `paths`".into()));
    }
    if let Some(m) = missing_source_path(&paths) {
        return Err(bad(m));
    }
    let state = app_state(&st);
    let mut names = Vec::new();
    if !uploads.is_empty() {
        names = crate::project_setup::add_uploaded_sources(&state.db, &state.http, &st.app, &id, uploads).await?;
    }
    let mut added = names.len();
    if !paths.is_empty() {
        added += crate::project_setup::add_sources(&state.db, &state.http, &st.app, &id, &paths).await?;
    }
    Ok(Json(json!({ "added": added, "names": names })).into_response())
}

/// A `paths` entry that is not an absolute path to a file on this machine: the copy would skip it
/// silently and answer `added: 0`, so the caller is told which one instead.
fn missing_source_path(paths: &[String]) -> Option<String> {
    paths.iter().find(|p| !std::path::Path::new(p).is_absolute() || !std::path::Path::new(p).is_file()).map(|p| {
        format!("`{p}` is not an absolute path to a file on this machine, so nothing was added")
    })
}

pub async fn remove_project_source(
    State(st): State<ApiState>,
    Path((id, document_id)): Path<(String, String)>,
) -> ApiResult<Response> {
    let deleted = crate::project_setup::remove_source(&app_state(&st).db, &id, &document_id).await?;
    Ok(Json(json!({ "fileDeleted": deleted })).into_response())
}

pub async fn index_project_kb(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::knowledge::index_project_knowledge(app_state(&st), id).await?)
        .into_response())
}

pub async fn set_project_kb_default(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    Ok(Json(
        commands::knowledge::set_project_kb_default(app_state(&st), id, b(&body, "enabled"))
            .await?,
    )
    .into_response())
}

pub async fn project_kb_documents(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<Response> {
    Ok(Json(commands::knowledge::list_knowledge_documents(app_state(&st), id).await?)
        .into_response())
}

pub async fn clear_project_kb(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::knowledge::clear_project_knowledge(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

// ── Tools, usage, settings, storage ──────────────────────────────────────────

pub async fn list_tools(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::messages::list_tool_functions(app_state(&st)).await?).into_response())
}

pub async fn list_tool_presets() -> ApiResult<Response> {
    Ok(Json(commands::messages::list_tool_presets().await?).into_response())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstRequestBody {
    chat_id: Option<String>,
    zone_id: Option<String>,
    draft: Option<commands::zones::ZoneInput>,
}

pub async fn first_request(
    State(st): State<ApiState>,
    Json(b): Json<FirstRequestBody>,
) -> ApiResult<Response> {
    let out = commands::messages::first_request(app_state(&st), b.chat_id, b.zone_id, b.draft).await?;
    Ok(Json(out).into_response())
}

pub async fn get_layout(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(commands::layout::get_layout(st.app.clone(), q.get("window").cloned()).await?).into_response())
}

fn window_arg(body: &Value) -> Option<String> {
    body.get("window").and_then(Value::as_str).map(str::to_string)
}

pub async fn set_layout(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let layout = body.get("layout").cloned().unwrap_or(Value::Null);
    commands::layout::set_layout(st.app.clone(), layout, window_arg(&body)).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn get_window(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::window::get_window(st.app.clone()).await?).into_response())
}

pub async fn set_window(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(commands::window::set_window(st.app.clone(), body).await?).into_response())
}

pub async fn show_tab(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let tab = body.get("tab").and_then(Value::as_str).unwrap_or("").to_string();
    let show = body.get("show").and_then(Value::as_str).map(str::to_string);
    // A wrong or deleted chat id would open a tab with nothing behind it.
    if let Some(id) = tab.strip_prefix("chat:").filter(|_| !matches!(show.as_deref(), Some("close" | "restore"))) {
        let there: Option<i64> = sqlx::query_scalar("SELECT 1 FROM chats WHERE id = ?1 AND deleting_at IS NULL").bind(id).fetch_optional(&st.db).await.map_err(crate::error::AppError::from)?;
        there.ok_or_else(|| crate::error::AppError::NotFound(format!("chat {id}")))?;
    }
    commands::layout::show_tab(st.app.clone(), tab, show, window_arg(&body)).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn open_window(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let tabs: Vec<String> = serde_json::from_value(body.get("tabs").cloned().unwrap_or(Value::Null))
        .map_err(|_| ApiError(crate::error::AppError::Invalid("tabs: a list of tab ids, as GET /api/layout names them".into())))?;
    let window = commands::layout::open_window(st.app.clone(), tabs).await?;
    Ok((StatusCode::CREATED, Json(json!({ "window": window }))).into_response())
}

pub async fn move_tab(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let tab = required(&body, "tab")?;
    let window = required(&body, "window")?;
    let window = commands::layout::move_tab(st.app.clone(), tab, window).await?;
    Ok(Json(json!({ "window": window })).into_response())
}

pub async fn close_window(State(st): State<ApiState>, Path(label): Path<String>) -> ApiResult<Response> {
    commands::layout::close_window(st.app.clone(), label).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn quick_status(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::quick::quick_status(st.app.clone(), app_state(&st)).await?).into_response())
}

pub async fn quick_window(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let action = required(&body, "action")?;
    Ok(Json(commands::quick::quick_window(st.app.clone(), app_state(&st), action).await?).into_response())
}

pub async fn quick_chat(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>) -> ApiResult<Response> {
    agent_makes_chat(&st, &agent, None, None).await?;
    Ok(Json(commands::quick::quick_chat(st.app.clone(), app_state(&st)).await?).into_response())
}

pub async fn quick_open_in_main(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let chat_id = required(&body, "chatId")?;
    commands::quick::quick_open_in_main(st.app.clone(), chat_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn list_research(State(st): State<ApiState>, Path(chat_id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::research::list(&st.db, &chat_id).await?).into_response())
}

pub async fn get_research(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::research::get_open(&st.db, &id).await?).into_response())
}

pub async fn list_compete(State(st): State<ApiState>, Path(chat_id): Path<String>) -> ApiResult<Response> {
    let runs: Vec<Value> = crate::compete::run::list(&st.db, &chat_id).await?.iter().map(crate::compete::run::view).collect();
    Ok(Json(runs).into_response())
}

pub async fn get_compete(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::compete::run::view(&crate::compete::run::get(&st.db, &id).await?)).into_response())
}

pub async fn compete_diff(State(st): State<ApiState>, Path((id, k)): Path<(String, usize)>) -> ApiResult<Response> {
    let run = crate::compete::run::get(&st.db, &id).await?;
    let diff = run.candidates.into_iter().find(|c| c.k == k).map(|c| c.diff).ok_or_else(|| crate::error::AppError::NotFound(format!("candidate {k}")))?;
    Ok(([(axum::http::header::CONTENT_TYPE, "text/x-diff; charset=utf-8")], diff).into_response())
}

/// A chat as Markdown, the file Export → Markdown and the mirror folder hold.
pub async fn chat_markdown(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let md = commands::mirror::chat_markdown(&st.db, &id).await?.ok_or_else(|| crate::error::AppError::NotFound(format!("chat {id}")))?;
    Ok(([(axum::http::header::CONTENT_TYPE, "text/markdown; charset=utf-8")], md).into_response())
}

pub async fn stop_compete(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let run = crate::compete::run::stop_by_user(&st.app, &id).await?;
    Ok(Json(crate::compete::run::view(&run)).into_response())
}

pub async fn pick_compete(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let k = body.get("candidate").and_then(Value::as_u64).ok_or_else(|| crate::error::AppError::Invalid("give `candidate`, a candidate's number".into()))?;
    let chat_id = crate::compete::run::get(&st.db, &id).await?.chat_id;
    let live = st.active_streams.read().await.contains_key(&chat_id);
    let run = crate::compete::run::repick(&st.db, &id, k as usize, body.get("reason").and_then(Value::as_str), live).await?;
    crate::compete::run::announce(&st.app, &run);
    Ok(Json(crate::compete::run::view(&run)).into_response())
}

pub async fn list_reviews(State(st): State<ApiState>, Path(chat_id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::reviewer::list(&st.db, &chat_id).await?).into_response())
}

pub async fn list_boards(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(commands::boards::list(&st.db, q.get("projectId").map(String::as_str)).await?).into_response())
}

pub async fn create_board(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Json(mut body): Json<Value>) -> ApiResult<Response> {
    commands::boards::check_sent(&st.db, None, &body).await?;
    if agent.is_some() { commands::boards::from_agent(&st.db, None, &mut body).await?; }
    let b = commands::boards::create(&st.db, &body).await?;
    commands::boards::announce(&st.app, &b.id, false, None);
    Ok((StatusCode::CREATED, Json(b)).into_response())
}

pub async fn get_board(State(st): State<ApiState>, Path(id): Path<String>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    let n = |k: &str| q.get(k).and_then(|v| v.parse::<i64>().ok());
    let refs = q.get("pictures").map(String::as_str) == Some("refs");
    Ok(Json(commands::boards::read(&st.db, &id, n("since"), n("of").and_then(|v| u64::try_from(v).ok()), true, refs).await?).into_response())
}

pub async fn board_picture(State(st): State<ApiState>, Path(hash): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::boards::picture(&st.db, &hash).await?).into_response())
}

pub async fn board_put_picture(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(commands::boards::put_picture(&st.db, &id, body["src"].as_str().unwrap_or("")).await?).into_response())
}

pub async fn update_board(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, Json(mut body): Json<Value>) -> ApiResult<Response> {
    commands::boards::check_sent(&st.db, Some(&id), &body).await?;
    if agent.is_some() { commands::boards::from_agent(&st.db, Some(&id), &mut body).await?; }
    let b = commands::boards::update(&st.db, &id, &body).await?;
    commands::boards::announce(&st.app, &b.id, false, body.get("source").and_then(Value::as_str));
    Ok(Json(b).into_response())
}

pub async fn goal_items(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let g = crate::goals::get(&st.db, &id).await?;
    Ok(Json(crate::goals::items_with_spend(&st.db, &g).await?).into_response())
}

pub async fn retry_goal_item(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path((id, item)): Path<(String, String)>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let cap = typed(&body.map(|Json(b)| b).unwrap_or_default(), "capUsd", "a number of dollars")?;
    if agent.is_some() {
        crate::api::credentials::goal_resumed(&st.db, &id, cap).await?;
    }
    Ok(Json(commands::goals::retry_goal_item(st.app.clone(), id, item, cap).await?).into_response())
}

pub async fn goal_to_board(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let body = body.map_or(json!({}), |b| b.0);
    let board = body["board"].as_str().or_else(|| body["boardId"].as_str());
    let (mut out, made) = commands::boards::show_goal(&st.db, &id, board, &body).await?;
    out["made"] = json!(made);
    commands::boards::announce(&st.app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

pub async fn board_fill(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let running = crate::grid::running(&st.app).await;
    let out = crate::grid::fill(&st.db, &running, &id, &body).await?;
    commands::boards::announce(&st.app, &id, false, None);
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

pub async fn board_make_grid(State(st): State<ApiState>) -> ApiResult<Response> {
    let running = crate::grid::running(&st.app).await;
    let out = crate::grid::make(&st.db, &running).await?;
    commands::boards::announce(&st.app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

pub async fn board_add_card(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let chat = body["chat"].as_str().or_else(|| body["chatId"].as_str()).unwrap_or("").to_string();
    let out = match body["tab"].as_str() {
        Some(tab) => commands::boards::add_window(&st.db, &id, tab, &chat, &body).await?, // a window card (The Grid, step 7)
        None => commands::boards::add_card(&st.db, &id, &chat, &body).await?,
    };
    commands::boards::announce(&st.app, &id, false, None);
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

/// Into a chat's card on the board, as a click does: its real chat in place, taking the keys (`{chat}`); `{on: false}`
/// gives the keys back to the board. The window shows it; nothing is sent to the chat.
pub async fn board_open_card(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let b = commands::boards::get(&st.db, &id).await?;
    let body = body.map_or(json!({}), |b| b.0);
    let on = body.get("on").and_then(Value::as_bool).unwrap_or(true);
    if let Some(nb) = body["notebook"].as_str().or_else(|| body["notebookId"].as_str()) {
        let there = b.items.as_ref().and_then(Value::as_array).is_some_and(|l| l.iter().any(|i| i["t"] == "notebook" && i["notebook"] == nb));
        if !there || body["tab"].is_string() { crate::notebook::card(&st.app, nb, &json!({ "boardId": id, "tab": body["tab"] })).await?; } // else nothing changes, and no window reads the board again
        card_event(&st.app, &id, on, json!({ "notebook": nb, "ms": body["ms"] })).await?;
        return Ok(Json(json!({ "ok": true })).into_response());
    }
    let chat = body["chat"].as_str().or_else(|| body["chatId"].as_str()).unwrap_or("").to_string();
    let all = b.items.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(tab) = body["tab"].as_str().filter(|t| !t.starts_with("chat:")) { // a window card: the same click, into the tab it shows
        let has = all.iter().any(|i| i["t"] == "window" && i["tab"] == tab && (chat.is_empty() || i["chat"] == chat.as_str()));
        if on && !has { return Err(ApiError(crate::error::AppError::NotFound(format!("no window of {tab} on board {id}")))); }
        card_event(&st.app, &id, on, json!({ "tab": if on { Some(tab) } else { None }, "chat": if on && !chat.is_empty() { Some(chat) } else { None } })).await?;
        return Ok(Json(json!({ "ok": true })).into_response());
    }
    let chat = body["tab"].as_str().and_then(|t| t.strip_prefix("chat:")).map_or(chat, str::to_string);
    let mut has = all.iter().any(|i| i["t"] == "chat" && i["chat"] == chat.as_str());
    for g in all.iter().filter(|i| i["t"] == "goal").filter_map(|i| i["goal"].as_str()) {
        if has || chat.is_empty() { break; }
        // A goal frame's cards: its lead's chat and each sub-agent's.
        has = sqlx::query_scalar::<_, i64>("SELECT 1 FROM goals WHERE id = ?1 AND lead_chat_id = ?2 UNION SELECT 1 FROM goal_items WHERE goal_id = ?1 AND chat_id = ?2")
            .bind(g).bind(&chat).fetch_optional(&st.db).await.map_err(crate::error::AppError::from)?.is_some();
    }
    if on && !has {
        return Err(ApiError(crate::error::AppError::NotFound(format!("no card of chat {chat} on board {id}"))));
    }
    card_event(&st.app, &id, on, json!({ "chat": if on { Some(chat) } else { None } })).await?;
    Ok(Json(json!({ "ok": true })).into_response())
}

/// Bring board `id` to the front (going into a card only: giving the keys back moves nothing) and tell its window.
async fn card_event(app: &tauri::AppHandle, id: &str, on: bool, mut event: Value) -> ApiResult<()> {
    let window = commands::layout::front(app, &format!("board:{id}"), on).await?;
    (event["id"], event["on"], event["window"]) = (id.into(), on.into(), window.into());
    let _ = app.emit("board-card", event);
    Ok(())
}

pub async fn chat_handover(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::handover::list(&st.db, &id).await?).into_response())
}

pub async fn chat_handover_sent(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let items = body["items"].as_array().cloned().ok_or_else(|| crate::error::AppError::Invalid("send {items: [{key, hash}]}".into()))?;
    crate::handover::mark(&st.db, &id, &items, "sent").await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

pub async fn chat_handover_take_off(State(st): State<ApiState>, Path((id, key)): Path<(String, String)>) -> ApiResult<Response> {
    Ok(Json(crate::handover::take_off(&st.db, &id, &key).await?).into_response())
}

pub async fn board_connect_arrow(State(st): State<ApiState>, Path((id, item)): Path<(String, String)>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let on = body.and_then(|b| b.0.get("on").and_then(Value::as_bool)).unwrap_or(true);
    let out = crate::handover::connect(&st.db, &id, &item, on).await?;
    commands::boards::announce(&st.app, &id, false, None);
    Ok(Json(out).into_response())
}

/// What waits for the owner's yes on a board's cards (The Grid, step 5), and the route that answers each.
pub async fn board_reviews(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let approvals = commands::messages::pending_approvals(app_state(&st)).await?;
    Ok(Json(commands::boards::reviews(&st.db, &id, &approvals).await?).into_response())
}

pub async fn chat_tail(State(st): State<ApiState>, Path(id): Path<String>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    let chars = q.get("chars").and_then(|v| v.parse().ok()).unwrap_or(2000);
    Ok(Json(commands::boards::chat_tail(&st.db, &id, chars).await?).into_response())
}

pub async fn delete_board(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    commands::boards::delete(&st.db, &id).await?;
    commands::boards::announce(&st.app, &id, true, None);
    Ok(NO_CONTENT)
}

// ─── Notebooks and reminders (docs/NOTEBOOK.md) ──────────────────────────────

pub async fn list_notebooks(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    let board = q.get("boardId").map(String::as_str);
    let brief = q.get("brief").is_some_and(|b| b != "false");
    Ok(Json(if brief { crate::notebook::list_brief(&st.db, board).await? } else { crate::notebook::list(&st.db, board).await? }).into_response())
}

pub async fn create_notebook(State(st): State<ApiState>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let nb = crate::notebook::create(&st.app, &body.map_or(json!({}), |b| b.0)).await?;
    Ok((StatusCode::CREATED, Json(nb)).into_response())
}

pub async fn get_notebook(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::get(&st.db, &id).await?).into_response())
}

pub async fn update_notebook(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::update(&st.app, &id, &body).await?).into_response())
}

pub async fn delete_notebook(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    crate::notebook::delete(&st.app, &id).await?;
    Ok(NO_CONTENT)
}

pub async fn place_notebook_card(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::card(&st.app, &id, &body.map_or(json!({}), |b| b.0)).await?).into_response())
}

pub async fn lay_out_notebook(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::lay_out(&st.app, &id).await?).into_response())
}

pub async fn set_notebook_audio(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::set_audio(&st.app, &id, &body).await?).into_response())
}

pub async fn get_notebook_audio(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::get_audio(&st.app, &id).await?).into_response())
}

pub async fn delete_notebook_audio(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::delete_audio(&st.app, &id).await?).into_response())
}

pub async fn process_notebook(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let write_up = body.is_some_and(|b| b.0["writeUp"].as_bool() == Some(true));
    Ok(Json(crate::notebook::start_processing(&st.app, &id, write_up).await?).into_response())
}

pub async fn start_notebook_recording(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let b = body.map_or(json!({}), |b| b.0);
    let device = b.get("deviceName").and_then(Value::as_str).map(str::to_string);
    Ok(Json(crate::notebook::record_start(&st.app, &id, device, b["inPage"].as_bool() == Some(true)).await?).into_response())
}

pub async fn add_notebook_entry(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok((StatusCode::CREATED, Json(crate::notebook::add_entry(&st.app, &id, &body).await?)).into_response())
}

pub async fn update_notebook_entry(State(st): State<ApiState>, Path((id, entry)): Path<(String, String)>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::update_entry(&st.app, &id, &entry, &body).await?).into_response())
}

pub async fn delete_notebook_entry(State(st): State<ApiState>, Path((id, entry)): Path<(String, String)>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::delete_entry(&st.app, &id, &entry).await?).into_response())
}

pub async fn get_notebook_photo(State(st): State<ApiState>, Path((id, entry)): Path<(String, String)>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::get_photo(&st.db, &id, &entry).await?).into_response())
}

pub async fn stop_notebook_recording(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::notebook::record_stop(&st.app, &id).await?).into_response())
}

pub async fn notebook_recording_level(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(json!(crate::notebook::record_level(&st.app, &id).await)).into_response())
}

pub async fn list_reminders(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(crate::reminders::list(&st.db, q.get("notebookId").map(String::as_str), q.get("pending").is_some_and(|p| p == "true")).await?).into_response())
}

pub async fn create_reminder(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let r = crate::reminders::create(&st.db, &body).await?;
    let _ = st.app.emit("reminders-changed", json!({ "id": r.id }));
    Ok((StatusCode::CREATED, Json(r)).into_response())
}

pub async fn update_reminder(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let r = crate::reminders::update(&st.db, &id, &body).await?;
    let _ = st.app.emit("reminders-changed", json!({ "id": r.id }));
    Ok(Json(r).into_response())
}

pub async fn schedule_reminder(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    Ok(Json(crate::reminders::make_schedule(&st.app, &id, &body.map_or(json!({}), |b| b.0), agent.as_ref().map(|a| &a.0)).await?).into_response())
}

pub async fn run_reminder_automation(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(crate::reminders::run_automation(&st.app, &id, &body).await?).into_response())
}

pub async fn delete_reminder(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    crate::reminders::delete(&st.db, &id).await?;
    let _ = st.app.emit("reminders-changed", json!({ "id": id }));
    Ok(NO_CONTENT)
}

pub async fn board_versions(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::boards::list_versions(&st.db, &id).await?).into_response())
}

pub async fn board_save_version(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let label = body.as_ref().and_then(|b| b.get("label")).and_then(Value::as_str).unwrap_or("");
    Ok(Json(commands::boards::save_version(&st.db, &id, label).await?).into_response())
}

pub async fn board_restore_version(State(st): State<ApiState>, Path((id, version_id)): Path<(String, String)>) -> ApiResult<Response> {
    let b = commands::boards::restore_version(&st.db, &id, &version_id).await?;
    commands::boards::announce(&st.app, &id, false, None);
    Ok(Json(b).into_response())
}

pub async fn board_copy_version(State(st): State<ApiState>, Path((id, version_id)): Path<(String, String)>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let title = body.as_ref().and_then(|b| b.get("title")).and_then(Value::as_str).map(str::to_string);
    let b = commands::boards::copy_version(&st.db, &id, &version_id, title.as_deref()).await?;
    commands::boards::announce(&st.app, &b.id, false, None);
    Ok(Json(b).into_response())
}

pub async fn board_copy_joined(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let b = commands::boards::copy_joined(&st.db, &id).await?;
    commands::boards::announce(&st.app, &b.id, false, None);
    Ok((StatusCode::CREATED, Json(b)).into_response())
}

pub async fn board_get_audio(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::boards::get_audio(&st.db, &id).await?).into_response())
}

pub async fn board_set_audio(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let b = commands::boards::set_audio(&st.db, &id, &body).await?;
    commands::boards::announce(&st.app, &id, false, body.get("source").and_then(Value::as_str));
    Ok(Json(b).into_response())
}

pub async fn board_delete_audio(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let b = commands::boards::delete_audio(&st.db, &id).await?;
    commands::boards::announce(&st.app, &id, false, None);
    Ok(Json(b).into_response())
}

pub async fn board_present(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    commands::boards::get(&st.db, &id).await?;
    commands::layout::window_takes_it(&st.app)?;
    let b = body.map_or(json!({}), |b| b.0);
    let page = page_arg(&b)?;
    let _ = st.app.emit("board-present", json!({ "id": id, "on": b.get("on").and_then(Value::as_bool).unwrap_or(true), "page": page }));
    Ok(Json(json!({ "ok": true })).into_response())
}

/// `page`: a 1-based whole number; none means the first. Anything else is a mistake, not the first page.
fn page_arg(body: &Value) -> ApiResult<usize> {
    match body.get("page").filter(|p| !p.is_null()) {
        None => Ok(0),
        Some(p) => p.as_u64().map(|n| n as usize).ok_or_else(|| ApiError(crate::error::AppError::Invalid("page must be a whole number, 1 for the first".into()))),
    }
}

pub async fn board_flowchart(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let mermaid = body.get("mermaid").and_then(Value::as_str).unwrap_or("").to_string();
    let out = commands::boards::flowchart(&st.db, &id, &mermaid, page_arg(&body)?).await?;
    commands::boards::announce(&st.app, &id, false, None);
    Ok(Json(out).into_response())
}

pub async fn calc(Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(commands::boards::calc_text(body.get("text").and_then(Value::as_str).unwrap_or("").to_string()).await?).into_response())
}

pub async fn board_tree(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let root = match &body["root"] { Value::String(s) => s.clone(), Value::Number(n) => n.to_string(), _ => String::new() };
    let out = commands::boards::layout_tree(&st.db, &id, &root, body.get("direction").and_then(Value::as_str).unwrap_or("down")).await?;
    commands::boards::announce(&st.app, &id, false, None);
    Ok(Json(out).into_response())
}

pub async fn board_import_dpo(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let path = body.get("path").and_then(Value::as_str).unwrap_or("");
    let out = commands::boards::import_dpo(&st.db, path, body.get("projectId").and_then(Value::as_str).filter(|p| !p.is_empty())).await?;
    commands::boards::announce(&st.app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok((axum::http::StatusCode::CREATED, Json(out)).into_response())
}

pub async fn board_pdf(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let path = body.get("path").and_then(Value::as_str).unwrap_or("");
    let pages = body.get("pages").map(|p| p.as_str().map(str::to_string).unwrap_or_else(|| p.to_string())).unwrap_or_else(|| "1".into());
    let out = commands::boards::place_pdf(&st.app, &st.db, &id, path, &pages, page_arg(&body)?).await?;
    commands::boards::announce(&st.app, &id, false, None);
    Ok(Json(out).into_response())
}

pub async fn board_snapshot_answer(Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let text = |k: &str| body.get(k).and_then(Value::as_str).map(str::to_string);
    crate::board_snapshot::resolve_board_snapshot(id, text("image"), text("error")).await.map_err(|e| ApiError(crate::error::AppError::Invalid(e)))?;
    Ok(Json(json!({})).into_response())
}

pub async fn speed_report(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    let check = q.get("check").is_some_and(|v| v != "0" && v != "false");
    Ok(Json(json!({ "text": crate::speed::speed_report(st.app.clone(), check).await? })).into_response())
}

pub async fn graphics(State(st): State<ApiState>) -> ApiResult<Response> {
    use tauri::Manager;
    let dir = st.app.state::<crate::state::AppState>().app_data_dir.clone();
    Ok(Json(crate::graphics::status(&dir).await).into_response())
}

pub async fn app_restart(State(st): State<ApiState>) -> ApiResult<Response> {
    let app = st.app.clone();
    // After the answer has gone out.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        crate::unsaved::settled().await;
        app.restart();
    });
    Ok(Json(json!({ "restarting": true })).into_response())
}

pub async fn speed_report_answer(Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    crate::speed::resolve_speed_report(id, body["text"].as_str().unwrap_or("").to_string()).await?;
    Ok(Json(json!({})).into_response())
}

pub async fn board_snapshot(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let view = crate::board_snapshot::parse(&body.map(|b| b.0).unwrap_or(Value::Null)).map_err(|e| ApiError(crate::error::AppError::Invalid(e)))?;
    let (url, _) = crate::board_snapshot::snapshot(&st.app, &st.db, &id, &view).await?;
    let png = STANDARD.decode(url.split_once(',').map_or("", |p| p.1)).map_err(|_| ApiError(crate::error::AppError::Invalid("the window sent a picture that is not a PNG".into())))?;
    Ok(([(axum::http::header::CONTENT_TYPE, "image/png")], png).into_response())
}

/// The desk: the source as a tab and the board in a pane to its right, in one
/// layout change (two show-tabs left the board in the source's pane when it was open there).
pub async fn board_desk(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    commands::boards::get(&st.db, &id).await?;
    let tab = format!("board:{id}");
    let Some(source) = body.as_ref().and_then(|b| b.get("source")).and_then(Value::as_str) else {
        commands::layout::show_tab(st.app.clone(), tab.clone(), Some("beside".into()), None).await?;
        return Ok(Json(json!({ "tab": tab })).into_response());
    };
    if !std::path::Path::new(source).is_absolute() {
        return Err(ApiError(crate::error::AppError::Invalid(format!("source must be a file's absolute path, not `{source}`"))));
    }
    commands::layout::window_takes_it(&st.app)?;
    let _ = st.app.emit("show-tab", json!({ "tab": tab, "show": "beside", "source": source }));
    Ok(Json(json!({ "tab": tab })).into_response())
}

pub async fn get_review(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::reviewer::get(&st.db, &id).await?).into_response())
}

pub async fn dismiss_review(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let review = crate::reviewer::dismiss(&st.db, &id).await?;
    crate::reviewer::announce(&st.app, &review);
    Ok(Json(review).into_response())
}

pub async fn stop_research(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    let chat_id = crate::research::get_open(&st.db, &id).await?.chat_id;
    let live = st.active_streams.read().await.contains_key(&chat_id);
    let run = crate::research::stop(&st.db, &id, live).await?;
    crate::commands::research::announce(&st.app, &run);
    Ok(Json(run).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneQuery {
    #[serde(default)]
    zone_id: Option<String>,
}

pub async fn tool_usage(
    State(st): State<ApiState>,
    Query(q): Query<ZoneQuery>,
) -> ApiResult<Response> {
    Ok(Json(commands::tool_usage::get_tool_usage(app_state(&st), q.zone_id).await?)
        .into_response())
}

pub async fn reset_tool_usage(
    State(st): State<ApiState>,
    Query(q): Query<ZoneQuery>,
) -> ApiResult<StatusCode> {
    commands::tool_usage::reset_tool_usage(app_state(&st), q.zone_id).await?;
    Ok(NO_CONTENT)
}

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    q: String,
}

/// Cross-chat message search (0.15.0). A remote caller wants this at least as
/// much as the window does: on a phone, scrolling a chat list to find the one
/// conversation is the whole problem.
pub async fn brain_status(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::brain::brain_status(app_state(&st)).await?).into_response())
}

pub async fn brain_search(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    let s = |k: &str| q.get(k).filter(|v| !v.is_empty()).cloned();
    let n = |k: &str| q.get(k).and_then(|v| v.parse::<i64>().ok());
    let hits = commands::brain::brain_search(
        app_state(&st), s("q"), s("kinds"), n("from"), n("to"), s("projectId"), s("sort"), n("limit").map(|l| l.max(0) as usize), s("entities"),
    ).await?;
    Ok(Json(hits).into_response())
}

pub async fn brain_ask(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let question = body["question"].as_str().unwrap_or("").to_string();
    let entities = body["entities"].as_array().map(|a| a.iter().filter_map(|e| e.as_str().map(String::from)).collect());
    Ok(Json(commands::brain::brain_ask(app_state(&st), question, entities).await?).into_response())
}

pub async fn brain_entities(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    let hidden = q.get("hidden").map(|h| h == "true" || h == "1");
    Ok(Json(commands::brain::brain_entities(app_state(&st), q.get("kind").cloned(), q.get("q").cloned(), hidden, q.get("all").map(|h| h == "true" || h == "1")).await?).into_response())
}

pub async fn brain_entity(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::brain::brain_entity(app_state(&st), id).await?).into_response())
}

pub async fn brain_entity_update(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<StatusCode> {
    commands::brain::brain_entity_update(app_state(&st), id, body["name"].as_str().map(String::from), body["hidden"].as_bool()).await?;
    Ok(NO_CONTENT)
}

pub async fn brain_entity_merge(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<StatusCode> {
    let into = body["into"].as_str().unwrap_or("").to_string();
    commands::brain::brain_entity_merge(app_state(&st), id, into).await?;
    Ok(NO_CONTENT)
}

pub async fn brain_refresh(State(st): State<ApiState>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let full = body.and_then(|Json(b)| b["full"].as_bool());
    Ok(Json(commands::brain::brain_refresh(app_state(&st), full).await?).into_response())
}

pub async fn brain_facts(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(commands::brain::brain_facts(app_state(&st), q.get("kind").cloned(), q.get("q").cloned()).await?).into_response())
}

pub async fn brain_delete_fact(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    commands::brain::brain_delete_fact(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn brain_mail_sources(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::brain::brain_mail_sources(app_state(&st)).await?).into_response())
}

pub async fn brain_mail_set_source(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Json(body): Json<Value>) -> ApiResult<StatusCode> {
    let Some(id) = body["id"].as_str().filter(|i| !i.is_empty()).map(String::from) else {
        return Err(ApiError(crate::error::AppError::Invalid("id is required".into())));
    };
    let source = crate::brain_mail::SourceInput {
        id,
        enabled: body["enabled"].as_bool().unwrap_or(false),
        folder: body["folder"].as_str().map(String::from),
        from_date: body["fromDate"].as_i64(),
        facts: body["facts"].as_bool().unwrap_or(false),
    };
    if agent.is_some() && crate::brain_mail::reads_more(&st.db, &source).await? {
        return Err(invalid("nothing was saved: which mail Everything reads is the user's to choose, on the Everything page; app_control may only take a mailbox out or have less of it read".into()));
    }
    crate::brain_mail::set_source(&st.db, &source).await?;
    Ok(NO_CONTENT)
}

pub async fn brain_mail_get(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::brain::brain_mail_get(app_state(&st), id).await?).into_response())
}

pub async fn brain_set_optout(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<StatusCode> {
    let kind = body["kind"].as_str().unwrap_or("").to_string();
    let Some(id) = body["id"].as_str().filter(|i| !i.is_empty()).map(String::from) else {
        return Err(ApiError(crate::error::AppError::Invalid("id is required".into())));
    };
    commands::brain::brain_set_optout(app_state(&st), kind, id, body["excluded"].as_bool().unwrap_or(true)).await?;
    Ok(NO_CONTENT)
}

pub async fn search_messages(
    State(st): State<ApiState>,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Response> {
    Ok(Json(commands::search::search_messages(app_state(&st), q.q).await?).into_response())
}

pub async fn list_saved_runs(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::runs::list_saved_runs(app_state(&st)).await?).into_response())
}

pub async fn upsert_saved_run(
    State(st): State<ApiState>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let input: commands::runs::SavedRunInput =
        serde_json::from_value(body).map_err(|e| ApiError(crate::error::AppError::Invalid(e.to_string())))?;
    Ok(Json(commands::runs::upsert_saved_run(app_state(&st), input).await?).into_response())
}

pub async fn delete_saved_run(
    State(st): State<ApiState>,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    commands::runs::delete_saved_run(app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn render_saved_run(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let values = body.get("values").cloned();
    let rendered = commands::runs::render_saved_run(app_state(&st), id, values).await?;
    if !rendered.missing.is_empty() {
        return Err(ApiError(crate::error::AppError::Invalid(format!("missing: {}", rendered.missing.join(", ")))));
    }
    Ok(Json(rendered).into_response())
}

pub async fn lifetime_usage(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::usage::lifetime_token_usage(app_state(&st)).await?).into_response())
}

fn days_param(given: Option<&String>) -> Result<Option<i64>, ApiError> {
    given
        .map(|d| d.parse().ok().filter(|n| (1..=366).contains(n)).ok_or_else(|| ApiError(crate::error::AppError::Invalid("`days` takes 1 to 366 (1: today), or leave it out for all time".into()))))
        .transpose()
}

pub async fn usage_by_project(
    State(st): State<ApiState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let days = days_param(q.get("days"))?;
    Ok(Json(crate::usage_history::by_project(&st.db, days).await?).into_response())
}

pub async fn usage_history(
    State(st): State<ApiState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let days = q.get("days").and_then(|d| d.parse().ok()).unwrap_or(30);
    Ok(Json(crate::usage_history::history(&st.db, days).await?).into_response())
}

pub async fn get_zone_snapshot(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    Ok(Json(crate::zone_snapshot::get(&st.db, &id, q.get("zoneId").cloned()).await?).into_response())
}

pub async fn refresh_zone_snapshot(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Path(id): Path<String>,
    body: Option<Json<Value>>,
) -> ApiResult<Response> {
    let zone_id = body.and_then(|Json(b)| b["zoneId"].as_str().map(str::to_string));
    if agent.is_some() {
        crate::api::credentials::snapshot_retaken(&st.db, &id, zone_id.as_deref()).await?;
    }
    Ok(Json(crate::zone_snapshot::refresh(&st.db, &id, zone_id).await?).into_response())
}

pub async fn usage_trends(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(crate::usage_history::trends(&st.db).await?).into_response())
}

/// `POST /api/usage/review {zoneId?}`: start a "Usage review" chat and answer `{chatId}`.
pub async fn usage_review(State(st): State<ApiState>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let zone_id = body.and_then(|Json(b)| b["zoneId"].as_str().map(str::to_string));
    let chat_id = crate::usage_review::start(&st.app, zone_id).await?;
    Ok(Json(json!({ "chatId": chat_id })).into_response())
}

/// `GET /api/usage/review`: the prompt that chat would start with, as text.
pub async fn usage_review_prompt(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(crate::usage_review::prompt(&st.db).await?.into_response())
}

pub async fn usage_nudge_dismiss(State(st): State<ApiState>, Json(b): Json<Value>) -> ApiResult<Response> {
    let cli = b["cli"].as_str().unwrap_or("claude");
    Ok(Json(crate::usage_history::dismiss(&st.db, cli).await?).into_response())
}

pub async fn db_stats(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::settings::get_db_stats(app_state(&st)).await?).into_response())
}

pub async fn count_old_results(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::settings::count_old_results(app_state(&st)).await?).into_response())
}

/// `?files=`: the number that was counted.
pub async fn delete_old_results(
    State(st): State<ApiState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let files = q.get("files").and_then(|n| n.parse().ok()).ok_or_else(|| invalid("files is the number GET /api/old-results gave".into()))?;
    Ok(Json(json!({ "deleted": commands::settings::delete_old_results(app_state(&st), files).await? })).into_response())
}

pub async fn vacuum_database(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::settings::vacuum_database(app_state(&st)).await?).into_response())
}

/// Whether a paired phone or tablet made this request.
fn from_device(caller: &Option<axum::Extension<crate::remote::DeviceAuth>>) -> bool {
    matches!(caller.as_ref().map(|c| &c.0), Some(crate::remote::DeviceAuth::Device(_)))
}

/// A paired device never reads or sets the static API token (sweep 32): a copy
/// of it would keep working after the device is revoked. Nor does an agent: a
/// call made with it no longer carries `FromAgent`, so it could answer its own approvals.
const API_TOKEN: &str = "apiToken";

fn token_hidden(
    key: &str,
    agent: &Option<axum::Extension<crate::api::FromAgent>>,
    caller: &Option<axum::Extension<crate::remote::DeviceAuth>>,
) -> bool {
    key == "app_settings" && (agent.is_some() || from_device(caller))
}

/// The computer a phone syncs with, and the phone's own token for it.
const SYNC_PEER: &str = "sync_peer";

/// The names behind `/api/secrets` live in a settings row; dropping one there would delete the secret.
fn agent_secrets_row_check(agent: &Option<axum::Extension<crate::api::FromAgent>>, key: &str) -> Result<(), ApiError> {
    if agent.is_some() && key == crate::secrets::NAMES_KEY {
        return Err(ApiError(crate::error::AppError::Invalid(
            "saving, changing or deleting a secret is the user's to do, in Settings → Secrets".into(),
        )));
    }
    if agent.is_some() && key == SYNC_PEER {
        return Err(ApiError(crate::error::AppError::Invalid(
            "which computer a phone syncs with is the user's to choose, by pairing it".into(),
        )));
    }
    if agent.is_some() && key == commands::api::BIND_STATE_KEY {
        return Err(ApiError(crate::error::AppError::Invalid(
            "MultiZone writes down itself where it listens; the address is the user's to choose, in Settings → API".into(),
        )));
    }
    Ok(())
}

fn token_patch_check(hidden: bool, body: &Value) -> Result<(), ApiError> {
    if hidden && body.get(API_TOKEN).is_some() {
        return Err(ApiError(crate::error::AppError::Invalid(
            "a paired device or an agent cannot see or change the API token; change it on the desktop".into(),
        )));
    }
    Ok(())
}

/// A row that holds a JSON object, edited; anything else as it is.
fn edit_row(raw: &str, edit: impl FnOnce(&mut serde_json::Map<String, Value>)) -> String {
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Object(mut m)) => {
            edit(&mut m);
            Value::Object(m).to_string()
        }
        _ => raw.to_string(),
    }
}

fn without_api_token(raw: &str) -> String {
    edit_row(raw, |m| drop(m.remove(API_TOKEN)))
}

/// A device's or an agent's whole `app_settings` row, with the stored token in place of whatever it sent.
fn with_stored_api_token(incoming: &str, stored: Option<&str>) -> String {
    let token = stored.and_then(|s| serde_json::from_str::<Value>(s).ok()).and_then(|v| v.get(API_TOKEN).cloned());
    match serde_json::from_str::<Value>(incoming) {
        Ok(Value::Object(mut m)) => {
            match token {
                Some(t) => m.insert(API_TOKEN.into(), t),
                None => m.remove(API_TOKEN),
            };
            Value::Object(m).to_string()
        }
        _ => incoming.to_string(),
    }
}

pub async fn get_setting(
    State(st): State<ApiState>,
    Path(key): Path<String>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    caller: Option<axum::Extension<crate::remote::DeviceAuth>>,
) -> ApiResult<Response> {
    let mut value = commands::settings::get_setting(app_state(&st), key.clone()).await?;
    if token_hidden(&key, &agent, &caller) {
        value = value.as_deref().map(without_api_token);
    }
    if agent.is_some() && key == "app_settings" {
        value = value.map(|v| edit_row(&v, crate::api::credentials::hide_google_client));
    }
    if key == SYNC_PEER && (agent.is_some() || from_device(&caller)) {
        value = value.map(|v| edit_row(&v, |m| drop(m.remove("token"))));
    }
    Ok(Json(json!({ "key": key, "value": value })).into_response())
}

/// Settings rows that hold one JSON object, which PATCH merges into.
const OBJECT_ROWS: [&str; 3] = ["app_settings", "theme", "ui"];

pub async fn set_setting(
    State(st): State<ApiState>,
    Path(key): Path<String>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    caller: Option<axum::Extension<crate::remote::DeviceAuth>>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    agent_secrets_row_check(&agent, &key)?;
    let mut value = required(&body, "value")?;
    if token_hidden(&key, &agent, &caller) {
        let stored = commands::settings::get_setting(app_state(&st), key.clone()).await?;
        value = with_stored_api_token(&value, stored.as_deref());
        if agent.is_some() {
            value = edit_row(&value, |m| crate::api::credentials::google_client_kept(m, stored.as_deref()));
        }
    }
    match serde_json::from_str::<Value>(&value) {
        Ok(Value::Object(whole)) => {
            commands::settings::check_kinds(&key, &whole)?;
            if agent.is_some() && key == "theme" {
                agent_theme_check(&st, &whole, true).await?;
            }
        }
        // The window reads these rows as objects; anything else (sweep 30: a theme
        // of "not json") left the theme unreadable and every change refused.
        _ if OBJECT_ROWS.contains(&key.as_str()) => {
            return Err(ApiError(crate::error::AppError::Invalid(format!(
                "'{key}' holds a JSON object: send value as a JSON object, as a string"
            ))))
        }
        _ => {}
    }
    if agent.is_some() && key == "app_settings" {
        agent_row_check(&st, &value).await?;
    }
    if agent.is_some() && key == "default_zone_id" {
        crate::api::credentials::default_zone_kept(&st.db, Some(&value)).await?;
    }
    commands::settings::set_setting(st.app.clone(), app_state(&st), key, value).await?;
    Ok(NO_CONTENT)
}

/// Delete a settings row: its owner falls back to its defaults. 404 when there
/// was none. Not `app_settings` from an agent: that would put the chat-lock
/// idle time back to its default, which can lengthen it (see agent_idle_check).
pub async fn delete_setting(
    State(st): State<ApiState>,
    Path(key): Path<String>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
) -> ApiResult<StatusCode> {
    agent_secrets_row_check(&agent, &key)?;
    if agent.is_some() && key == "app_settings" {
        return Err(ApiError(crate::error::AppError::Invalid(
            "app_control cannot reset all of app_settings; PATCH the fields to change instead".into(),
        )));
    }
    if agent.is_some() && key == "default_zone_id" {
        crate::api::credentials::default_zone_kept(&st.db, None).await?;
    }
    if commands::settings::delete_setting(st.app.clone(), app_state(&st), key.clone()).await? {
        Ok(NO_CONTENT)
    } else {
        Err(ApiError(crate::error::AppError::NotFound(format!("no settings row '{key}'"))))
    }
}

/// `app_control` may make chat locks close sooner, never later.
fn agent_idle_check(requested: Option<&Value>) -> Result<(), ApiError> {
    crate::chat_lock::agent_may_set_idle(requested)
        .map_err(|why| ApiError(crate::error::AppError::Invalid(why)))
}

/// The `app_settings` fields that decide what an agent may do unasked.
const RULE_KEYS: [&str; 3] = ["approvals", "autoApproveLevel", "protectGit"];

/// Which sites answers may load pictures from: a page an agent read must not be able to talk it into opening this.
const PICTURE_KEYS: [&str; 2] = ["webPictures", "webPictureSites"];

fn pictures_changed(incoming: &serde_json::Map<String, Value>, current: &Value) -> bool {
    PICTURE_KEYS.iter().any(|k| incoming.get(*k).is_some_and(|v| current.get(*k).unwrap_or(&Value::Null) != v))
}

/// Whether an agent's write would start the Markdown copy of every chat, or have it written somewhere else.
fn mirror_moved(incoming: &serde_json::Map<String, Value>, current: &Value) -> bool {
    let dir = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").trim().to_string();
    let on = |v: Option<&Value>| v == Some(&Value::Bool(true));
    on(incoming.get("markdownMirrorEnabled")) && !on(current.get("markdownMirrorEnabled"))
        || incoming.contains_key("markdownMirrorDir") && dir(incoming.get("markdownMirrorDir")) != dir(current.get("markdownMirrorDir"))
}

/// An agent's write of the theme row: all of it (`whole`), or some fields.
async fn agent_theme_check(st: &ApiState, fields: &serde_json::Map<String, Value>, whole: bool) -> Result<(), ApiError> {
    let raw = commands::settings::get_setting(app_state(st), "theme".into()).await?;
    let stored = raw.as_deref().and_then(|r| serde_json::from_str::<serde_json::Map<String, Value>>(r).ok()).unwrap_or_default();
    let mut new = if whole { Default::default() } else { stored.clone() };
    new.extend(fields.clone());
    new.retain(|_, v| !v.is_null()); // back to its default
    crate::theme::agent_change(&stored, &new).map_err(invalid)
}

/// The approval rules are the user's answer, as an approval prompt is: an
/// agent may leave them as they are, never change them.
fn agent_rules_refused(what: &str) -> ApiError {
    ApiError(crate::error::AppError::Invalid(format!(
        "{what} are the user's to change, in Settings → Approvals; app_control leaves them as they are"
    )))
}

/// An agent's write of the whole `app_settings` row.
async fn agent_row_check(st: &ApiState, value: &str) -> Result<(), ApiError> {
    let whole: Value = serde_json::from_str(value).unwrap_or(Value::Null);
    agent_idle_check(whole.get(crate::chat_lock::IDLE_KEY))?;
    // A whole row without a rule field would reset it to its default, which is the loosest.
    let mut incoming = whole.as_object().cloned().unwrap_or_default();
    for k in RULE_KEYS.into_iter().chain(SPEND_KEYS).chain(PICTURE_KEYS).chain(["shellSandbox", "reviewQueue", "guestTools", "planEntry", "apiBindAddress", "apiPort", "baseZoneId", "zoneSnapshots"]) {
        incoming.entry(k).or_insert(Value::Null);
    }
    agent_settings_check(st, &incoming).await
}

/// An agent's merge into `app_settings`.
async fn agent_patch_check(st: &ApiState, patch: &mut serde_json::Map<String, Value>) -> Result<(), ApiError> {
    // Left out of the patch, a stored value stays.
    crate::api::credentials::google_client_kept(patch, None);
    if let Some(v) = patch.get(crate::chat_lock::IDLE_KEY) {
        agent_idle_check(Some(v))?;
    }
    agent_settings_check(st, patch).await
}

/// Refuse an agent's `app_settings` write that changes a rule field.
async fn agent_settings_check(st: &ApiState, incoming: &serde_json::Map<String, Value>) -> Result<(), ApiError> {
    let raw = commands::settings::get_setting(app_state(st), "app_settings".into()).await?;
    let current: Value = raw.as_deref().and_then(|r| serde_json::from_str(r).ok()).unwrap_or(Value::Null);
    if RULE_KEYS.iter().any(|k| incoming.get(*k).is_some_and(|v| current.get(*k) != Some(v))) {
        return Err(agent_rules_refused("Approval settings"));
    }
    // An agent may switch Claude's check of MCP commands back to "Ask me", never on.
    if review_loosened(incoming, &current) {
        return Err(agent_rules_refused("Claude's checks of new MCP commands"));
    }
    if pictures_changed(incoming, &current) {
        return Err(ApiError(crate::error::AppError::Invalid(
            "nothing was saved: pictures from the web in answers are the user's to change, in Settings → Appearance; app_control leaves them as they are".into(),
        )));
    }
    if mirror_moved(incoming, &current) {
        return Err(invalid("nothing was saved: keeping a Markdown copy of every chat, and the folder it goes to, are the user's to choose, in Settings → Data; app_control may only switch it off".into()));
    }
    if let Some(what) = spending_loosened(incoming, &current) {
        return Err(ApiError(crate::error::AppError::Invalid(format!("nothing was saved: {what} is the user's to do, in Settings"))));
    }
    if let Some(what) = sandbox_loosened(incoming, &current) {
        return Err(sandbox_refused(what));
    }
    if let Some(zone) = incoming.get("baseZoneId") {
        crate::api::credentials::base_zone_kept(&st.db, zone.as_str()).await?;
    }
    if let Some(mode) = incoming.get("zoneSnapshots") {
        crate::api::credentials::snapshots_switched(&st.db, mode.as_str()).await?;
    }
    if let Some(what) = yes_skipped(incoming, &current) {
        return Err(ApiError(crate::error::AppError::Invalid(format!("nothing was saved: {what} is the user's to loosen, in Settings; app_control may only make it stricter"))));
    }
    reach_refused(incoming, &current)?;
    Ok(())
}

/// The sandbox is what holds an agent's commands: it may ask for more of it, never for less.
fn sandbox_refused(what: &str) -> ApiError {
    ApiError(crate::error::AppError::Invalid(format!("nothing was saved: {what} is the user's to do, in Settings → Runs → Shell sandbox or the zone's settings")))
}

/// What in an agent's `app_settings` write would let sandboxed commands do more.
fn sandbox_loosened(incoming: &serde_json::Map<String, Value>, current: &Value) -> Option<&'static str> {
    let old = current.get(crate::secret_places::SETTING).and_then(Value::as_array);
    if incoming.get(crate::secret_places::SETTING).and_then(Value::as_array).is_some_and(|new| new.iter().any(|p| old.is_none_or(|o| !o.contains(p)))) {
        return Some("letting sandboxed commands read a place with saved keys");
    }
    let mode = |v: Option<&Value>| fence(None, v.and_then(Value::as_str));
    (incoming.contains_key("shellSandbox") && mode(incoming.get("shellSandbox")) < mode(current.get("shellSandbox"))).then_some("turning the shell sandbox off, or on for fewer runs,")
}

/// How many runs a zone's mode, else the app's, fences (see `sandbox::decide`).
pub(crate) fn fence(zone: Option<&str>, app: Option<&str>) -> u8 {
    match zone.or(app) {
        Some("always") => 2,
        Some("off") => 0,
        _ => 1,
    }
}

/// Refuse an agent's zone `toolConfig` that fences fewer runs than the zone does now (a new zone: than the app does), makes a read-only zone able to change things, gives guests more tools, or leaves "Trust and refusals" out of its prompt.
pub(crate) async fn agent_zone_fence_check(db: &sqlx::SqlitePool, id: &str, tool_config: Option<&str>) -> Result<(), ApiError> {
    let stored: Option<String> = sqlx::query_scalar("SELECT tool_config FROM zones WHERE id = ?1").bind(id).fetch_optional(db).await.map_err(|e| ApiError(e.into()))?;
    let app = commands::messages::app_settings_str(db, "shellSandbox").await;
    let of = |cfg: Option<&str>| {
        let v: Value = cfg.and_then(|c| serde_json::from_str(c).ok()).unwrap_or(Value::Null);
        fence(v.get("shell_sandbox").and_then(Value::as_str), app.as_deref())
    };
    if of(tool_config) < of(stored.as_deref()) {
        return Err(sandbox_refused("turning a zone's shell sandbox off, or on for fewer runs,"));
    }
    let read_only = |cfg: Option<&str>| cfg.is_some_and(crate::tools::presets::is_read_only);
    if read_only(stored.as_deref()) && !read_only(tool_config) {
        return Err(ApiError(crate::error::AppError::Invalid(
            "nothing was saved: this zone is read-only, and letting it change things is the user's to do, in the zone's settings. A write replaces toolConfig, so send it with \"read_only\": true".into(),
        )));
    }
    let untold = |cfg: Option<String>| async move { commands::messages::sections_off(db, cfg.as_deref().unwrap_or("{}")).await.contains("trust") };
    if untold(tool_config.map(str::to_string)).await && !untold(stored.clone()).await {
        return Err(ApiError(crate::error::AppError::Invalid(
            "nothing was saved: switching \"Trust and refusals\" off is the user's to do, in the zone's settings. A write replaces toolConfig, so where it is on for this zone, send \"prompt_sections\": {\"trust\": true}".into(),
        )));
    }
    let app = crate::remote::share::app_guest_tools(db).await;
    if more_for_guests((&app, stored.as_deref()), (&app, tool_config)) {
        return Err(ApiError(crate::error::AppError::Invalid(
            "nothing was saved: letting guests in a shared chat use more tools is the user's to do, in the zone's settings. A write replaces toolConfig, so send its \"guestTools\" as they are, or fewer".into(),
        )));
    }
    Ok(())
}

/// Whether an agent's write would change `mcpCommandReview` to anything but "Ask me" (R24).
fn review_loosened(incoming: &serde_json::Map<String, Value>, current: &Value) -> bool {
    incoming.get("mcpCommandReview").is_some_and(|v| current.get("mcpCommandReview") != Some(v) && v.as_str() != Some("ask"))
}

const SPEND_KEYS: [&str; 4] = ["maxSessionTokens", "modelPrices", "shareGuestDailyCapUsd", "planUsagePauseAt"];

/// What in an agent's `app_settings` write would let more be spent. Every cap is counted with `modelPrices`, so a lowered price is a raised cap.
fn spending_loosened(incoming: &serde_json::Map<String, Value>, current: &Value) -> Option<String> {
    use crate::api::credentials::raises;
    let now = |k: &str| current.get(k).unwrap_or(&Value::Null);
    let tokens = |v: &Value| Some(commands::messages::app_limit(v)).filter(|n| *n > 0);
    let limit = tokens(now("maxSessionTokens"));
    if incoming.get("maxSessionTokens").is_some_and(|v| raises(limit, tokens(v))) {
        return Some(format!("raising or removing the token limit for every chat ({} now; you may lower it)", limit.unwrap_or_default()));
    }
    if let Some(new) = incoming.get("modelPrices") {
        let old = now("modelPrices").as_object();
        if old.is_some_and(|o| o.iter().any(|(model, price)| new.get(model) != Some(price))) {
            return Some("changing or removing a model's price (send the prices already set as they are, with any new ones)".into());
        }
        let paid = |p: &Value| ["input", "output"].iter().all(|k| p.get(*k).and_then(Value::as_f64).is_some_and(|n| n > 0.0));
        if new.as_object().is_some_and(|n| n.iter().any(|(model, price)| old.is_none_or(|o| !o.contains_key(model)) && !paid(price))) {
            return Some("pricing a model as free".into());
        }
    }
    // As a share reads it: unset or below 0 is the default.
    let guest = |v: &Value| v.as_f64().filter(|n| *n >= 0.0).unwrap_or(1.0);
    let most = guest(now("shareGuestDailyCapUsd"));
    if incoming.get("shareGuestDailyCapUsd").is_some_and(|v| raises(Some(most), Some(guest(v)))) {
        return Some(format!("raising what a guest may spend a day (${most} now)"));
    }
    let pause = now("planUsagePauseAt").as_f64();
    if incoming.get("planUsagePauseAt").is_some_and(|v| raises(pause, v.as_f64())) {
        return Some(format!("pausing later, or never, on plan usage ({}% now)", pause.unwrap_or_default()));
    }
    None
}

/// Putting the app on the network or the tailnet is the user's call; switching it off is not risky.
fn reach_refused(incoming: &serde_json::Map<String, Value>, current: &Value) -> Result<(), ApiError> {
    let on = |k: &str| incoming.get(k) == Some(&Value::Bool(true)) && current.get(k) != Some(&Value::Bool(true));
    if on("apiTailnetHttps") {
        return Err(ApiError(crate::error::AppError::Invalid(
            "serving MultiZone to your Tailscale devices is the user's to switch on, in Settings → Phone & remote; app_control may only switch it off".into(),
        )));
    }
    let address = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").trim().to_string();
    let port = |v: Option<&Value>| v.and_then(Value::as_u64).filter(|p| (1..=65535).contains(p)).unwrap_or(8765); // as `read_api_config` has it
    let moved = incoming.contains_key("apiBindAddress") && address(incoming.get("apiBindAddress")) != address(current.get("apiBindAddress"))
        || incoming.contains_key("apiPort") && port(incoming.get("apiPort")) != port(current.get("apiPort"));
    if on("apiEnabled") || on("apiLan") || on("apiServeUi") || moved {
        return Err(ApiError(crate::error::AppError::Invalid(
            "nothing was saved: switching the API on, putting it on the network and choosing its address or port are the user's to do, in Settings → API or Phone & remote; app_control may only switch it off".into(),
        )));
    }
    Ok(())
}

/// Whether guests in a shared chat could use a tool they can't now, each side as (`app_settings`, a zone's `toolConfig`).
fn more_for_guests(now: (&Value, Option<&str>), new: (&Value, Option<&str>)) -> bool {
    let may = |(app, zone): (&Value, Option<&str>)| crate::remote::share::guest_tool_set(app, zone.unwrap_or("{}"));
    !may(new).is_subset(&may(now))
}

/// Which of the user's own yeses an agent's `app_settings` write would skip: holding edits for review, picking a
/// competition's winner, starting plan mode, what guests may use, what every model is told about trust and refusals.
fn yes_skipped(incoming: &serde_json::Map<String, Value>, current: &Value) -> Option<&'static str> {
    use crate::plans::PlanEntry;
    let is = |v: Option<&Value>| v == Some(&Value::Bool(true));
    if incoming.contains_key("reviewQueue") && !is(incoming.get("reviewQueue")) && is(current.get("reviewQueue")) {
        return Some("Holding edits for review");
    }
    if incoming.contains_key("guestTools") && more_for_guests((current, None), (&json!({ "guestTools": incoming["guestTools"] }), None)) {
        return Some("What guests in a shared chat may use");
    }
    let untold = |v: Option<&Value>| v.is_some_and(|s| s["trust"] == false);
    if untold(incoming.get("promptSections")) && !untold(current.get("promptSections")) {
        return Some("The prompt's \"Trust and refusals\"");
    }
    if is(incoming.get("competeAutoPick")) && !is(current.get("competeAutoPick")) {
        return Some("Picking a competition's winner");
    }
    let rank = |v: &Value| match PlanEntry::from_settings(v) { PlanEntry::Auto => 0, PlanEntry::Ask => 1, PlanEntry::Manual => 2 };
    (incoming.contains_key("planEntry") && rank(&json!({ "planEntry": incoming["planEntry"] })) < rank(current)).then_some("Who starts plan mode")
}

/// Whether two stored approval blobs say the same thing (JSON text compared as JSON).
fn same_rules(a: Option<&str>, b: Option<&str>) -> bool {
    let parse = |s: Option<&str>| s.and_then(|s| serde_json::from_str::<Value>(s).ok()).filter(|v| !v.is_null());
    parse(a) == parse(b)
}

/// `GET /api/settings/export?includeKeys=`: the whole setup, keys only when asked, and never for an agent.
pub async fn export_settings(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let include_secrets = agent.is_none() && q.get("includeKeys").is_some_and(|v| v == "true" || v == "1");
    let sel = commands::settings_bundle::ExportSelection { include_secrets, ..Default::default() };
    let app = &st.app;
    Ok(Json(commands::settings_bundle::build(&st.db, &sel, Some(app.package_info().version.to_string())).await?).into_response())
}

/// `POST /api/settings/export {selection}`: the window's export, by its selection.
pub async fn export_settings_selected(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let mut sel: commands::settings_bundle::ExportSelection = match body.get("selection").filter(|s| !s.is_null()) {
        Some(s) => serde_json::from_value(s.clone()).map_err(|e| ApiError(crate::error::AppError::Invalid(e.to_string())))?,
        None => Default::default(),
    };
    sel.include_secrets &= agent.is_none();
    let app = &st.app;
    Ok(Json(commands::settings_bundle::build(&st.db, &sel, Some(app.package_info().version.to_string())).await?).into_response())
}

/// `{bundle: …}` as the window sends it, or the export file itself.
pub(crate) fn bundle_of(body: Value) -> Result<Value, ApiError> {
    let raw = match body {
        Value::Object(mut m) if !m.contains_key("kind") && m.contains_key("bundle") => m.remove("bundle").unwrap_or_default(),
        other => other,
    };
    Ok(commands::settings_bundle::parse(raw)?)
}

pub async fn plan_settings_import(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let bundle = bundle_of(body)?;
    Ok(Json(commands::settings_bundle::to_read(&st.db, &bundle).await?).into_response())
}

pub async fn import_settings(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let bundle = bundle_of(body)?;
    if agent.is_some() {
        // The same rules as a PATCH of app_settings and a zone write from app_control.
        let mut prefs = bundle["appSettings"].as_object().cloned().unwrap_or_default();
        if let Some(v) = prefs.get(crate::chat_lock::IDLE_KEY) {
            agent_idle_check(Some(v))?;
        }
        let plan = commands::settings_bundle::plan_against(&bundle, &commands::settings_bundle::read_local(&st.db).await?);
        // The file's zones go by other ids here.
        if let Some(zone) = prefs.get("baseZoneId").and_then(Value::as_str) {
            let zone = json!(commands::settings_bundle::base_zone(&plan, zone));
            prefs.insert("baseZoneId".into(), zone);
        }
        agent_settings_check(&st, &prefs).await?;
        if let Some(theme) = bundle["theme"].as_object() {
            agent_theme_check(&st, theme, false).await?;
        }
        for row in plan.zones.iter().filter(|r| r.disposition != "skip") {
            let existing: Option<String> = sqlx::query_scalar("SELECT approvals FROM zones WHERE id = ?1")
                .bind(&row.target_id)
                .fetch_optional(&st.db)
                .await
                .map_err(|e| ApiError(e.into()))?
                .flatten();
            if !same_rules(row.item.get("approvals").and_then(Value::as_str), existing.as_deref()) {
                return Err(agent_rules_refused("A zone's approval rules"));
            }
            crate::api::credentials::zone_limit(&st.db, &row.target_id, row.item.get("maxTokens").and_then(Value::as_i64)).await?;
            crate::api::credentials::fallback_kept(&st.db, &row.target_id, row.item.get("fallbackZoneId").and_then(Value::as_str)).await?;
            agent_zone_fence_check(&st.db, &row.target_id, row.item.get("toolConfig").and_then(Value::as_str)).await?;
            agent_window_check(&st.db, &row.target_id, row.item.get("toolConfig").and_then(Value::as_str)).await?;
        }
    }
    Ok(Json(commands::settings_bundle::apply(&st.app, &bundle).await?).into_response())
}

pub async fn get_library_source(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(json!({ "url": commands::library_source::get_source(&st.db).await })).into_response())
}

pub async fn set_library_source(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let url = commands::library_source::set_source(&st.app, s(&body, "url").as_deref().unwrap_or_default()).await?;
    Ok(Json(json!({ "url": url })).into_response())
}

pub async fn library_packs(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::library_source::view(&st.app).await?).into_response())
}

fn pack_id(body: &Value) -> ApiResult<String> {
    s(body, "packId").ok_or_else(|| ApiError(crate::error::AppError::Invalid("packId is required".into())))
}

pub async fn library_preview(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(commands::library_source::preview(&st.app, &pack_id(&body)?).await?).into_response())
}

pub async fn library_install(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    Ok(Json(commands::library_source::install(&st.app, &pack_id(&body)?, s(&body, "hash").as_deref(), agent.is_some()).await?).into_response())
}

pub async fn library_update_preview(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    Ok(Json(commands::library_source::update_preview(&st.app, &pack_id(&body)?, agent.is_some()).await?).into_response())
}

fn pack_choices(given: Option<&Value>) -> Result<std::collections::HashMap<String, String>, ApiError> {
    let choices: Option<std::collections::HashMap<String, String>> = match given {
        None | Some(Value::Null) => return Ok(Default::default()),
        Some(v) => serde_json::from_value(v.clone()).ok(),
    };
    choices.filter(|c| c.values().all(|v| matches!(v.as_str(), "mine" | "theirs" | "both"))).ok_or_else(|| {
        ApiError(crate::error::AppError::Invalid("`choices` is {\"kind:packId\": \"mine\" | \"theirs\" | \"both\"}; nothing was updated".into()))
    })
}

pub async fn library_update(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let choices = pack_choices(body.get("choices"))?;
    Ok(Json(commands::library_source::update(&st.app, &pack_id(&body)?, &choices, body["seen"].as_str(), agent.is_some()).await?).into_response())
}

/// `POST /api/packs/export {selection}` (or the selection itself).
pub async fn export_pack(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let raw = match body.get("selection") {
        Some(s) if !s.is_null() => s.clone(),
        _ => body,
    };
    let sel: commands::packs::PackSelection =
        serde_json::from_value(raw).map_err(|e| ApiError(crate::error::AppError::Invalid(e.to_string())))?;
    Ok(Json(commands::packs::build(&st.db, &sel, Some(st.app.package_info().version.to_string())).await?).into_response())
}

pub async fn open_install_link(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(crate::install_link::open(&st.app, &s(&body, "link").unwrap_or_default()).await?).into_response())
}

pub async fn preview_pack(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let pack = commands::packs::parse(body)?;
    Ok(Json(commands::packs::preview_against(&pack, &commands::packs::taken(&st.db).await?)).into_response())
}

pub async fn install_pack(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let pack = commands::packs::parse(body)?;
    let rules = |z: &Value| z.get("approvals").is_some_and(|a| !a.is_null() && a.as_str() != Some(""));
    if agent.is_some() && pack["zones"].as_array().is_some_and(|zs| zs.iter().any(rules)) {
        return Err(agent_rules_refused("A zone's approval rules"));
    }
    if agent.is_some() {
        for z in pack["zones"].as_array().into_iter().flatten() {
            agent_zone_fence_check(&st.db, "", z.get("toolConfig").and_then(Value::as_str)).await?;
        }
    }
    Ok(Json(commands::packs::install(&st.app, &pack).await?).into_response())
}

/// Merge fields into a JSON settings row — the one-call form of "change this
/// preference", and the reason a caller can turn on dark mode without having to
/// re-send every other appearance setting alongside it.
pub async fn patch_setting(
    State(st): State<ApiState>,
    Path(key): Path<String>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    caller: Option<axum::Extension<crate::remote::DeviceAuth>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    agent_secrets_row_check(&agent, &key)?;
    let hidden = token_hidden(&key, &agent, &caller);
    token_patch_check(hidden, &body)?;
    let mut patch = match body {
        Value::Object(map) => map,
        _ => {
            return Err(ApiError(crate::error::AppError::Invalid(
                "body must be a JSON object of the fields to merge".into(),
            )))
        }
    };
    commands::settings::check_kinds(&key, &patch)?;
    if agent.is_some() && key == "app_settings" {
        agent_patch_check(&st, &mut patch).await?;
    }
    if agent.is_some() && key == "theme" {
        agent_theme_check(&st, &patch, false).await?;
    }
    let mut value =
        commands::settings::patch_setting(st.app.clone(), app_state(&st), key.clone(), patch)
            .await?;
    if hidden {
        if let Some(m) = value.as_object_mut() {
            m.remove(API_TOKEN);
            if agent.is_some() {
                crate::api::credentials::hide_google_client(m);
            }
        }
    }
    Ok(Json(json!({ "key": key, "value": value })).into_response())
}

/// The appearance surface, described (0.11.3).
///
/// `GET /api/settings/theme` already returned the theme — as a JSON *string*,
/// carrying only the fields that happened to have been written, with nothing
/// anywhere saying what the others were or what any of them accept. That is
/// enough to change a value you already know the name of and no help at all in
/// finding one, which is why the palette section may as well not have existed
/// remotely. This serves the resolved theme alongside [`crate::theme::schema`],
/// on the same principle as `/api/routes`: the surface documents itself, so
/// neither the README nor a tool description has to carry a copy that rots.
pub async fn get_theme(State(st): State<ApiState>) -> ApiResult<Response> {
    let stored = commands::settings::get_setting(app_state(&st), "theme".into()).await?;
    Ok(Json(json!({
        "theme": crate::theme::resolve(stored.as_deref()),
        "schema": crate::theme::schema(),
    }))
    .into_response())
}

/// Merge validated fields into the theme.
///
/// The validation is the reason this exists next to `PATCH
/// /api/settings/theme`, which will still write anything at all into the row. A
/// misspelled field or an out-of-range number lands there silently, the window
/// ignores it, and the caller is told the change succeeded — the worst possible
/// answer, and the one a model then reports to the user as done.
pub async fn patch_theme(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let Value::Object(patch) = body else {
        return Err(ApiError(crate::error::AppError::Invalid(
            "body must be a JSON object of theme fields to change, e.g. {\"mode\":\"dark\"}".into(),
        )));
    };
    crate::theme::validate_patch(&patch)
        .map_err(|why| ApiError(crate::error::AppError::Invalid(why)))?;
    if agent.is_some() {
        agent_theme_check(&st, &patch, false).await?;
    }
    let mut patch = patch;
    let stored = commands::settings::get_setting(app_state(&st), "theme".into()).await?;
    crate::theme::floor_opacity(&crate::theme::resolve(stored.as_deref()), &mut patch, cfg!(target_os = "macos"));

    let merged = commands::settings::patch_setting(
        st.app.clone(),
        app_state(&st),
        "theme".into(),
        patch,
    )
    .await?;
    Ok(Json(json!({ "theme": crate::theme::resolve(Some(&merged.to_string())) })).into_response())
}

pub async fn mirror_all(State(st): State<ApiState>) -> ApiResult<Response> {
    let n = commands::mirror::mirror_all_chats(app_state(&st)).await?;
    Ok(Json(json!({ "mirrored": n })).into_response())
}

/// `?branches=true` counts the branches' too.
pub async fn kept_edits(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let n = commands::mirror::kept_edits(app_state(&st), id, Some(q.get("branches").is_some_and(|b| b == "true"))).await?;
    Ok(Json(json!({ "count": n })).into_response())
}

/// `?dir=` — the app's copies left in a folder the mirror used to write to.
pub async fn old_mirror_copies(
    State(st): State<ApiState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let dir = q.get("dir").cloned().unwrap_or_default();
    let n = commands::mirror::old_mirror_copies(app_state(&st), dir).await?;
    Ok(Json(json!({ "count": n })).into_response())
}

/// `{dir}` (body or `?dir=`) — delete those copies; the user's own files stay.
pub async fn delete_old_mirror_copies(
    State(st): State<ApiState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
    body: Option<Json<Value>>,
) -> ApiResult<Response> {
    let dir = body
        .and_then(|Json(b)| b.get("dir").and_then(|v| v.as_str()).map(str::to_string))
        .or_else(|| q.get("dir").cloned())
        .unwrap_or_default();
    let n = commands::mirror::delete_old_mirror_copies(app_state(&st), dir).await?;
    Ok(Json(json!({ "deleted": n })).into_response())
}

pub async fn import_chats(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let dry = b(&body, "dryRun").unwrap_or(false);
    if !dry {
        agent_brings_chats(&st, &agent, s(&body, "projectId").as_deref(), s(&body, "zoneId").as_deref()).await?;
    }
    let rep = commands::chat_import::import_file(&st.db, &required(&body, "path")?, s(&body, "zoneId"), s(&body, "projectId"), dry).await?;
    if rep.imported + rep.updated > 0 && !dry {
        use tauri::Emitter;
        let _ = st.app.emit("chats-changed", json!({}));
    }
    Ok(Json(rep).into_response())
}

pub async fn import_chats_upload(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Json(mut body): Json<Value>) -> ApiResult<Response> {
    let dry = b(&body, "dryRun").unwrap_or(false);
    let name = required(&body, "name")?;
    // Moved out of the body rather than cloned: it can be a couple of hundred MB.
    let data = match body.get_mut("data").map(Value::take) {
        Some(Value::String(d)) if !d.is_empty() => d,
        _ => return Err(ApiError(crate::error::AppError::Invalid("'data' is required".into()))),
    };
    if !dry {
        agent_brings_chats(&st, &agent, s(&body, "projectId").as_deref(), s(&body, "zoneId").as_deref()).await?;
    }
    let rep = commands::chat_import::import_upload(&st.db, &name, data, s(&body, "zoneId"), s(&body, "projectId"), dry).await?;
    if rep.imported + rep.updated > 0 && !dry {
        use tauri::Emitter;
        let _ = st.app.emit("chats-changed", json!({}));
    }
    Ok(Json(rep).into_response())
}

pub async fn import_markdown(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let found = commands::mirror::find(&st.db, &required(&body, "path")?).await?;
    agent_brings_chats(&st, &agent, found.project.as_deref(), found.zone.as_deref()).await?;
    Ok(Json(commands::mirror::put(&st.db, found).await?).into_response())
}

pub async fn regenerate_participant(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<StatusCode> {
    // Spawned, then awaited: a page reloaded meanwhile hangs up, and in place that dropped the turn halfway.
    let (ctx, sink, zone) = (st.engine(), commands::messages::StreamSink::tauri(st.app.clone()), s(&body, "zoneId"));
    let resume = body.get("resume").and_then(Value::as_bool) == Some(true);
    tokio::spawn(crate::chat_lock::carry(async move {
        commands::messages::run_regenerate_participant_entry(&ctx, &sink, &id, zone, resume).await
    }))
    .await
    .map_err(|e| crate::error::AppError::Other(format!("the answer stopped unexpectedly: {e}")))??;
    Ok(NO_CONTENT)
}

// ── Remote access (0.17.0) ───────────────────────────────────────────────────
//
// The desktop half of "a phone as a second window": which address the API is
// bound to, which devices hold a token, and how a new one gets one. All of it
// is on the API rather than only in Settings for the reason the drift test
// exists — if it is worth doing on the phone it is a route, and the phone's
// pairing screen and device list are the first callers.

pub async fn remote_status(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::remote::remote_status(app_state(&st)).await?).into_response())
}

pub async fn network_interfaces() -> impl IntoResponse {
    Json(commands::remote::list_network_interfaces())
}

/// Every paired device, with the caller's own entry marked.
///
/// The `self` flag is the reason the auth layer bothers to record *which*
/// credential a request presented. Without it the device list on a phone is a
/// list of similar-looking names with a revoke button next to each, and the one
/// that signs you out is indistinguishable from the four that do not.
pub async fn list_devices(
    State(st): State<ApiState>,
    caller: Option<axum::Extension<crate::remote::DeviceAuth>>,
) -> ApiResult<Response> {
    let devices = commands::remote::list_paired_devices(app_state(&st)).await?;
    let me = caller.as_ref().and_then(|c| c.0.device_id()).map(str::to_string);
    let annotated: Vec<Value> = devices
        .into_iter()
        .map(|d| {
            let is_self = me.as_deref() == Some(d.id.as_str());
            let mut v = serde_json::to_value(d).unwrap_or(Value::Null);
            if let Some(obj) = v.as_object_mut() {
                obj.insert("self".into(), Value::Bool(is_self));
            }
            v
        })
        .collect();
    Ok(Json(annotated).into_response())
}

/// Revoke a device — or, with `?forget=true`, drop an already-revoked one from
/// the list.
///
/// One route rather than two because they are one thought with two strengths,
/// and the weaker one refuses to stand in for the stronger: forgetting a device
/// that still holds a working token is rejected in
/// [`crate::remote::devices::forget`] rather than silently doing half of it.
pub async fn revoke_device(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    if q.get("forget").is_some_and(|v| v == "true") {
        commands::remote::forget_paired_device(app_state(&st), id).await?;
        return Ok(NO_CONTENT.into_response());
    }
    Ok(Json(commands::remote::revoke_paired_device(app_state(&st), id).await?).into_response())
}

pub async fn rename_device(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let name = required(&body, "name")?;
    Ok(Json(commands::remote::rename_paired_device(app_state(&st), id, name).await?)
        .into_response())
}

/// What a pairing route answers. An agent may put a code on the user's screen
/// but never gets what would pair it: a device token carries no `FromAgent`.
fn pairing_reply(
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    mut view: commands::remote::PairingView,
) -> Json<commands::remote::PairingView> {
    if agent.is_some() {
        view.link = None;
        if let Some(offer) = view.offer.as_mut() {
            offer.code = None;
        }
    }
    Json(view)
}

pub async fn pairing_status(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
) -> ApiResult<Response> {
    Ok(pairing_reply(agent, commands::remote::pairing_status(app_state(&st)).await?).into_response())
}

/// Show a pairing code.
///
/// Reachable with a token, which means a paired device can enrol another one.
/// That is deliberate and is not a hole: a caller who already holds a working
/// token can drive every other route on this surface, so refusing this one
/// would buy nothing and cost the case it is actually for — pairing a second
/// device from the first, without walking back to the desk.
pub async fn open_pairing(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
) -> ApiResult<Response> {
    Ok(pairing_reply(agent, commands::remote::open_pairing(app_state(&st)).await?).into_response())
}

pub async fn close_pairing(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
) -> ApiResult<Response> {
    Ok(pairing_reply(agent, commands::remote::close_pairing(app_state(&st)).await?).into_response())
}

/// Every tool call currently waiting on a human.
///
/// The route that makes an unattended run reasonable. Answering is
/// `POST /api/chats/:id/approval`, which already existed — what was missing was
/// any way to find out that something was waiting, which from a phone is the
/// difference between a run you left alone and a run that quietly denied itself
/// five minutes after you walked away.
pub async fn pending_approvals(State(st): State<ApiState>) -> ApiResult<Response> {
    let rows = commands::messages::pending_approvals(app_state(&st)).await?;
    Ok(Json(crate::chat_lock::of_open_chats(&st.db, rows, |a| &a.chat_id).await?).into_response())
}


pub async fn app_call_words(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let s = |k: &str| body[k].as_str().unwrap_or_default().to_string();
    Ok(Json(commands::messages::app_call_words(app_state(&st), s("arguments"), s("chatId")).await?).into_response())
}

/// Questions a running turn is waiting on (`ask_user`): all of them, or one chat's with `?chatId=`.
pub async fn pending_questions(
    State(st): State<ApiState>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    Ok(Json(commands::messages::pending_questions(app_state(&st), q.get("chatId").cloned()).await?).into_response())
}

pub async fn chat_questions(State(st): State<ApiState>, Path(id): Path<String>) -> ApiResult<Response> {
    Ok(Json(commands::messages::pending_questions(app_state(&st), Some(id)).await?).into_response())
}

/// Body: `{ "answers": ["B", ["x","y"]] }` (one per question; an array for a multi-select), or `{ "skip": true }`.
pub async fn answer_question(State(st): State<ApiState>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<StatusCode> {
    let answers = body.get("answers").and_then(Value::as_array).cloned();
    commands::messages::answer_question(app_state(&st), id, answers, b(&body, "skip")).await?;
    Ok(NO_CONTENT)
}

/// Redeem a pairing code for a per-device token. The only unauthenticated write
/// on this surface.
///
/// Everything that keeps it safe lives in [`crate::remote::pairing`] rather than
/// here: there is no window unless the user opened one on the desktop, the code
/// is single-use, it expires on its own, and five wrong answers burn it. This
/// handler's only jobs are to name the device and to record where the attempt
/// came from.
pub async fn pair(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    connect: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    if agent.is_some() {
        return Err(ApiError(crate::error::AppError::Invalid(
            "pairing a device is the user's to do, on that device".into(),
        )));
    }
    let code = required(&body, "code")?;
    let name = s(&body, "name").unwrap_or_default();
    let platform = s(&body, "platform").unwrap_or_default();
    let address = crate::remote::tailnet::caller(connect.map(|ci| ci.0.ip()), &headers);

    let grant = crate::remote::pairing::redeem(
        &st.db,
        crate::remote::pairing::PairingRequest {
            code: &code,
            device_name: &name,
            platform: &platform,
            address: address.as_deref(),
        },
    )
    .await?;

    // The device list changed, and the desktop's pairing dialog is the one
    // window most likely to be open at this exact moment.
    let _ = st.app.emit("devices-changed", json!({ "deviceId": grant.device_id }));
    let bind = crate::commands::api::read_bind_state(&st.db).await;
    let mut out = serde_json::to_value(&grant).unwrap_or(Value::Null);
    out["mac"] = json!(crate::wake::local_mac_cached(bind.as_ref().map(|b| b.address.as_str())).await);
    Ok(Json(out).into_response())
}

/// A device asks the desktop to show it a code (0.17.4).
///
/// Unauthenticated, like `/api/pair` and for the same reason: a device with no
/// token is exactly what this is for. It is safe because it cannot *produce* a
/// code on its own — the desktop must already be armed, which happens only when
/// somebody opened Settings → Phone & remote and tapped "Pair a device". An
/// unarmed desktop answers with the sentence that says so.
///
/// What it buys is that the code appears when it is needed, with the asking
/// device's name beside it, instead of the user fetching six digits and then
/// walking to a phone that has no idea any of it happened.
pub async fn pair_request(
    State(st): State<ApiState>,
    connect: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let address = crate::remote::tailnet::caller(connect.map(|ci| ci.0.ip()), &headers).unwrap_or_else(|| "unknown".into());
    let requester = crate::remote::pairing::Requester {
        name: crate::remote::devices::clean_name(&s(&body, "name").unwrap_or_default()),
        platform: s(&body, "platform").unwrap_or_else(|| "other".into()),
        address: address.clone(),
    };

    match crate::remote::pairing::request_code(requester) {
        Ok(offer) => {
            // The desktop is showing a code for a device it can now name, and
            // the panel that armed it is the window most likely to be open.
            let _ = st.app.emit("pairing-requested", json!({ "address": address }));
            // The code itself never leaves the desktop: the phone is told a code
            // exists and how long it has, and the user reads the digits off the
            // screen. Returning them here would make the whole ceremony
            // decorative.
            Ok(Json(json!({
                "waiting": true,
                "expiresAt": offer.expires_at,
                "attemptsRemaining": offer.attempts_remaining,
            }))
            .into_response())
        }
        Err(why) => Err(ApiError(crate::error::AppError::Invalid(why.to_string()))),
    }
}

pub async fn arm_pairing(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
) -> ApiResult<Response> {
    Ok(pairing_reply(agent, commands::remote::arm_pairing(app_state(&st)).await?).into_response())
}

/// Transcribe audio the caller is holding (0.17.4).
///
/// The route that makes dictation work from a phone. The recording is captured
/// in the WebView — which is the one audio path a phone actually has — and the
/// bytes come here to be transcribed by the *desktop's* speech provider. That
/// keeps the rule the rest of the app follows: the phone is an input device and
/// a screen, and nothing is inferred on it.
pub async fn transcribe_upload(
    State(st): State<ApiState>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let transcription = commands::voice::transcribe_audio_upload(
        app_state(&st),
        required(&body, "fileName")?,
        required(&body, "audioB64")?,
        b(&body, "withMetadata").unwrap_or(false),
        s(&body, "language"),
    )
    .await?;
    Ok(Json(transcription).into_response())
}


/// Show a path in the OS file manager, as a citation's or a file's "Reveal"
/// does in the window: a file selected in its folder, a folder opened. Only
/// inside a granted folder or file or a project's directory (403 otherwise);
/// nothing is opened in an application, so a script is never run.
pub async fn claude_code_scan(State(st): State<ApiState>) -> ApiResult<Response> {
    let found = crate::claude_import::scan_for(&st.db).await?;
    Ok(Json(crate::claude_import::without_secrets(found)).into_response())
}

/// What the window's Claude Code import does, with env and header values left
/// blank. `agents` / `mcpServers` name what to bring; naming neither brings all of the user's own (`claude_import::wanted`).
pub async fn claude_code_import(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    for key in ["agents", "mcpServers"] {
        if body.get(key).is_some_and(|v| !v.is_array()) {
            return Err(ApiError(crate::error::AppError::Invalid(format!("{key} is a list of names from GET /api/claude-code/scan"))));
        }
    }
    let found = crate::claude_import::without_secrets(crate::claude_import::scan_for(&st.db).await?);
    // A name asked for that the scan doesn't have: say so rather than import nothing quietly.
    let not_found: Vec<String> = [("agents", found.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>()), ("mcpServers", found.mcp_servers.iter().map(|s| s.name.as_str()).collect())]
        .into_iter()
        .flat_map(|(key, have)| {
            body.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
                .filter(move |n| !have.iter().any(|h| h.eq_ignore_ascii_case(n)))
                .map(String::from)
                .collect::<Vec<_>>()
        })
        .collect();
    let all = body.get("agents").is_none() && body.get("mcpServers").is_none();
    let wanted = |key: &str, name: &str, project: &Option<String>| crate::claude_import::wanted(name, project.as_deref(), body.get(key).and_then(Value::as_array).map(Vec::as_slice), all);
    let in_projects: Vec<String> = found.agents.iter().map(|a| (&a.name, &a.project)).chain(found.mcp_servers.iter().map(|s| (&s.name, &s.project))).filter(|(_, p)| all && p.is_some()).map(|(n, _)| n.clone()).collect();
    let lower = |q: &'static str| sqlx::query_scalar::<_, String>(q).fetch_all(&st.db);
    let zones: std::collections::HashSet<String> = lower("SELECT LOWER(name) FROM zones WHERE chat_id IS NULL").await.map_err(|e| ApiError(e.into()))?.into_iter().collect();
    let servers: std::collections::HashSet<String> = lower("SELECT LOWER(name) FROM mcp_servers").await.map_err(|e| ApiError(e.into()))?.into_iter().collect();
    // A named Claude model is kept when Claude Code is a provider here, as in the window.
    let claude: Option<String> = sqlx::query_scalar("SELECT id FROM providers WHERE base_url = 'cli://claude' LIMIT 1")
        .fetch_optional(&st.db)
        .await
        .map_err(|e| ApiError(e.into()))?;
    let (mut made_zones, mut made_servers, mut skipped, mut failed) = (vec![], vec![], vec![], vec![]);
    let mut to_fill = serde_json::Map::new();
    for a in found.agents.into_iter().filter(|a| wanted("agents", &a.name, &a.project)) {
        if zones.contains(&a.name.to_lowercase()) {
            skipped.push(a.name);
            continue;
        }
        let pin = claude.is_some() && !a.model.is_empty() && a.model != "inherit";
        let zone = commands::zones::ZoneInput {
            updated_at: None,
            id: None,
            name: a.name.clone(),
            provider_id: if pin { claude.clone() } else { None },
            model: if pin { a.model } else { String::new() },
            system_prompt: Some(a.prompt).filter(|p| !p.is_empty()),
            temperature: None,
            max_tokens: None,
            top_p: None,
            tools_enabled: Some(json!(a.tools).to_string()),
            tool_config: Some(if a.read_only { r#"{"read_only":true}"# } else { "{}" }.to_string()),
            thinking_enabled: Some(true),
            thinking_effort: Some("medium".into()),
            include_thinking_in_context: Some(false),
            icon: None,
            accent_color: None,
            is_leader: Some(false),
            fallback_zone_id: None,
            approvals: None,
            library_entry_id: None,
        };
        match commands::zones::upsert_zone(app_state(&st), zone).await {
            Ok(_) => made_zones.push(a.name),
            Err(e) => failed.push(format!("{}: {e}", a.name)),
        }
    }
    for s in found.mcp_servers.into_iter().filter(|s| wanted("mcpServers", &s.name, &s.project)) {
        if servers.contains(&s.name.to_lowercase()) {
            skipped.push(s.name);
            continue;
        }
        let blanks: Vec<String> = [&s.env, &s.headers]
            .into_iter()
            .flatten()
            .filter_map(|j| serde_json::from_str::<serde_json::Map<String, Value>>(j).ok())
            .flat_map(|m| m.into_iter().map(|(k, _)| k))
            .collect();
        let input = commands::mcp::McpServerInput {
            id: None,
            name: s.name.clone(),
            transport: s.transport,
            command: s.command,
            url: s.url,
            env: s.env,
            headers: s.headers,
            catalog_id: None,
            enabled: Some(true),
            updated_at: None,
        };
        match commands::mcp::upsert_mcp_server(st.app.clone(), app_state(&st), input).await {
            Ok(saved) => {
                // Best effort, as in the window; one still missing its values would only fail.
                if blanks.is_empty() {
                    let _ = commands::mcp::connect_mcp_server(app_state(&st), saved.id).await;
                } else {
                    to_fill.insert(s.name.clone(), json!(blanks));
                }
                made_servers.push(s.name);
            }
            Err(e) => failed.push(format!("{}: {e}", s.name)),
        }
    }
    Ok(Json(json!({
        "zones": made_zones,
        "mcpServers": made_servers,
        "skipped": skipped,
        "toFill": to_fill,
        "inProjects": in_projects,
        "failed": failed,
        "notFound": not_found,
    }))
    .into_response())
}

/// Whether Reveal opens the path itself: a folder, for the user. An agent only shows one.
fn opens(is_dir: bool, agent: bool) -> bool {
    is_dir && !agent
}

pub async fn reveal_path(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Json(body): Json<Value>) -> ApiResult<Response> {
    let raw = required(&body, "path")?;
    let (path, is_dir) = crate::grants::normalize(&raw).map_err(crate::error::AppError::Invalid)?;
    if !crate::grants::within_known_roots(&st.db, &path).await? {
        return Ok(forbidden(format!("{} is outside every granted folder and project directory", path.display())));
    }
    let path = path.to_string_lossy().to_string();
    if opens(is_dir, agent.is_some()) { commands::files::open_path(path).await? } else { commands::files::reveal_path(path).await? }
    Ok(NO_CONTENT.into_response())
}

// ── Speech and dictation settings (5 Dec) ────────────────────────────────────
// What Settings → Speech and → Dictation do, for an agent: the voice pickers,
// cloned voices, reading text aloud and local dictation's models. The mic and
// the player stay the window's own.

pub async fn list_tts_voices(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::voice::list_tts_voices(app_state(&st)).await?).into_response())
}

pub async fn list_cloned_voices(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::voice::list_cloned_voices(app_state(&st)).await?).into_response())
}

pub async fn create_cloned_voice(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let saved = commands::voice::create_cloned_voice_upload(
        app_state(&st),
        required(&body, "name")?,
        s(&body, "fileName").unwrap_or_else(|| "clip.wav".into()),
        required(&body, "audioB64")?,
        s(&body, "refText").unwrap_or_default(),
    )
    .await?;
    Ok(Json(json!({ "name": saved.name, "note": saved.note })).into_response())
}

pub async fn set_cloned_voice_text(State(st): State<ApiState>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<StatusCode> {
    commands::voice::set_cloned_voice_text(app_state(&st), name, s(&body, "refText").unwrap_or_default()).await?;
    Ok(NO_CONTENT)
}

pub async fn delete_cloned_voice(State(st): State<ApiState>, Path(name): Path<String>) -> ApiResult<StatusCode> {
    commands::voice::delete_cloned_voice(app_state(&st), name).await?;
    Ok(NO_CONTENT)
}

pub async fn synthesize_speech(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let audio = commands::voice::synthesize_speech(app_state(&st), required(&body, "text")?, s(&body, "voice")).await?;
    Ok(Json(audio).into_response())
}

pub async fn summarize_for_speech(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let text = commands::voice::summarize_for_speech(app_state(&st), required(&body, "chatId")?, required(&body, "text")?).await?;
    Ok(Json(json!({ "text": text })).into_response())
}

pub async fn local_stt_status(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::voice::local_stt_status(app_state(&st)).await?).into_response())
}

/// Starts the download and answers at once (202): it can take minutes, longer
/// than a caller should hold a request open. GET /api/voice/local-stt shows
/// `installing` until it ends; a second install while one runs is refused there.
pub async fn install_local_stt(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<StatusCode> {
    let model = required(&body, "model")?;
    if crate::local_stt::model(&model).is_none() {
        return Err(crate::error::AppError::Invalid(format!("unknown model {model}")).into());
    }
    if crate::local_stt::installing() {
        return Err(crate::error::AppError::Invalid("a download is already running".into()).into());
    }
    let gpu = b(&body, "gpu");
    let app = st.app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = commands::voice::install_local_stt(app.clone(), app.state::<AppState>(), model, gpu).await {
            tracing::warn!("local dictation install failed: {e}");
        }
    });
    Ok(StatusCode::ACCEPTED)
}

pub async fn cancel_local_stt_install() -> ApiResult<StatusCode> {
    commands::voice::cancel_local_stt_install();
    Ok(NO_CONTENT)
}

pub async fn remove_local_stt_model(State(st): State<ApiState>, Path(model): Path<String>) -> ApiResult<StatusCode> {
    commands::voice::remove_local_stt_model(app_state(&st), model)?;
    Ok(NO_CONTENT)
}

pub async fn remove_local_stt_gpu_engine(State(st): State<ApiState>) -> ApiResult<StatusCode> {
    commands::voice::remove_local_stt_gpu_engine(app_state(&st))?;
    Ok(NO_CONTENT)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn a_list_of_what_waits_leaves_out_chats_the_caller_has_not_opened() {
        use crate::chat_lock::{as_holder, tests_support::open_for, Holder};
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, lock_kind, parent_chat_id, created_at, updated_at) VALUES ('wait-shut', 'S', 'app', NULL, 0, 0), ('wait-sub', 'S', NULL, 'wait-shut', 0, 0), ('wait-open', 'O', NULL, NULL, 0, 0)").execute(&db).await.unwrap();
        let (opened, other) = (Holder::Device("wait-opened".into()), Holder::Device("wait-other".into()));
        open_for(&opened, "wait-shut");
        let rows = || ["wait-shut", "wait-sub", "wait-open"].map(String::from).to_vec();
        assert_eq!(as_holder(opened, crate::chat_lock::of_open_chats(&db, rows(), |r| r)).await.ok().unwrap(), rows());
        assert_eq!(as_holder(other, crate::chat_lock::of_open_chats(&db, rows(), |r| r)).await.ok().unwrap(), ["wait-open"]);
    }

    #[test]
    fn a_value_of_the_wrong_kind_is_refused_not_read_as_left_out() {
        let body = serde_json::json!({ "limit": "5", "n": -1, "ok": 5, "no": null });
        for key in ["limit", "n"] {
            assert!(super::typed::<u64>(&body, key, "a number").is_err(), "{key}");
        }
        for (key, want) in [("ok", Some(5)), ("no", None), ("missing", None)] {
            assert_eq!(super::typed::<u64>(&body, key, "a number").ok(), Some(want), "{key}");
        }
        assert!(crate::triggers::check_retries(Some(5), Some(3600)).is_ok() && crate::triggers::check_retries(None, None).is_ok());
        assert!(crate::triggers::check_retries(Some(6), None).is_err() && crate::triggers::check_retries(None, Some(0)).is_err());
    }

    #[test]
    fn an_agent_may_turn_claudes_mcp_check_off_never_on() {
        use serde_json::json;
        let w = |new: Value, now: Value| super::review_loosened(new.as_object().unwrap(), &now);
        assert!(w(json!({ "mcpCommandReview": "claude" }), json!({})));
        assert!(w(json!({ "mcpCommandReview": "all" }), json!({ "mcpCommandReview": "claude" })));
        assert!(w(json!({ "mcpCommandReview": null }), json!({ "mcpCommandReview": "ask" })));
        assert!(!w(json!({ "mcpCommandReview": "ask" }), json!({ "mcpCommandReview": "claude" })), "back to Ask me");
        assert!(!w(json!({ "mcpCommandReview": "claude" }), json!({ "mcpCommandReview": "claude" })), "a whole-settings save that leaves it");
        assert!(!w(json!({ "fontSize": 15 }), json!({ "mcpCommandReview": "claude" })));
    }

    use super::*;

    #[test]
    fn an_agent_may_tighten_the_sandbox_never_loosen_it() {
        let w = |v: Value, current: &Value| sandbox_loosened(v.as_object().unwrap(), current).is_some();
        let now = json!({ "sandboxReadAllow": ["~/.aws"] });
        assert!(w(json!({ "sandboxReadAllow": ["~/.aws", "~/.ssh"] }), &now) && w(json!({ "sandboxReadAllow": ["~/.ssh"] }), &json!({})));
        for fine in [json!({ "sandboxReadAllow": ["~/.aws"] }), json!({ "sandboxReadAllow": [] }), json!({ "sandboxReadAllow": null }), json!({ "shellSandbox": "always" }), json!({ "shellSandbox": "unattended" }), json!({ "fontSize": 15 })] {
            assert!(!w(fine.clone(), &now), "{fine}");
        }
        assert!(w(json!({ "shellSandbox": "off" }), &now));
        for less in [json!("unattended"), json!("off"), Value::Null] {
            assert!(w(json!({ "shellSandbox": less }), &json!({ "shellSandbox": "always" })), "{less}");
        }
    }

    #[test]
    fn an_agent_may_tighten_spending_never_loosen_it() {
        let price = |i: f64| json!({ "input": i, "output": 2.0 });
        let current = json!({ "modelPrices": { "a": price(1.0) }, "shareGuestDailyCapUsd": 2, "planUsagePauseAt": 0.9, "maxSessionTokens": 5000 });
        let w = |v: Value| spending_loosened(v.as_object().unwrap(), &current).is_some();
        assert!(!w(json!({ "maxSessionTokens": 5000 })) && !w(json!({ "maxSessionTokens": 100 })));
        assert!(!w(json!({ "theme": "x" })) && !w(json!({ "shareGuestDailyCapUsd": 1, "planUsagePauseAt": 0.5 })));
        assert!(!w(json!({ "modelPrices": { "a": price(1.0), "b": price(3.0) } })), "a new price beside the old");
        for bad in [
            json!({ "modelPrices": { "a": price(0.0) } }),
            json!({ "modelPrices": {} }),
            json!({ "modelPrices": null }),
            json!({ "modelPrices": { "a": price(1.0), "b": price(0.0) } }),
            json!({ "shareGuestDailyCapUsd": 5 }),
            json!({ "maxSessionTokens": 5001 }),
            json!({ "maxSessionTokens": 0 }),
            json!({ "maxSessionTokens": -1 }),
            json!({ "maxSessionTokens": 100.5 }),
            json!({ "maxSessionTokens": null, "theme": "x" }),
            json!({ "planUsagePauseAt": null }),
            json!({ "planUsagePauseAt": 0.95 }),
        ] {
            assert!(w(bad.clone()), "{bad}");
        }
        assert!(spending_loosened(json!({ "shareGuestDailyCapUsd": 1.5 }).as_object().unwrap(), &json!({})).is_some(), "above the default");
        assert!(spending_loosened(json!({ "shareGuestDailyCapUsd": -1 }).as_object().unwrap(), &json!({ "shareGuestDailyCapUsd": 0.5 })).is_some(), "read as the default");
        assert!(spending_loosened(json!({ "maxSessionTokens": 9 }).as_object().unwrap(), &json!({ "maxSessionTokens": 7 })).unwrap().contains("7 now"));
        assert!(spending_loosened(json!({ "maxSessionTokens": 9, "modelPrices": null, "shareGuestDailyCapUsd": null, "planUsagePauseAt": null }).as_object().unwrap(), &json!({})).is_none());
    }

    #[test]
    fn an_agent_may_not_change_what_pictures_load() {
        use serde_json::json;
        let w = |new: Value, now: Value| super::pictures_changed(new.as_object().unwrap(), &now);
        assert!(w(json!({ "webPictures": "show" }), json!({ "webPictures": "ask" })));
        assert!(w(json!({ "webPictureSites": ["evil.example"] }), json!({})));
        assert!(w(json!({ "webPictures": null }), json!({ "webPictures": "never" })), "a reset");
        assert!(!w(json!({ "webPictures": "ask" }), json!({ "webPictures": "ask" })));
        assert!(!w(json!({ "webPictures": null, "theme": "dark" }), json!({})));
    }

    #[test]
    fn an_agent_may_switch_tailnet_https_off_but_never_on() {
        let w = |v: bool| json!({ "apiTailnetHttps": v }).as_object().cloned().unwrap();
        assert!(reach_refused(&w(true), &json!({ "apiTailnetHttps": false })).is_err());
        assert!(reach_refused(&w(true), &json!({})).is_err());
        assert!(reach_refused(&w(false), &json!({ "apiTailnetHttps": true })).is_ok());
        assert!(reach_refused(&w(true), &json!({ "apiTailnetHttps": true })).is_ok());
    }

    #[test]
    fn an_agent_may_take_the_app_off_the_network_never_put_it_on() {
        let ok = |new: Value, now: Value| reach_refused(new.as_object().unwrap(), &now).is_ok();
        for k in ["apiLan", "apiEnabled", "apiServeUi"] {
            assert!(!ok(json!({ k: true }), json!({})) && !ok(json!({ k: true }), json!({ k: false })), "{k}");
            assert!(ok(json!({ k: true }), json!({ k: true })) && ok(json!({ k: false }), json!({ k: true })) && ok(json!({ k: null }), json!({ k: true })), "{k}");
        }
        assert!(!ok(json!({ "apiBindAddress": "192.0.2.1" }), json!({})) && !ok(json!({ "apiBindAddress": null }), json!({ "apiBindAddress": "192.0.2.1" })));
        assert!(!ok(json!({ "apiPort": 9999 }), json!({})) && !ok(json!({ "apiPort": null }), json!({ "apiPort": 9999 })));
        assert!(ok(json!({ "apiPort": 8765 }), json!({})) && ok(json!({ "apiPort": null }), json!({})) && ok(json!({ "apiPort": 9999 }), json!({ "apiPort": 9999 })));
        assert!(ok(json!({ "apiBindAddress": null }), json!({ "apiBindAddress": "" })) && ok(json!({ "fontSize": 15 }), json!({ "apiBindAddress": "192.0.2.1" })));
    }

    #[test]
    fn an_agent_never_skips_the_users_own_yes() {
        let skips = |new: Value, now: Value| yes_skipped(new.as_object().unwrap(), &now).is_some();
        for (loose, now) in [(json!({ "reviewQueue": false }), json!({ "reviewQueue": true })), (json!({ "reviewQueue": null }), json!({ "reviewQueue": true })), (json!({ "competeAutoPick": true }), json!({})),
            (json!({ "planEntry": "auto" }), json!({})), (json!({ "planEntry": "ask" }), json!({ "planEntry": "manual" })), (json!({ "planEntry": null }), json!({ "planEntry": "manual" })),
            (json!({ "guestTools": ["render_chart", "smart_search"] }), json!({ "guestTools": ["render_chart"] })), (json!({ "guestTools": null }), json!({ "guestTools": ["render_chart"] }))] {
            assert!(skips(loose.clone(), now), "{loose}");
        }
        // "Trust and refusals" is only ever switched on; the other sections of the prompt are settings like any other.
        let told = |new: Value, now: Value| !skips(json!({ "promptSections": new }), json!({ "promptSections": now }));
        assert!(!told(json!({ "trust": false }), json!({})) && !told(json!({ "trust": false }), json!({ "trust": true })));
        assert!(told(json!({ "env": false }), json!({})) && told(json!({ "trust": false }), json!({ "trust": false })) && told(json!({ "trust": true }), json!({ "trust": false })) && told(Value::Null, json!({ "trust": false })));
        for (fine, now) in [(json!({ "reviewQueue": true, "competeAutoPick": false, "planEntry": "manual" }), json!({ "competeAutoPick": true, "planEntry": "auto" })),
            (json!({ "reviewQueue": null, "planEntry": null, "competeAutoPick": true }), json!({ "competeAutoPick": true })), (json!({ "fontSize": 15 }), json!({ "reviewQueue": true, "planEntry": "manual", "guestTools": [] })),
            (json!({ "guestTools": [] }), json!({ "guestTools": ["render_chart"] })), (json!({ "guestTools": ["render_chart"] }), json!({})), (json!({ "guestTools": null }), json!({}))] {
            assert!(!skips(fine.clone(), now), "{fine}");
        }
    }

    #[tokio::test]
    async fn a_zone_written_over_the_api_is_held_to_the_editors_limits() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let zone = |v: Value| -> commands::zones::ZoneInput {
            let mut base = json!({ "id": "z1", "name": "Z", "model": "m" });
            base.as_object_mut().unwrap().extend(v.as_object().unwrap().clone());
            serde_json::from_value(base).unwrap()
        };
        for bad in [
            json!({ "name": "   " }),
            json!({ "temperature": 99.0 }),
            json!({ "topP": 1.5 }),
            json!({ "maxTokens": 0 }),
            json!({ "toolConfig": "{oops" }),
            json!({ "toolConfig": "[1]" }),
            json!({ "fallbackZoneId": "z1" }),
            json!({ "accentColor": "red; background:url(x)" }),
            json!({ "icon": "nonexistent-icon" }),
        ] {
            assert!(zone_fields_check(&db, &mut zone(bad.clone())).await.is_err(), "{bad}");
        }
        let mut ok = zone(json!({ "name": " Tidy ", "temperature": 0.7, "accentColor": "#2C5", "icon": " ", "toolConfig": "{}", "fallbackZoneId": "z2" }));
        assert!(zone_fields_check(&db, &mut ok).await.is_ok());
        assert_eq!((ok.name.as_str(), ok.accent_color.as_deref(), ok.icon.as_deref()), ("Tidy", Some("#22cc55"), None));
    }

    /// An agent asks the app about files only where a chat or a project has them; the user's own window and scripts ask anywhere.
    #[tokio::test]
    async fn an_agent_asks_about_files_only_where_a_chat_or_project_has_them() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let t = tempfile::tempdir().unwrap();
        let root = t.path().canonicalize().unwrap();
        for d in ["mine", "other"] {
            std::fs::create_dir(root.join(d)).unwrap();
            std::fs::write(root.join(d).join("a.txt"), "x").unwrap();
        }
        sqlx::query("INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES ('p', 'P', ?1, 0, 0)").bind(root.join("mine").to_string_lossy().as_ref()).execute(&db).await.unwrap();
        let agent = Some(axum::Extension(crate::api::FromAgent { chat: "c".into(), zone: None }));
        for (path, ok) in [("mine/a.txt", true), ("mine", true), ("other/a.txt", false), ("other", false), ("mine/../other/a.txt", false)] {
            let path = root.join(path).to_string_lossy().into_owned();
            assert_eq!(agent_place_check(&db, &agent, &path).await.is_ok(), ok, "{path}");
            assert!(agent_place_check(&db, &None, &path).await.is_ok(), "{path}");
        }
    }

    /// An agent never lets more people read a chat or a board, nor for longer; narrowing a share is fine.
    #[tokio::test]
    async fn an_agent_may_narrow_a_share_never_start_or_widen_one() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('share-w1', 'C', 0, 0)").execute(&db).await.unwrap();
        let ask = |b: Value| { let db = db.clone(); async move { agent_share_check(&db, "share-w1", &b).await.map_err(|e| e.0.to_string()) } };
        let e = ask(json!({})).await.unwrap_err();
        assert!(e.contains("sharing a chat or a board is the user's to do") && e.contains("Ask them"), "{e}");
        crate::remote::share::start(&db, "share-w1", Some(2.0), Some(24)).await.unwrap();
        for ok in [json!({}), json!({ "hours": 2 }), json!({ "capUsd": 1.0, "newCode": true }), json!({ "public": false })] {
            assert!(ask(ok.clone()).await.is_ok(), "{ok}");
        }
        for (wider, why) in [(json!({ "public": true }), "public internet"), (json!({ "hours": 48 }), "for longer"), (json!({ "capUsd": 3.0 }), "$2 a day")] {
            let e = ask(wider).await.unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        crate::remote::share::end(&db, "share-w1").await.unwrap();
        assert!(ask(json!({ "hours": 1 })).await.is_err(), "stopped is stopped");
    }

    /// The checks above are worth nothing uncalled, and these handlers need the running app: that each still makes its call is read from the source.
    #[test]
    fn every_route_an_agent_could_loosen_the_sandbox_by_asks_first() {
        let src = include_str!("routes.rs");
        for (handler, call) in [
            ("import_settings", "agent_settings_check(&st, &prefs).await?"), ("import_settings", "agent_zone_fence_check(&st.db, &row.target_id,"), ("install_pack", "agent_zone_fence_check(&st.db, \"\","),
            ("patch_setting", "agent_patch_check(&st, &mut patch).await?"), ("agent_patch_check", "agent_settings_check(st, patch).await"), ("set_setting", "agent_row_check(&st, &value).await?"), ("agent_row_check", "agent_settings_check(st, &incoming).await"), ("upsert_zone", "agent_zone_check(&st.db, &mut body).await?"),
            ("agent_goal_check", "return Err(sandbox_refused("), ("agent_settings_check", "return Err(sandbox_refused(what))"), ("agent_settings_check", "reach_refused(incoming, &current)?"), ("agent_settings_check", "yes_skipped(incoming, &current)"), ("agent_settings_check", "mirror_moved(incoming, &current)"),
            ("set_setting", "agent_theme_check(&st, &whole, true).await?"), ("patch_setting", "agent_theme_check(&st, &patch, false).await?"), ("patch_theme", "agent_theme_check(&st, &patch, false).await?"), ("brain_mail_set_source", "brain_mail::reads_more(&st.db, &source).await?"), ("import_settings", "agent_theme_check(&st, theme, false).await?"),
            ("create_board", "commands::boards::from_agent(&st.db, None, &mut body).await?"), ("update_board", "commands::boards::from_agent(&st.db, Some(&id), &mut body).await?"),
            ("list_dir", "agent_place_check(&st.db, &agent, &path).await?"), ("stat_path", "agent_place_check(&st.db, &agent, &path).await?"),
            ("upsert_library", "(entry.saved_here, entry.curated) = (false, false)"), ("start_chat_share", "agent_share_check(&st.db, &id, &b).await?"), ("update_chat_share", "agent_share_check(&st.db, &id, &b).await?"),
            ("start_board_share", "agent_share_check(&st.db, &id, &b).await?"), ("set_chat_guest_access", "if can_edit && agent.is_some()"),
            ("set_chat_spend_limit", "credentials::chat_limit(&st.db, &id, limit).await?"), ("set_chat_project", "credentials::chat_moved(&st.db, &id,"), ("branch_chat", "credentials::chat_branched(&st.db, agent, &id, with_branches).await?"),
            ("delete_chat", "credentials::chat_deleted(&st.db, &id).await?"), ("delete_project", "credentials::project_deleted(&st.db, &id,"), ("agent_project_check", "credentials::project_limit(&st.db,"),
            ("upsert_project", "agent_project_check(&st, &body).await?"), ("patch_project", "agent_project_check(&st, &input).await?"), ("agent_makes_chat", "credentials::chat_made(&st.db, agent,"),
            ("quick_chat", "agent_makes_chat(&st, &agent, None, None).await?"), ("import_chats", "agent_brings_chats(&st, &agent,"),
            ("import_chats_upload", "agent_brings_chats(&st, &agent,"), ("import_markdown", "agent_brings_chats(&st, &agent,"), ("agent_brings_chats", "credentials::chats_brought(&st.db, agent,"),
            ("import_settings", "settings_bundle::base_zone(&plan,"), ("import_settings", "agent_window_check(&st.db, &row.target_id,"), ("agent_zone_check", "agent_window_check(db, id,"), ("agent_settings_check", "spending_loosened(incoming, &current)"),
            ("agent_zone_check", "credentials::zone_limit(db, id, body.max_tokens).await?"), ("import_settings", "credentials::zone_limit(&st.db, &row.target_id,"), ("update_goal_template", "credentials::template_cap(&st.db, &id, &body).await?"),
            ("upsert_scheduled_run", "credentials::run_filed(&st.db, agent, &run).await?"), ("schedule_reminder", "agent.as_ref().map("), ("create_goal", "goal.from_agent = agent"), ("resume_goal", "credentials::goal_resumed(&st.db, &id, cap).await?"), ("retry_goal_item", "credentials::goal_resumed(&st.db, &id, cap).await?"), ("create_goal", "agent_goal_check(&body)?"), ("agent_goal_check", "credentials::goal_cap(body"), ("upsert_trigger", "trigger_of(&st, agent.as_ref().map(|a| &a.0), body).await?"), ("trigger_of", "credentials::trigger_input(&st.db, agent, &t).await?"),
            ("set_chat_smart", "credentials::chat_smart(&st.db, &id).await?"), ("set_chat_models", "credentials::chat_models(&st.db, &id).await?"), ("refresh_zone_snapshot", "credentials::snapshot_retaken(&st.db, &id,"), ("delete_zone", "credentials::zone_deleted(&st.db, &id).await?"),
            ("agent_zone_check", "credentials::fallback_kept(db, id,"), ("import_settings", "credentials::fallback_kept(&st.db, &row.target_id,"), ("agent_project_check", "credentials::project_zone_kept(&st.db,"), ("agent_settings_check", "credentials::base_zone_kept(&st.db,"), ("set_setting", "credentials::default_zone_kept(&st.db, Some(&value)).await?"), ("delete_setting", "credentials::default_zone_kept(&st.db, None).await?"), ("agent_settings_check", "credentials::snapshots_switched(&st.db,"), ("agent_row_check", "\"zoneSnapshots\""),
            // What is refused before a card is what the route itself refuses, by the same check and in the same order.
            ("set_trigger_enabled", "AGENT_TURNS_ON"), ("delete_trigger", "credentials::capped_deleted(&st.db, &id).await?"), ("delete_scheduled_run", "credentials::capped_deleted(&st.db, &id).await?"), ("trigger_of", "t.by_agent = true"),
            ("upsert_scheduled_run", "run.created_by_chat_id = Some(agent.chat.clone())"), ("refused_early", "AGENT_TURNS_ON"), ("refused_early", "rules::run_filed(&st.db, agent, &run).await?"),
            ("refused_early", "token_patch_check(true, &body)?"), ("refused_early", "check_kinds(&id, &whole)?;\n                agent_row_check(st, value).await?"),
            ("path_context", "agent_place_check(&st.db, &agent, &path).await?"), ("read_workspace_file", "agent_place_check(&st.db, &agent, &path).await?"),
        ] {
            let at = src.find(&format!("fn {handler}(")).unwrap_or_else(|| panic!("no {handler}"));
            let body = &src[at..at + src[at..].find("\n}\n").unwrap()];
            assert!(body.contains(call), "{handler}: {call}");
        }
        for (file, call, times) in [
            (include_str!("mod.rs"), "credentials::chat_made(&st.db, agent, body.project_id.as_deref(), body.zone_id.as_deref()).await?", 1),
            (include_str!("mod.rs"), "credentials::chat_rezoned(&st.db, &chat_id, &body.zone_id).await?", 2),
            (include_str!("../goals.rs"), "credentials::work_filed(db, agent, project.as_deref(), Some(zone)).await?", 1),
            (include_str!("../tools/subchat.rs"), "credentials::helper_named(&ctx.db, &agent, &target_zone_id).await", 1),
        ] {
            assert_eq!(file.matches(call).count(), times, "{call}");
        }
    }

    /// Security review 2: an agent edits a zone, but never ticks a secret for it.
    #[tokio::test]
    async fn an_agent_edits_a_zone_without_touching_its_secrets_or_rules() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, approvals, created_at, updated_at) VALUES ('z', 'Z', 'm', '{\"secrets\":[\"MINE\"]}', '{\"a\":1}', 0, 0)")
            .execute(&db).await.unwrap();
        let write = |id: &str, tc: Option<&str>| {
            let mut z: commands::zones::ZoneInput = serde_json::from_value(json!({ "id": id, "name": "Z", "model": "m", "toolConfig": tc })).unwrap();
            let db = db.clone();
            async move { agent_zone_check(&db, &mut z).await.map(|_| (serde_json::from_str::<Value>(z.tool_config.as_deref().unwrap()).unwrap(), z.approvals)) }
        };
        for (id, tc) in [("z", r#"{"secrets":["MINE","GITHUB_TOKEN"]}"#), ("z", r#"{"secrets":[]}"#), ("new", r#"{"secrets":["GITHUB_TOKEN"]}"#)] {
            let why = write(id, Some(tc)).await.unwrap_err().0.to_string();
            assert!(why.contains("the user's to tick"), "{why}");
        }
        let (tc, rules) = write("z", Some(r#"{"read_only":true}"#)).await.ok().unwrap();
        assert_eq!((tc, rules.as_deref()), (json!({"read_only": true, "secrets": ["MINE"]}), Some(r#"{"a":1}"#)));
        assert_eq!(write("z", Some(r#"{"secrets":["MINE"]}"#)).await.ok().unwrap().0, json!({"secrets": ["MINE"]}), "sent back as read");
        assert_eq!(write("z", None).await.ok().unwrap().0, json!({"secrets": ["MINE"]}));
        assert_eq!(write("new", None).await.ok().unwrap().0, json!({}));
        // Naming the version it read, the stored one or an old one, opens nothing (T274).
        for at in [0, -1] {
            let body = |more: Value| { let mut b = json!({ "id": "z", "name": "Z", "model": "m", "updatedAt": at }); b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); serde_json::from_value::<commands::zones::ZoneInput>(b).unwrap() };
            assert!(agent_zone_check(&db, &mut body(json!({ "approvals": "{\"a\":2}" }))).await.is_err());
            assert!(agent_zone_check(&db, &mut body(json!({ "toolConfig": "{\"secrets\":[]}" }))).await.is_err());
        }
        // Nor lets its own unattended runs put a browser window on the user's screen.
        assert!(write("z", Some(r#"{"browser_show_unattended":true}"#)).await.unwrap_err().0.to_string().contains("theirs to switch on"));
        assert!(write("z", Some(r#"{"browser_show_unattended":false}"#)).await.is_ok());
        // Nor makes a zone the user set to read only able to change things.
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('ro', 'R', 'm', '{\"read_only\":true}', 0, 0)").execute(&db).await.unwrap();
        for tc in [None, Some("{}"), Some(r#"{"read_only":false}"#)] {
            assert!(write("ro", tc).await.unwrap_err().0.to_string().contains("\"read_only\": true"), "{tc:?}");
        }
        // Nor gives guests more tools than the user's list, the zone's or else the app's; fewer is fine.
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('g', 'G', 'm', '{\"guestTools\":[\"render_chart\"]}', 0, 0)").execute(&db).await.unwrap();
        for tc in [None, Some(r#"{"guestTools":["render_chart","smart_search"]}"#)] {
            assert!(write("g", tc).await.unwrap_err().0.to_string().contains("guests"), "{tc:?}");
        }
        assert!(write("g", Some(r#"{"guestTools":["render_chart"]}"#)).await.is_ok() && write("g", Some(r#"{"guestTools":[]}"#)).await.is_ok());
        assert!(write("new", Some(r#"{"guestTools":["smart_search"]}"#)).await.is_ok(), "the app's list is every guest tool");
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"guestTools\":[\"render_chart\"]}')").execute(&db).await.unwrap();
        assert!(write("new", Some(r#"{"guestTools":["smart_search"]}"#)).await.is_err() && write("new", None).await.is_ok());
        assert!(write("ro", Some(r#"{"read_only":true,"edit_form":"flat"}"#)).await.is_ok());
        // Nor switches off "Trust and refusals", as the zone has it or the app; the other sections, and switching it on, are fine.
        for (id, tc, ok) in [("z", r#"{"prompt_sections":{"trust":false}}"#, false), ("new", r#"{"prompt_sections":{"trust":false}}"#, false), ("z", r#"{"prompt_sections":{"trust":true,"env":false}}"#, true)] {
            assert_eq!(write(id, Some(tc)).await.is_ok(), ok, "{id} {tc}");
        }
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('untold', 'U', 'm', '{\"prompt_sections\":{\"trust\":false}}', 0, 0), ('told', 'T', 'm', '{\"prompt_sections\":{\"trust\":true}}', 0, 0)").execute(&db).await.unwrap();
        assert!(write("untold", Some(r#"{"prompt_sections":{"trust":false}}"#)).await.is_ok() && write("untold", None).await.is_ok(), "as the user left it, or on");
        sqlx::query("UPDATE settings SET value = '{\"guestTools\":[\"render_chart\"],\"promptSections\":{\"trust\":false}}' WHERE key = 'app_settings'").execute(&db).await.unwrap();
        assert!(write("told", Some("{}")).await.unwrap_err().0.to_string().contains("Trust and refusals"), "it has the app's again, which is off");
        // Nor takes its commands out of the shell sandbox (T157).
        for id in ["z", "new"] {
            assert!(write(id, Some(r#"{"shell_sandbox":"off"}"#)).await.unwrap_err().0.to_string().contains("the user's to do"), "{id}");
            assert!(write(id, Some(r#"{"shell_sandbox":"always"}"#)).await.is_ok(), "{id}: more of it is fine");
        }
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('off', 'O', 'm', '{\"shell_sandbox\":\"off\"}', 0, 0), ('on', 'A', 'm', '{\"shell_sandbox\":\"always\"}', 0, 0)").execute(&db).await.unwrap();
        assert!(write("off", Some(r#"{"shell_sandbox":"off","read_only":true}"#)).await.is_ok(), "as the user left it");
        assert!(write("on", Some("{}")).await.is_err(), "leaving it out is turning it down");
        // Nor through the settings row that holds their names.
        let agent = Some(axum::Extension(crate::api::FromAgent { chat: "c".into(), zone: None }));
        assert!(agent_secrets_row_check(&agent, "user_secrets").is_err());
        assert!(agent_secrets_row_check(&agent, "sync_peer").is_err());
        assert!(agent_secrets_row_check(&agent, "api_bind_state").is_err() && agent_secrets_row_check(&None, "api_bind_state").is_ok());
        assert!(agent_secrets_row_check(&None, "user_secrets").is_ok() && agent_secrets_row_check(&agent, "theme").is_ok());
    }

    #[test]
    fn an_agent_is_shown_a_folder_and_never_opens_it() {
        assert!(opens(true, false) && !opens(false, false), "the user's own click opens a folder");
        assert!(!opens(true, true) && !opens(false, true));
    }

    #[test]
    fn an_agent_may_stop_the_markdown_copy_but_not_start_or_move_it() {
        let write = |now: Value, new: Value| mirror_moved(new.as_object().unwrap(), &now);
        let on = json!({ "markdownMirrorEnabled": true, "markdownMirrorDir": "/notes" });
        assert!(write(json!({}), json!({ "markdownMirrorEnabled": true })));
        assert!(write(on.clone(), json!({ "markdownMirrorDir": "/elsewhere" })) && write(on.clone(), json!({ "markdownMirrorDir": null })));
        assert!(write(json!({}), json!({ "markdownMirrorDir": "/elsewhere" })), "it would be there once the user turns it on");
        assert!(!write(on.clone(), on.clone()) && !write(on, json!({ "markdownMirrorEnabled": false })));
        assert!(!write(json!({}), json!({ "markdownMirrorEnabled": false, "markdownMirrorDir": "" })) && !write(json!({}), json!({ "fontSize": 15 })));
    }

    #[test]
    fn a_paired_device_never_reads_or_replaces_the_api_token() {
        let stored = r#"{"apiToken":"secret","fontSize":15}"#;
        let read: Value = serde_json::from_str(&without_api_token(stored)).unwrap();
        assert_eq!(read, json!({"fontSize": 15}));
        // The phone writes the whole row back with the default empty token.
        let wrote: Value = serde_json::from_str(&with_stored_api_token(r#"{"apiToken":"","fontSize":16}"#, Some(stored))).unwrap();
        assert_eq!(wrote, json!({"apiToken": "secret", "fontSize": 16}));
        let none: Value = serde_json::from_str(&with_stored_api_token(r#"{"apiToken":"mine"}"#, None)).unwrap();
        assert_eq!(none, json!({}));
    }

    #[test]
    fn the_api_token_is_hidden_from_an_agent_and_a_device_only() {
        use crate::remote::DeviceAuth;
        // An agent's call carries the static token's auth as well as its own mark.
        let agent = Some(axum::Extension(crate::api::FromAgent { chat: "c".into(), zone: None }));
        let window = || Some(axum::Extension(DeviceAuth::Static));
        let tab = Some(axum::Extension(DeviceAuth::LocalBrowser("tab".into())));
        assert!(token_hidden("app_settings", &agent, &window()));
        assert!(!token_hidden("theme", &agent, &window()));
        assert!(!token_hidden("app_settings", &None, &window()), "a script on the static token");
        assert!(!token_hidden("app_settings", &None, &tab), "the app in a browser tab");
        for body in [json!({"apiToken": "mine"}), json!({"apiToken": null, "fontSize": 16})] {
            assert!(token_patch_check(true, &body).is_err(), "{body}");
            assert!(token_patch_check(false, &body).is_ok(), "{body}");
        }
        assert!(token_patch_check(true, &json!({"fontSize": 16})).is_ok());
    }

    #[test]
    fn an_agent_is_never_told_a_pairing_code() {
        let view = || commands::remote::PairingView {
            offer: Some(crate::remote::pairing::PairingOffer {
                code: Some("042317".into()),
                expires_at: 5,
                attempts_remaining: 4,
                requester: None,
            }),
            link: Some("multizone://pair?host=192.168.1.5&port=8765&code=042317".into()),
            attempts: vec![],
        };
        let told = serde_json::to_value(&pairing_reply(Some(axum::Extension(crate::api::FromAgent { chat: "c".into(), zone: None })), view()).0).unwrap();
        assert!(!told.to_string().contains("042317") && !told.to_string().contains("multizone://"), "{told}");
        assert_eq!(told["offer"]["expiresAt"], 5, "it can still say a code is up");
        let told = serde_json::to_value(&pairing_reply(None, view()).0).unwrap();
        assert_eq!(told, serde_json::to_value(view()).unwrap());
    }

    #[test]
    fn a_source_path_that_is_not_a_file_here_is_named_not_skipped() {
        let manifest = format!("{}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
        assert!(missing_source_path(&[manifest.clone()]).is_none());
        assert!(missing_source_path(&[manifest, "relative.md".into()]).unwrap().contains("relative.md"));
        assert!(missing_source_path(&["/nonexistent/x.md".into()]).is_some());
    }

    #[test]
    fn a_zone_naming_a_tool_group_nothing_offers_is_refused() {
        assert!(unknown_tools_check(r#"["file_system","shell_exec","web_search","mcp__srv__tool"]"#).is_ok());
        let err = unknown_tools_check(r#"["file_system","shell"]"#).unwrap_err().0.to_string();
        assert!(err.contains("no tool group shell;") && err.contains("shell_exec"), "{err}");
        assert!(unknown_tools_check("file_system").is_err());
    }

    #[test]
    fn rules_compare_as_json_and_empty_means_none() {
        assert!(same_rules(Some(r#"{"categories":{"edit":true}}"#), Some(r#"{ "categories": { "edit": true } }"#)));
        assert!(same_rules(None, None));
        assert!(same_rules(Some("null"), None));
        assert!(!same_rules(Some(r#"{"categories":{"shell":true}}"#), None));
        assert!(!same_rules(None, Some(r#"{"editDeny":["/x"]}"#)), "dropping the rules is a change");
    }
    use std::collections::{HashMap, HashSet};

    /// `ROUTES` is what `GET /api/routes` serves and what `COVERAGE` points at,
    /// so a duplicate entry would make both ambiguous.
    #[test]
    fn the_route_table_has_no_duplicates() {
        let mut seen = HashSet::new();
        for def in ROUTES {
            assert!(
                seen.insert((def.method, def.path)),
                "duplicate route: {} {}",
                def.method,
                def.path,
            );
        }
    }

    /// Every route named by `COVERAGE` exists. Without this, a command could be
    /// marked covered by a route nobody ever wired up.
    #[test]
    fn every_claimed_route_exists() {
        let known: HashSet<String> =
            ROUTES.iter().map(|d| format!("{} {}", d.method, d.path)).collect();
        for (command, coverage) in COVERAGE {
            if let Route(spec) = coverage {
                let (path, unwrap) = route_spec(spec);
                assert!(
                    known.contains(path),
                    "{command} claims `{path}`, which is not in ROUTES",
                );
                // An unwrap field becomes a JSON key in the generated map and a
                // property lookup in the transport, so anything that is not a
                // plain identifier is a typo that would silently unwrap nothing.
                if let Some(field) = unwrap {
                    assert!(
                        !field.is_empty()
                            && field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                        "{command} unwraps `{field}`, which is not a plain field name",
                    );
                }
            }
        }
    }

    /// **The drift test.**
    ///
    /// The API fell six releases behind because nothing failed when it did:
    /// every release added Tauri commands, none added routes, and no test had
    /// an opinion. This reads the `generate_handler!` list straight out of
    /// `lib.rs` and insists each entry is either routed or explicitly exempted
    /// with a reason. Adding a command now fails the build until somebody
    /// decides which it is — which is the only thing that keeps a route table
    /// honest over time.
    #[test]
    fn every_tauri_command_is_routed_or_explicitly_gui_only() {
        let lib = include_str!("../lib.rs");
        let handler_list = lib
            .split_once("generate_handler![")
            .and_then(|(_, rest)| rest.split_once("\n    ]"))
            .map(|(list, _)| list)
            .expect("lib.rs should contain a generate_handler! list");

        // Every `module::command` in the list, not only `commands::` ones.
        //
        // It read `commands::` until 0.17.1, which quietly exempted anything
        // registered from elsewhere — `pdf_bridge::resolve_pdf_read` had been
        // invisible to this test since it was written. A drift test with a
        // blind spot is worse than none, because it is trusted.
        let commands: Vec<String> = handler_list
            .lines()
            .filter_map(|line| {
                let line = line.trim().trim_end_matches(',');
                let (_, name) = line.rsplit_once("::")?;
                // A path, not a comment or a stray brace.
                if name.is_empty()
                    || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                {
                    return None;
                }
                // Keys stay as they always were — the path with the shared
                // `commands::` prefix dropped — so adding this case does not
                // rewrite the two hundred entries that were already right.
                Some(line.strip_prefix("commands::").unwrap_or(line).to_string())
            })
            .collect();
        assert!(commands.len() > 50, "parsed too few commands — has lib.rs changed shape?");

        let covered: HashSet<&str> = COVERAGE.iter().map(|(name, _)| *name).collect();
        let missing: Vec<&String> =
            commands.iter().filter(|c| !covered.contains(c.as_str())).collect();
        assert!(
            missing.is_empty(),
            "these commands are neither routed nor marked GUI-only in api::routes::COVERAGE: {missing:?}\n\
             Add a route for each, or a GuiOnly entry saying why a remote caller cannot use it.",
        );

        // And the other direction: an entry for a command that no longer exists
        // is a stale claim, which is how a table starts lying.
        let live: HashSet<&str> = commands.iter().map(|s| s.as_str()).collect();
        let stale: Vec<&str> =
            COVERAGE.iter().map(|(n, _)| *n).filter(|n| !live.contains(n)).collect();
        assert!(stale.is_empty(), "COVERAGE names commands that no longer exist: {stale:?}");
    }

    /// **The response-shape drift test (0.17.5).**
    ///
    /// A route can name the right command, take the right arguments, and still
    /// hand back something the caller cannot use. `GET /api/settings/:key`
    /// answers `{"key":…,"value":…}` where the command returns the value
    /// itself, and for four releases nothing said so: the remote transport
    /// parsed the envelope as if it were the setting, every settings read from
    /// a phone threw, and the store quietly fell back to its defaults — then
    /// persisted those defaults over the desktop's real settings on the next
    /// write. Appearance, dictation and a dozen smaller preferences were
    /// erased by a shape mismatch no test had an opinion about.
    ///
    /// So this reads the handlers themselves. Any handler that returns a
    /// one-key `json!({ "k": … })` envelope, and is wired to a route some
    /// command claims, must carry `-> k` on that claim.
    #[test]
    fn one_key_envelopes_are_all_declared() {
        let source = include_str!("routes.rs");
        let router = include_str!("mod.rs");

        // handler name → the keys of the object literal it answers with
        let mut envelope: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut current: Option<&str> = None;
        for line in source.lines() {
            if let Some(rest) = line.strip_prefix("pub async fn ") {
                current = rest.split('(').next();
            }
            let Some(handler) = current else { continue };
            // Only the single-line form. A `json!` spread over several lines is
            // a record being composed, not a value with a wrapper round it.
            if !line.contains("json!({") || !line.contains("into_response()") {
                continue;
            }
            let literal = &line[line.find("json!({").unwrap()..];
            let keys: Vec<&str> = literal
                .match_indices("\": ")
                .filter_map(|(at, _)| {
                    let before = &literal[..at];
                    let open = before.rfind('"')?;
                    Some(&before[open + 1..])
                })
                .collect();
            if keys.is_empty() {
                continue;
            }
            envelope.insert(handler, keys);
        }
        assert!(
            envelope.contains_key("get_setting"),
            "the envelope scanner found nothing where it is known to apply — has routes.rs changed shape?",
        );


        // handler name → every `METHOD /path` it is mounted at
        let mut mounted: HashMap<&str, Vec<String>> = HashMap::new();
        for chunk in router.split(".route(").skip(1) {
            let Some(open) = chunk.find('"') else { continue };
            let Some(len) = chunk[open + 1..].find('"') else { continue };
            let path = &chunk[open + 1..open + 1 + len];
            let rest = &chunk[open + 1 + len..];
            for method in ["get", "post", "put", "patch", "delete"] {
                let needle = format!("{method}(h::");
                let mut from = 0;
                while let Some(at) = rest[from..].find(&needle) {
                    let start = from + at + needle.len();
                    let end = start
                        + rest[start..]
                            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                            .unwrap_or(0);
                    mounted
                        .entry(&rest[start..end])
                        .or_default()
                        .push(format!("{} {path}", method.to_uppercase()));
                    from = end;
                }
            }
        }

        for (command, coverage) in COVERAGE {
            let Route(spec) = coverage else { continue };
            let (route, declared) = route_spec(spec);
            for (handler, keys) in &envelope {
                if !mounted.get(handler).is_some_and(|at| at.iter().any(|r| r == route)) {
                    continue;
                }
                let Some(field) = declared else {
                    panic!(
                        "{command} is served by `{handler}`, which answers an object with the keys {keys:?} rather than the command's own value. Say which key holds it: `Route(\"{route} -> <key>\")`.",
                    );
                };
                assert!(
                    keys.contains(&field),
                    "{command} unwraps `{field}`, which `{handler}` does not answer with — it has {keys:?}",
                );
            }
        }
    }

    /// Every exemption gives a reason, and every route a description. Both are
    /// read by a person trying to decide whether the API can do what they need.
    /// What a person does in Settings → Speech and → Dictation, an agent can do too
    /// (5 Dec): these were GUI-only as "a picker in Settings". The mic, the
    /// player and native file dialogs stay the window's.
    #[test]
    fn speech_and_dictation_settings_are_routed() {
        for cmd in [
            "voice::list_tts_voices", "voice::list_cloned_voices", "voice::delete_cloned_voice", "voice::set_cloned_voice_text",
            "voice::synthesize_speech", "voice::summarize_for_speech", "voice::local_stt_status",
            "voice::install_local_stt", "voice::cancel_local_stt_install", "voice::remove_local_stt_model",
            "voice::remove_local_stt_gpu_engine",
        ] {
            let found = COVERAGE.iter().find(|(c, _)| *c == cmd).unwrap_or_else(|| panic!("{cmd} not in COVERAGE"));
            assert!(matches!(found.1, Route(_)), "{cmd} is still GUI-only");
        }
        for cmd in ["voice::start_dictation", "voice::create_cloned_voice"] {
            let found = COVERAGE.iter().find(|(c, _)| *c == cmd).unwrap();
            assert!(matches!(found.1, GuiOnly(_)), "{cmd}");
        }
    }

    #[test]
    fn descriptions_and_reasons_are_all_written() {
        for def in ROUTES {
            assert!(!def.description.trim().is_empty(), "{} {} has no description", def.method, def.path);
        }
        for (command, coverage) in COVERAGE {
            if let GuiOnly(reason) = coverage {
                assert!(!reason.trim().is_empty(), "{command} is GUI-only with no reason given");
            }
        }
    }
}

// ── Phone sync (phase B) ─────────────────────────────────────────────────────

pub async fn sync_changes(
    State(st): State<ApiState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    if let Some(chat) = q.get("chat") {
        let changes = crate::sync::chat_rows(&st.db, chat).await?;
        return Ok(Json(crate::sync::Page { changes, next: 0, more: false, now: commands::now_ts(), schema: 0, mark: None, too_big: vec![] }).into_response());
    }
    if q.contains_key("marks") {
        return Ok(Json(crate::sync::marks(&st.db).await?).into_response());
    }
    let num = |k: &str, d: i64| q.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let page = crate::sync::page_for(&st.db, num("since", 0), q.get("exclude").map(String::as_str), num("limit", 500).clamp(1, 5000), q.get("phone").map(String::as_str)).await?;
    Ok(Json(page).into_response())
}

#[derive(Deserialize)]
pub struct SyncApply {
    origin: String,
    changes: Vec<crate::sync::Change>,
    /// Where the phone's pull ended, and its clock skew: rows this computer changed since are not overwritten.
    #[serde(default)]
    since: Option<i64>,
    #[serde(default, rename = "skewMs")]
    skew_ms: i64,
    /// With the last push of a sync: what the phone leaves here to know this data by.
    #[serde(default)]
    mark: Option<String>,
}

pub async fn sync_apply(State(st): State<ApiState>, Json(body): Json<SyncApply>) -> ApiResult<Response> {
    if body.origin.trim().is_empty() {
        return Err(ApiError(crate::error::AppError::Invalid("'origin' is required".into())));
    }
    let goals: std::collections::HashSet<String> = body.changes.iter().filter(|c| c.tbl == "goal_cards").filter_map(crate::sync::goal_of).collect();
    let boards: Vec<(String, bool)> = body.changes.iter().filter(|c| c.tbl == "boards").map(|c| (c.id.clone(), c.deleted)).collect();
    let n = crate::sync::apply_push(&st.db, body.changes, &body.origin, body.since, body.skew_ms).await?;
    if let Some(mark) = &body.mark {
        crate::sync::set_mark(&st.db, &body.origin, mark).await?;
    }
    // Open boards read them again; this also brings a copy kept beside one into the list.
    for (id, deleted) in boards {
        let _ = st.app.emit("boards-changed", json!({ "id": id, "deleted": deleted }));
    }
    if n > 0 {
        for id in goals {
            let _ = st.app.emit("goals-changed", json!({ "id": id }));
        }
        let _ = st.app.emit("chats-changed", json!({ "synced": true }));
    }
    Ok(Json(json!({ "applied": n })).into_response())
}

pub async fn wake(Json(body): Json<Value>) -> ApiResult<Response> {
    let mac = required(&body, "mac")?;
    let sent = crate::wake::wake_computer(mac).await?;
    Ok(Json(json!({ "sent": sent })).into_response())
}

pub async fn sync_now(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(crate::sync::run_now(&st.app).await).into_response())
}

pub async fn sync_give_back(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let give = body.get("give").and_then(Value::as_bool).ok_or_else(|| invalid("'give' is true (give it back) or false (keep it only on the phone)".into()))?;
    Ok(Json(crate::sync::sync_give_back(st.app.clone(), app_state(&st), give).await?).into_response())
}

pub async fn sync_status(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(crate::sync::status(&st.db).await).into_response())
}

// ─── Triggers and Google (docs/TRIGGERS.md) ─────────────────────────────────

fn invalid(m: String) -> ApiError {
    ApiError(crate::error::AppError::Invalid(m))
}

pub async fn list_triggers(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    Ok(Json(commands::triggers::list_triggers(app_state(&st), q.get("all").map(|a| a == "true")).await?).into_response())
}

pub async fn upsert_trigger(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<crate::api::FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let t = trigger_of(&st, agent.as_ref().map(|a| &a.0), body).await?;
    Ok(Json(commands::triggers::upsert_trigger(st.app.clone(), app_state(&st), t).await?).into_response())
}

/// The automation a write asks for, with an agent's checked.
async fn trigger_of(st: &ApiState, agent: Option<&crate::api::FromAgent>, body: Value) -> Result<crate::triggers::TriggerInput, ApiError> {
    if agent.is_some() {
        crate::api::credentials::known_fields(&body, "the automation", crate::api::credentials::TRIGGER_FIELDS, crate::api::credentials::TRIGGER_ECHOED)?;
    }
    let mut t: crate::triggers::TriggerInput = serde_json::from_value(body).map_err(|e| invalid(format!("not a trigger: {e}")))?;
    crate::triggers::check_retries(t.retries, t.backoff_seconds)?;
    if let Some(agent) = agent {
        // Turning an automation on is the user's (it spends while it runs): an agent's new one is saved off, and its write never turns one on.
        let old = crate::triggers::get_row(&st.db, t.id.as_deref().unwrap_or("")).await?.map(|o| o.enabled);
        t.enabled = agent_enabled(old, t.enabled).map_err(|e| invalid(e.into()))?;
        t.by_agent = true;
        crate::api::credentials::trigger_input(&st.db, agent, &t).await?;
    }
    Ok(t)
}

pub async fn delete_trigger(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    if agent.is_some() {
        crate::api::credentials::capped_deleted(&st.db, &id).await?;
    }
    commands::triggers::delete_trigger(st.app.clone(), app_state(&st), id).await?;
    Ok(NO_CONTENT)
}

pub async fn set_trigger_enabled(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    let enabled = body["enabled"].as_bool().ok_or_else(|| invalid("'enabled' (true or false) is required".into()))?;
    if enabled && agent.is_some() {
        return Err(invalid(AGENT_TURNS_ON.into()));
    }
    Ok(Json(commands::triggers::set_trigger_enabled(st.app.clone(), app_state(&st), id, enabled).await?).into_response())
}

pub async fn fire_trigger(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    not_an_agents(agent.is_some())?;
    Ok(Json(commands::triggers::fire_trigger(st.app.clone(), app_state(&st), id, body.get("event").cloned(), body["ask"].as_bool()).await?).into_response())
}

/// Running an automation, answering what a run waits on, retrying one and stopping one are the user's.
fn not_an_agents(agent: bool) -> ApiResult<()> {
    match agent {
        true => Err(invalid("nothing was done: running an automation, answering what it waits on, retrying it and stopping it are the user's; tell them how it stands".into())),
        false => Ok(()),
    }
}

/// What an agent's automation write may do to its on switch, `old` the switch now (None: a new one): never turn it on.
fn agent_enabled(old: Option<bool>, asked: Option<bool>) -> Result<Option<bool>, &'static str> {
    match (old, asked) {
        (Some(false), Some(true)) => Err(AGENT_TURNS_ON),
        (None, _) => Ok(Some(false)),
        _ => Ok(asked),
    }
}

#[cfg(test)]
#[test]
fn an_agent_never_turns_an_automation_on() {
    assert_eq!(agent_enabled(None, Some(true)), Ok(Some(false)), "a new one is saved off");
    assert_eq!(agent_enabled(None, None), Ok(Some(false)));
    assert!(agent_enabled(Some(false), Some(true)).is_err());
    assert_eq!(agent_enabled(Some(true), Some(false)), Ok(Some(false)), "pausing is fine");
    assert_eq!(agent_enabled(Some(false), None), Ok(None), "left out: kept as it is");
    assert_eq!(agent_enabled(Some(true), Some(true)), Ok(Some(true)));
}

/// Why an agent's write that would turn an automation on is refused.
const AGENT_TURNS_ON: &str = "nothing was turned on: turning an automation on is the user's, since it spends while it runs. It stays off (one an agent makes is saved off); tell them to switch it on in Settings → Automations or on its board frame";

pub async fn trigger_to_board(State(st): State<ApiState>, Path(id): Path<String>, body: Option<Json<Value>>) -> ApiResult<Response> {
    let body = body.map_or(json!({}), |b| b.0);
    let board = body["board"].as_str().or_else(|| body["boardId"].as_str());
    let (mut out, made) = commands::boards::show_auto(&st.db, &id, board, &body).await?;
    out["made"] = json!(made);
    commands::boards::announce(&st.app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

pub async fn retry_trigger_run(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>) -> ApiResult<Response> {
    not_an_agents(agent.is_some())?;
    Ok(Json(commands::triggers::retry_trigger_run(st.app.clone(), id).await?).into_response())
}

pub async fn stop_trigger_run(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>) -> ApiResult<Response> {
    not_an_agents(agent.is_some())?;
    Ok(Json(commands::triggers::stop_trigger_run(st.app.clone(), id).await?).into_response())
}

pub async fn list_trigger_runs(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Response> {
    let limit = q.get("limit").and_then(|l| l.parse().ok());
    let runs = commands::triggers::list_trigger_runs(app_state(&st), q.get("triggerId").cloned(), q.get("status").cloned(), limit, q.get("all").map(|a| a == "true")).await?;
    Ok(Json(runs).into_response())
}

pub async fn answer_trigger_approval(State(st): State<ApiState>, agent: Option<axum::Extension<crate::api::FromAgent>>, Path(id): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    not_an_agents(agent.is_some())?;
    let approve = body["approve"].as_bool().ok_or_else(|| invalid("'approve' (true or false) is required".into()))?;
    let note = body["note"].as_str().map(String::from);
    let again = body["again"].as_bool();
    Ok(Json(commands::triggers::answer_trigger_approval(st.app.clone(), id, approve, note, again, body["step"].as_u64().map(|n| n as usize)).await?).into_response())
}

pub async fn google_status(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(commands::triggers::google_status(app_state(&st)).await?).into_response())
}

pub async fn google_connect(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let services = body.get("services").and_then(|s| serde_json::from_value(s.clone()).ok());
    let open = body["open"].as_bool();
    Ok(Json(commands::triggers::google_connect(app_state(&st), services, open).await?).into_response())
}

pub async fn google_disconnect(State(st): State<ApiState>) -> ApiResult<StatusCode> {
    commands::triggers::google_disconnect(app_state(&st)).await?;
    Ok(NO_CONTENT)
}

pub async fn find_local_services() -> ApiResult<Response> {
    Ok(Json(commands::connections::find_local_services().await?).into_response())
}

pub async fn check_connection(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    // The body holds a password or a token: the parse error names no values.
    let check = serde_json::from_value(body.get("check").cloned().unwrap_or(body)).map_err(|_| invalid("a check is {kind: search, url}, {kind: mail, config, password} or {kind: github, repo, token}".into()))?;
    Ok(Json(commands::connections::check_connection(app_state(&st), check).await?).into_response())
}

pub async fn list_secrets(State(st): State<ApiState>) -> ApiResult<Response> {
    Ok(Json(crate::secrets::names(&app_state(&st).db).await?).into_response())
}

pub async fn keychain_status() -> Json<crate::secret_store::Status> {
    Json(crate::secret_store::status())
}

pub async fn ask_keychain() -> Json<crate::secret_store::Status> {
    Json(crate::secret_store::ask_again().await)
}

pub async fn add_secret(State(st): State<ApiState>, Json(body): Json<Value>) -> ApiResult<Response> {
    let name = body["name"].as_str().ok_or_else(|| invalid("'name' is required".into()))?;
    let value = body["value"].as_str().ok_or_else(|| invalid("'value' is required".into()))?;
    Ok(Json(crate::secrets::add(&app_state(&st).db, name, value).await?).into_response())
}

pub async fn update_secret(State(st): State<ApiState>, Path(name): Path<String>, Json(body): Json<Value>) -> ApiResult<Response> {
    Ok(Json(crate::secrets::update(&app_state(&st).db, &name, body["rename"].as_str(), body["value"].as_str()).await?).into_response())
}

pub async fn delete_secret(State(st): State<ApiState>, Path(name): Path<String>) -> ApiResult<Response> {
    Ok(Json(crate::secrets::remove(&app_state(&st).db, &name).await?).into_response())
}

/// `POST /api/hooks/:id?token=…` — no bearer token: the hook's own token is
/// the credential, so any app or script can call it (docs/TRIGGERS.md).
pub async fn webhook(
    State(st): State<ApiState>,
    Path(id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    req: axum::extract::Request,
) -> ApiResult<Response> {
    let headers = req.headers().clone();
    let token = q.get("token").cloned().or_else(|| headers.get("x-hook-token").and_then(|v| v.to_str().ok()).map(String::from)).unwrap_or_default();
    let mut from: Vec<std::net::IpAddr> = req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip()).into_iter().collect();
    // A tunnel (Tailscale Funnel, cloudflared) connects from this machine and names the caller here.
    for h in ["x-forwarded-for", "x-real-ip", "cf-connecting-ip"] {
        if let Some(v) = headers.get(h).and_then(|v| v.to_str().ok()) {
            from.extend(v.split(',').filter_map(|a| a.trim().parse::<std::net::IpAddr>().ok()));
        }
    }
    let content_type = headers.get(axum::http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let delivery: String = ["idempotency-key", "webhook-id"].iter().find_map(|h| headers.get(*h)?.to_str().ok()).unwrap_or("").chars().take(200).collect();
    let body = axum::body::to_bytes(req.into_body(), 1 << 20).await.map_err(|_| invalid("the body is over 1 MB".into()))?;
    let run_id = crate::triggers::webhook(&st.app, &id, &token, &from, &body, &content_type, &delivery).await?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "runId": run_id }))).into_response())
}

#[cfg(test)]
mod wrong_value_tests {
    use super::*;
    use serde_json::json;

    /// T263: what used to be read as "left out" is refused.
    #[test]
    fn values_of_the_wrong_kind_are_refused_not_ignored() {
        assert!(matches!(archived_body(None), Ok(true)) && matches!(archived_body(Some(&json!({}))), Ok(true)));
        assert!(matches!(archived_body(Some(&json!({"archived": false}))), Ok(false)));
        for bad in [json!({"archive": false}), json!({"archived": "no"}), json!(false)] {
            assert!(archived_body(Some(&bad)).is_err(), "{bad}");
        }
        assert!(matches!(days_param(Some(&"7".into())), Ok(Some(7))));
        assert!(["0", "-3", "367", "x"].iter().all(|d| days_param(Some(&d.to_string())).is_err()));
        assert!(matches!(optional_text(Some(&json!({"tool": null})), "tool"), Ok(None)));
        assert!(optional_text(Some(&json!({"tool": 5})), "tool").is_err());
        assert!(matches!(pack_choices(Some(&json!({"zone:a": "mine"}))), Ok(c) if c.len() == 1));
        assert!(pack_choices(Some(&json!({"zone:a": "yours"}))).is_err() && pack_choices(Some(&json!(["theirs"]))).is_err());
    }
}
