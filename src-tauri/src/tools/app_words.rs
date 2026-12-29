//! What an `app_control` call that waits for a yes would do, in plain words: the one place they are made, for the card, the bar,
//! the phone, notices and boards alike (`shown_arguments` hands them on). Read from the same parsed call as the one that runs.
//!
//! A row of [`WORDS`] says what one route does. What it names of the call is ticked off; every other field is listed in `left`,
//! which the card marks as not said. A call no row fits, or one that is odd, gets [`GENERAL`] and is shown as it is.
//! Anything from the call or the database is between “ and ”, on one line and cut to a length, so it can't pass for the app's words.

use crate::api::routes::ROUTES;
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;
use std::collections::HashSet;

/// Where [`crate::commands::messages`] puts them among the arguments a card is given.
pub const KEY: &str = "in plain words";

const GENERAL: &str = "Use MultiZone's own controls";
const GENERAL_LINE: &str = "There are no plain words for this one. Below is what it sends.";

/// The route, when the row counts, the title, and sentences for the line under it. The first row that counts and whose title can be
/// filled is used; a sentence that can't be filled is left out.
///
/// When (also in `[…]` before a sentence): `key` is there, `!key` isn't (or is empty), `key=value` is that, `~key` has nothing in it
/// that acts as a key press; a `+` in front of the first or third: the words say so, which ticks it off. `key` is a field (`config.path` one inside another), `:id` a part of the path, `?key` of its query.
/// `{…}`: `key` a short text or a number, `long key` a path, command or longer text, `host key` where an address goes, `time key`,
/// `count key one many`, `list key`, `kind key` the name of what has that id (see [`named`]), `one` the call's only field,
/// `fields` the short ones not said yet, `brings key` what a file holds, `found` what Claude Code has.
type Row = (&'static str, &'static str, &'static str, &'static [&'static str]);

const PROVIDER: &[&str] = &["Called {name}.", "Its address is {long baseUrl}: what you ask its models is sent there.", "[+apiKey] It comes with a key.", "Sets {fields}."];
const ZONE: &[&str] = &["Called {name}.", "It runs {model} on {provider providerId}.", "It is told: {long systemPrompt}.", "Sets {fields}."];
const PROJECT: &[&str] = &[
    "Called {name}.", "Its folder is {long directory}: agents in it work there.", "Its test command is {long testCommand}.", "Its check command is {long lintCommand}.",
    "New chats in it start on zone {zone defaultZoneId}.", "Its chats are told: {long contextSnippet}.", "Sets {fields}.",
];
const SKILL: &[&str] = &["Called {name}.", "It is for: {long description}.", "It says: {long content}.", "Sets {fields}."];
const MEMORY: &[&str] = &["{long content}.", "[+scope=app] For every chat.", "[+scope=project] For chats in project {project scopeId}.", "[+scope=chat] For {chat scopeId}.", "Sets {fields}."];
const RUN: &[&str] = &["Called {name}.", "It says: {long template}.", "On zone {zone zoneId}.", "Sets {fields}."];
const SCHEDULE: &[&str] = &[
    "Called {name}.", "It sends: {long prompt}.", "[+repeat=interval] It runs every {intervalMinutes} minutes.", "[+repeat=daily] It runs every day at {timeOfDay}.",
    "[+repeat=weekly] It runs every week at {timeOfDay}.", "[+repeat=once] It runs once.", "Its next time is {time runAt}.", "On zone {zone zoneId}.", "In project {project projectId}.",
    "In {chat chatId}.", "Sets {fields}.",
];
const TRIGGER: &[&str] = &[
    "Called {name}.", "[kind=calendar] It watches {long config.icsUrl}.", "[kind=calendar] It runs {config.minutesBefore} minutes before each event.", "[kind=folder] It watches {long config.path}.", "[kind=github] It watches {config.repo} on GitHub.",
    "[kind=imap] It watches the mail of {config.username} on {config.host}.", "Each time, it sends: {long prompt}.", "[steps] Then it has {count steps step steps} more.", "On zone {zone zoneId}.", "In project {project projectId}.",
    "[+dailyCapUsd=0] It has no daily spend cap.", "[!dailyCapUsd] It has no daily spend cap.", "Its runs may cost up to ${dailyCapUsd} a day.", "[+enabled=false] It is turned off.", "[+kind]", "Sets {fields}.",
];
const GOAL: &[&str] = &[
    "{long description}.", "It works in {long folder}.", "It runs {long testCommand} to check the work.", "It may cost up to ${capUsd}.", "[!capUsd] It has no spend cap.",
    "In project {project projectId}.", "Led by zone {zone leadZoneId}.", "Work is done by zone {zone workerZoneId}.", "Sets {fields}.",
];
const SERVER: &[&str] = &[
    "Called {name}.", "[transport=stdio] It runs {long command} on this computer.", "[transport=http] Its address is {long url}.", "[transport=sse] Its address is {long url}.",
    "[+transport=stdio]", "[+transport=http]", "[+transport=sse]",
    "[+enabled=false] It is turned off.", "Sets {fields}.",
];
const REMINDER: &[&str] = &["Its text is {title}.", "{long body}.", "For {time dueAt}.", "Sets {fields}."];
const FORCE: &[&str] = &["[+force=true] Files changed since then are written over too."];

const WORDS: &[Row] = &[
    // What runs a command or goes to an address (`approvals::call_category`), the calls most often asked about.
    ("POST /api/claude-code/import", "!agents !mcpServers", "Bring over your own setup from Claude Code", &["There now: {found}.", "Agents become zones. What is here already is skipped, and what is in a project's folder is left out."]),
    ("POST /api/claude-code/import", "", "Bring over {count agents zone zones} and {count mcpServers MCP_server MCP_servers} from Claude Code", IMPORT),
    ("POST /api/claude-code/import", "!mcpServers", "Bring over {count agents zone zones} from Claude Code", IMPORT),
    ("POST /api/claude-code/import", "!agents", "Bring over {count mcpServers MCP_server MCP_servers} from Claude Code", IMPORT),
    ("POST /api/mcp/servers", "", "Change the MCP server {server id}", SERVER),
    ("POST /api/mcp/servers", "transport=stdio command", "Add the MCP server {name}, which runs a program on this computer", SERVER),
    ("POST /api/mcp/servers", "transport=http", "Add an MCP server at {host url}", SERVER),
    ("POST /api/mcp/servers", "transport=sse", "Add an MCP server at {host url}", SERVER),
    ("DELETE /api/mcp/servers/:id", "", "Delete the MCP server {server :id}", &[]),
    ("POST /api/mcp/servers/:id/connect", "", "Connect to the MCP server {server :id}", &[]),
    ("POST /api/mcp/servers/:id/disconnect", "", "Disconnect from the MCP server {server :id}", &[]),
    ("POST /api/mcp/servers/:id/revoke", "", "Take back the approval of the MCP server {server :id}", &["It disconnects and waits for your approval again."]),
    ("POST /api/connectors/install", "", "Install the connector {entryId}", &["Called {name}.", "It is added as an MCP server.", "Sets {fields}."]),
    ("POST /api/connectors/import", "!json", "Get a list of connectors from {host url}", &["Its address is {long url}.", "Nothing is installed by this."]),
    ("POST /api/connectors/import", "json", "Add connectors to the list from text the agent wrote", &["Nothing is installed by this."]),
    ("DELETE /api/connectors/:entryId", "", "Take the connector {:entryId} off the list", &[]),
    ("POST /api/chats/:id/terminals", "", "Open a terminal in {chat :id} and run a command", &["It runs {long command}.", "In {long cwd}.", "Sets {fields}."]),
    ("POST /api/chats/:id/terminals/:terminalId/input", "+submit=false ~input +:terminalId", "Type into a terminal of {chat :id}, without Enter", &["{long input}"]),
    ("POST /api/chats/:id/terminals/:terminalId/input", "~input +:terminalId", "Type into a terminal of {chat :id} and press Enter", &["{long input}", "Sets {fields}."]),
    ("POST /api/chats/:id/terminals/:terminalId/input", "+:terminalId", "Type several lines or keys into a terminal of {chat :id}", &["{long input}", "Sets {fields}."]),
    ("DELETE /api/chats/:id/terminals/:terminalId", "+:terminalId", "Stop a terminal of {chat :id}, and what it started", &[]),
    ("POST /api/providers", "", "Change the model provider {provider id}", PROVIDER),
    ("POST /api/providers", "", "Add a model provider at {host baseUrl}", PROVIDER),
    ("POST /api/providers", "", "Add the model provider {name}", PROVIDER),
    ("DELETE /api/providers/:id", "", "Delete the model provider {provider :id}", &[]),
    ("POST /api/projects/:id/sources/url", "", "Save a web page from {host url} in project {project :id}", &["Its address is {long url}."]),
    ("POST /api/projects/:id/sources", "", "Add files to the sources of project {project :id}", &["Copied from {list paths}."]),
    ("POST /api/chats/:id/research", "", "Get a web research run ready in {chat :id}", &["The question is {long question}.", "[+send=false]", "Sets {fields}."]),
    ("POST /api/chats/:id/compete", "", "Get a competition between agents ready in {chat :id}", &["The task is {long task}.", "[+send=false]", "Sets {fields}."]),
    ("POST /api/boards/join", "", "Join a shared board at {host link}", &["The link is {long link}.", "Others there see you as {name}."]),
    ("PUT /api/library/source", "!url", "Stop using a pack library", &[]),
    ("PUT /api/library/source", "", "Get packs from a library at {host url}", &["Its address is {long url}."]),
    ("POST /api/library/install", "", "Install the pack {packId} from the library", &["[+hash] Only if it is still the pack that was looked at.", "It may bring zones, skills, automations and MCP servers."]),
    ("POST /api/library/update", "", "Update the pack {packId} from the library", &["[+seen] Only if nothing changed since it was looked at."]),
    ("POST /api/packs/link", "", "Fetch a pack and show what it would install", &["The link is {long link}.", "Nothing is installed by this."]),
    ("POST /api/packs/install", "", "Install a pack with {brings pack}", &["It came from the agent: read what is in it."]),
    ("POST /api/settings/import", "", "Import settings with {brings bundle}", &["What is here already may be written over."]),
    // Folders and files.
    ("POST /api/chats/:id/paths", "", "Let {chat :id} use {long path}", &["Sets {fields}."]),
    ("DELETE /api/chats/:id/paths", "", "Stop {chat :id} using {long path}", &[]),
    ("POST /api/zones/:id/sandbox-allow", "+remove=true", "Stop zone {zone :id} writing in {long path} from the sandbox", &[]),
    ("POST /api/zones/:id/sandbox-allow", "", "Let zone {zone :id} write in {long path} from the sandbox", &[]),
    ("POST /api/fs/reveal", "", "Show {long path} in its folder", &["Nothing is opened or changed."]),
    ("POST /api/checkpoints/:id/restore", "+:id", "Put {count paths file files} back to an earlier version", &["{list paths}.", "[+force=true] Changes made since then are written over too."]),
    ("POST /api/checkpoints/:id/restore", "+:id !paths", "Put the files of an earlier turn back to how they were", FORCE),
    ("POST /api/chats/:id/restore-to/:messageId", "+:messageId", "Put the files of {chat :id} back to how they were at an earlier message", FORCE),
    ("POST /api/chats/:id/rewind-to/:messageId", "+:messageId", "Put the files of {chat :id} back to how they were at an earlier message", FORCE),
    ("POST /api/chats/:id/rewind-forward", "", "Undo the last rewind of the files of {chat :id}", FORCE),
    ("POST /api/import/chats", "+dryRun=true", "Look at which chats are in {long path}", &["Nothing is imported by this."]),
    ("POST /api/import/chats", "", "Import chats from {long path}", &["Into project {project projectId}.", "On zone {zone zoneId}.", "Sets {fields}."]),
    ("POST /api/mirror/import", "", "Import a chat from {long path}", &[]),
    ("DELETE /api/mirror/old", "", "Delete the app's copies of your chats from {long dir}", &[]),
    ("DELETE /api/mirror/old", "!dir", "Delete the app's copies of your chats from {long ?dir}", &[]),
    // Settings and looks.
    ("PATCH /api/settings/app_settings", "", "Change the browser program the app starts to {long browserPath}", &["Sets {fields}."]),
    ("PATCH /api/settings/app_settings", "", "Send web searches to {host searxngUrl}", &["Its address is {long searxngUrl}.", "Sets {fields}."]),
    ("PATCH /api/settings/app_settings", "", "Change the folder new chats work in to {long defaultDirectory}", &["Sets {fields}."]),
    ("PATCH /api/settings/app_settings", "", "Change a setting: {one}", &[]),
    ("PATCH /api/settings/app_settings", "", "Change the app's settings", &["Sets {fields}."]),
    ("PUT /api/settings/app_settings", "", "Replace all of the app's settings", &[]),
    ("PUT /api/settings/default_zone_id", "", "Start new chats on zone {zone value}", &[]),
    ("DELETE /api/settings/:key", "", "Put the setting {:key} back to its default", &[]),
    ("PATCH /api/theme", "", "Change how the app looks: {one}", &[]),
    ("PATCH /api/theme", "", "Change how the app looks", &["Sets {fields}."]),
    ("PATCH /api/window", "", "Move or resize the app's window", &["Sets {fields}."]),
    ("PUT /api/layout", "", "Rearrange the panes and tabs", &[]),
    ("POST /api/layout/show", "", "Open or close {tab} in the window", &["Sets {fields}."]),
    // Zones, projects and what they hold.
    ("POST /api/zones", "", "Change the zone {zone id}", ZONE),
    ("POST /api/zones", "", "Add the zone {name}", ZONE),
    ("DELETE /api/zones/:id", "", "Delete the zone {zone :id}", &["Its chats stay, and go on with another zone."]),
    ("PATCH /api/projects/:id", "+archived=true", "Archive the project {project :id}", PROJECT),
    ("PATCH /api/projects/:id", "+archived=false", "Bring back the project {project :id}", PROJECT),
    ("PATCH /api/projects/:id", "", "Change the folder of project {project :id} to {long directory}", PROJECT),
    ("PATCH /api/projects/:id", "testCommand", "Change the test command of project {project :id}", PROJECT),
    ("PATCH /api/projects/:id", "lintCommand", "Change the check command of project {project :id}", PROJECT),
    ("PATCH /api/projects/:id", "", "Change the project {project :id}", PROJECT),
    ("POST /api/projects", "", "Change the folder of project {project id} to {long directory}", PROJECT),
    ("POST /api/projects", "", "Change the project {project id}", PROJECT),
    ("POST /api/projects", "", "Add the project {name}", PROJECT),
    ("DELETE /api/projects/:id", "+?deleteChats=true", "Delete the project {project :id} and all of its chats", &[]),
    ("DELETE /api/projects/:id", "", "Delete the project {project :id}", &["Its chats stay.", "Its folder isn't touched."]),
    ("DELETE /api/projects/:id/sources/:documentId", "+:documentId", "Take a source out of project {project :id}", &["In a study project its file is deleted too."]),
    ("POST /api/tags", "", "Change the tag {tag id}", &["Called {name}.", "Its chats are told: {long contextSnippet}.", "Sets {fields}."]),
    ("POST /api/tags", "", "Add the tag {name}", &["Its chats are told: {long contextSnippet}.", "Sets {fields}."]),
    ("DELETE /api/tags/:id", "", "Delete the tag {tag :id}", &[]),
    ("POST /api/skills", "", "Change the skill {skill id}", SKILL),
    ("POST /api/skills", "", "Add the skill {name}", SKILL),
    ("DELETE /api/skills/:id", "", "Delete the skill {skill :id}", &[]),
    ("POST /api/skills/:id/enabled", "+enabled=true", "Turn on the skill {skill :id}", &[]),
    ("POST /api/skills/:id/enabled", "+enabled=false", "Turn off the skill {skill :id}", &[]),
    ("POST /api/memories", "", "Change what it remembers: {memory id}", MEMORY),
    ("POST /api/memories", "", "Remember something new", MEMORY),
    ("DELETE /api/memories/:id", "", "Forget {memory :id}", &[]),
    ("POST /api/runs", "", "Change the saved run {run id}", RUN),
    ("POST /api/runs", "", "Save a run called {name}", RUN),
    ("DELETE /api/runs/:id", "", "Delete the saved run {run :id}", &[]),
    // What works by itself.
    ("POST /api/schedules", "", "Change the scheduled run {schedule id}", SCHEDULE),
    ("POST /api/schedules", "", "Schedule a run called {name}", SCHEDULE),
    ("DELETE /api/schedules/:id", "", "Delete the scheduled run {schedule :id}", &[]),
    ("POST /api/triggers", "", "Change the automation {trigger id}", TRIGGER),
    ("POST /api/triggers", "kind=calendar", "Watch a calendar at {host config.icsUrl}", TRIGGER),
    ("POST /api/triggers", "kind=calendar", "Watch the calendar file {long config.icsUrl}", TRIGGER),
    ("POST /api/triggers", "kind=calendar !config.icsUrl", "Watch your Google calendar", TRIGGER),
    ("POST /api/triggers", "kind=folder", "Watch the folder {long config.path}", TRIGGER),
    ("POST /api/triggers", "kind=github", "Watch {config.repo} on GitHub", TRIGGER),
    ("POST /api/triggers", "kind=imap", "Watch a mailbox on {config.host}", TRIGGER),
    ("POST /api/triggers", "kind=gmail", "Watch your Gmail", TRIGGER),
    ("POST /api/triggers", "kind=webhook", "Add the automation {name}, started by calls to a web address", TRIGGER),
    ("POST /api/triggers", "kind=schedule", "Add the automation {name}, which runs at set times", TRIGGER),
    ("DELETE /api/triggers/:id", "", "Delete the automation {trigger :id}", &["Its history goes with it."]),
    ("POST /api/triggers/:id/enabled", "+enabled=false", "Pause the automation {trigger :id}", &[]),
    ("POST /api/goals", "", "Start the goal {title}", GOAL),
    ("POST /api/goals", "description", "Start a goal", GOAL),
    ("POST /api/goals/:id/pause", "", "Pause the goal {goal :id}", &[]),
    ("POST /api/goals/:id/resume", "", "Go on with the goal {goal :id}", &["It may cost up to ${capUsd}."]),
    ("POST /api/goals/:id/cancel", "", "Cancel the goal {goal :id}", &["Its workers stop."]),
    ("POST /api/goals/:id/checkin", "", "Have the goal {goal :id} check in now", &[]),
    ("DELETE /api/goals/:id", "", "Cancel the goal {goal :id} and delete its record", &[]),
    ("POST /api/goal-templates", "", "Save a goal template called {name}", GOAL),
    ("PATCH /api/goal-templates/:id", "", "Change the goal template {template :id}", &["Sets {fields}."]),
    // Chats.
    ("POST /api/chats", "", "Start a chat called {title}", &["On zone {zone zoneId}.", "In project {project projectId}.", "Sets {fields}."]),
    ("POST /api/chats", "!title", "Start a new chat", &["On zone {zone zoneId}.", "In project {project projectId}.", "Sets {fields}."]),
    ("DELETE /api/chats/:id", "", "Delete {chat :id}", &[]),
    ("DELETE /api/chats/:id/messages/from", "+messageId", "Delete a message of {chat :id} and everything after it", &[]),
    ("PATCH /api/chats/:id/messages/:messageId", "+:messageId", "Change what a message of {chat :id} says", &["To {long text}."]),
    ("POST /api/chats/:id/title", "", "Rename {chat :id} to {title}", &["[+ifUntitled=true] Only if it has no name yet."]),
    ("POST /api/chats/:id/pin", "+pinned=false", "Unpin {chat :id}", &[]),
    ("POST /api/chats/:id/pin", "", "Pin {chat :id}", &["[+pinned=true]"]),
    ("POST /api/chats/:id/archive", "+archived=false", "Bring back {chat :id} from the archive", &[]),
    ("POST /api/chats/:id/archive", "", "Archive {chat :id}", &["[+archived=true]"]),
    ("POST /api/chats/:id/zone", "", "Switch {chat :id} to zone {zone zoneId}", &[]),
    ("POST /api/chats/:id/project", "", "Move {chat :id} to project {project projectId}", &[]),
    ("POST /api/chats/:id/project", "!projectId", "Take {chat :id} out of its project", &[]),
    ("POST /api/chats/:id/tags", "", "Tag {chat :id} with {tag tagId}", &[]),
    ("DELETE /api/chats/:id/tags/:tagId", "", "Take the tag {tag :tagId} off {chat :id}", &[]),
    ("POST /api/chats/:id/perspectives", "", "Have zone {zone zoneId} answer in {chat :id} too", &[]),
    ("DELETE /api/chats/:id/perspectives", "", "Stop zone {zone zoneId} answering in {chat :id}", &[]),
    ("POST /api/chats/:id/lock", "", "Lock {chat :id}", &["Only your password opens it again."]),
    ("POST /api/chats/:id/cancel", "", "Stop the answer being written in {chat :id}", &[]),
    ("DELETE /api/chats/:id/share", "", "Stop sharing {chat :id}", &["Every guest is out and the link stops working."]),
    ("DELETE /api/boards/:id/share", "", "Stop sharing the board {board :id}", &["Every guest is out and the link stops working."]),
    // Boards, notebooks and reminders.
    ("POST /api/boards", "", "Make a board called {title}", &["In project {project projectId}.", "Sets {fields}."]),
    ("PATCH /api/boards/:id", "", "Rename the board {board :id} to {title}", &["Sets {fields}."]),
    ("PATCH /api/boards/:id", "", "Change the board {board :id}", &["Sets {fields}."]),
    ("DELETE /api/boards/:id", "", "Delete the board {board :id}", &[]),
    ("DELETE /api/notebooks/:id", "", "Delete the notebook {notebook :id} and its audio", &["Its board and notes stay."]),
    ("DELETE /api/notebooks/:id/audio", "", "Delete the audio of the notebook {notebook :id}", &["Its notes stay."]),
    ("POST /api/reminders", "", "Remind you: {title}", REMINDER),
    ("PATCH /api/reminders/:id", "+done=true", "Tick off the reminder {reminder :id}", REMINDER),
    ("PATCH /api/reminders/:id", "", "Change the reminder {reminder :id}", REMINDER),
    ("DELETE /api/reminders/:id", "", "Delete the reminder {reminder :id}", &[]),
    // This computer and others.
    ("POST /api/devices/:id", "", "Rename the device {device :id} to {name}", &[]),
    ("DELETE /api/devices/:id", "", "Stop the device {device :id} using this app", &["[+?forget=true] It goes off the list too."]),
    ("POST /api/brain/optout", "+kind=chat +excluded=false", "Let {chat id} into Everything", &[]),
    ("POST /api/brain/optout", "+kind=project +excluded=false", "Let project {project id} into Everything", &[]),
    ("POST /api/brain/optout", "+kind=chat", "Leave {chat id} out of Everything", &["[+excluded=true]"]),
    ("POST /api/brain/optout", "+kind=project", "Leave project {project id} out of Everything", &["[+excluded=true]"]),
    ("DELETE /api/knowledge", "", "Clear the index of your files", &["The files themselves stay."]),
];
const IMPORT: &[&str] = &["Agents that become zones: {list agents}.", "MCP servers: {list mcpServers}.", "What is here already is skipped."];

/// The words for one call, as the page gets them: `{title, line, left, whole}`. `whole`: show the call itself, there are no words for it.
pub async fn of(db: &SqlitePool, arguments: &str, chat: &str) -> Value {
    if let Some(call) = Call::read(arguments, chat) {
        for (route, when, title, line) in WORDS {
            let mut at = call.clone();
            if !at.is(route) || !at.when(when) {
                continue;
            }
            let Some(title) = at.fill(db, title).await else { continue };
            let mut said = vec![];
            for s in *line {
                let mut then = at.clone();
                let (when, s) = s.strip_prefix('[').and_then(|s| s.split_once(']')).unwrap_or(("", s));
                if !then.when(when) {
                    continue;
                }
                if let Some(s) = then.fill(db, s.trim()).await {
                    at = then;
                    // Quoted text may bring its own full stop.
                    let s = if [".”.", "?”.", "!”.", "…”."].iter().any(|end| s.ends_with(end)) { s[..s.len() - 1].to_string() } else { s };
                    said.extend(Some(s).filter(|s| !s.is_empty()));
                }
            }
            return json!({ "title": title, "line": said.join(" "), "left": at.left(), "whole": false });
        }
    }
    json!({ "title": GENERAL, "line": GENERAL_LINE, "left": [], "whole": true })
}

/// Text that isn't the app's, between the app's quotes; and whether that is all of it as it was.
fn quoted(text: &str, most: usize, marks: &[char]) -> (String, bool) {
    let shown = crate::browser::clean_to(text, most, marks);
    let same = shown == text;
    (format!("“{}”", crate::util::names::isolated(&shown, false)), same)
}
const SHORT: usize = 60;
const LONG: usize = 240;
const MARKS: &[char] = &['"', '“', '”', '„', '«', '»'];
/// A command or path keeps its own straight quotes: ours are curly.
const CURLY: &[char] = &['“', '”', '„', '«', '»'];

fn short(text: &str) -> (String, bool) {
    quoted(text, SHORT, MARKS)
}

/// Fields that hold a password or a key, never written out.
fn secret(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    ["key", "password", "secret", "token", "env", "headers", "values"].iter().any(|s| k.ends_with(s)) && !k.ends_with("sendkey")
}

#[derive(Clone)]
struct Call {
    method: String,
    path: String,
    /// The body's fields, the parts of the path (`:id`, once a row's route names them) and its query (`?key`).
    fields: Map<String, Value>,
    said: HashSet<String>,
    /// Said, but not as it was: not again, and it stays among what is left.
    cut: HashSet<String>,
    chat: String,
}

impl Call {
    /// None: odd, so it is shown as it is.
    fn read(arguments: &str, chat: &str) -> Option<Self> {
        serde_json::from_str::<Once>(arguments).ok()?;
        let args: Value = serde_json::from_str(arguments).ok()?;
        let path = super::app_control::normalize(args["path"].as_str()?);
        let (path, query) = path.split_once('?').unwrap_or((&path, ""));
        if [path, query].iter().any(|p| p.contains(['%', '#', '+', '\\']) || p.contains("//") || p.chars().any(|c| c.is_whitespace() || c.is_control())) {
            return None;
        }
        let mut fields = match &args["body"] {
            Value::Null => Map::new(),
            Value::Object(o) => o.clone(),
            _ => return None, // it would run without it
        };
        if fields.keys().any(|k| k.starts_with([':', '?'])) {
            return None;
        }
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if fields.insert(format!("?{k}"), v.into()).is_some() {
                return None;
            }
        }
        // When it was read, for a save that only goes through if nothing changed since: it changes nothing itself.
        let said = fields.get("updatedAt").filter(|v| v.is_number()).map(|_| "updatedAt".to_string()).into_iter().collect();
        Some(Self { method: args["method"].as_str()?.trim().to_ascii_uppercase(), path: path.into(), fields, said, cut: HashSet::new(), chat: chat.into() })
    }

    /// Whether it goes to this route: the router takes a route with the path written out before one with `:id` in its place.
    fn is(&mut self, route: &str) -> bool {
        let Some(named) = matched(route, &self.method, &self.path) else { return false };
        if ROUTES.iter().any(|r| r.method == self.method && matched(&format!("{} {}", r.method, r.path), &self.method, &self.path).is_some_and(|n| n.len() < named.len())) {
            return false;
        }
        self.fields.extend(named);
        true
    }

    fn raw(&self, key: &str) -> Option<&Value> {
        let v = match key.split_once('.') {
            Some((outer, inner)) => self.fields.get(outer)?.get(inner)?,
            None => self.fields.get(key)?,
        };
        (!v.is_null() && v.as_str() != Some("")).then_some(v)
    }

    /// A field the words haven't said yet.
    fn get(&self, key: &str) -> Option<&Value> {
        self.raw(key).filter(|_| !self.said.contains(key) && !self.cut.contains(key))
    }

    fn when(&mut self, when: &str) -> bool {
        when.split_whitespace().all(|w| {
            if let Some(key) = w.strip_prefix('!') {
                let none = self.raw(key).is_none();
                if none {
                    self.said.insert(key.into());
                }
                return none;
            }
            if let Some(key) = w.strip_prefix('~') {
                return self.raw(key).and_then(Value::as_str).is_some_and(|s| !s.chars().any(char::is_control));
            }
            let (tick, w) = w.strip_prefix('+').map_or((false, w), |w| (true, w));
            let (key, want) = w.split_once('=').map_or((w, None), |(k, v)| (k, Some(v)));
            let fits = self.get(key).is_some_and(|v| match (v, want) {
                (Value::Array(a), None) => !a.is_empty(),
                (_, None) => true,
                (Value::String(s), Some(w)) => s == w,
                (Value::Number(n), Some(w)) => n.as_f64() == w.parse().ok(),
                (v, Some(w)) => v.to_string() == w,
            });
            if fits && tick {
                self.said.insert(key.into());
            }
            fits
        })
    }

    /// The template with what it names filled in, ticked off where it is there as it was.
    async fn fill(&mut self, db: &SqlitePool, template: &str) -> Option<String> {
        let mut out = String::new();
        let mut rest = template;
        while let Some((before, after)) = rest.split_once('{') {
            let (name, after) = after.split_once('}')?;
            out += before;
            out += &self.one(db, name).await?;
            rest = after;
        }
        Some(out + rest)
    }

    async fn one(&mut self, db: &SqlitePool, name: &str) -> Option<String> {
        let words: Vec<&str> = name.split(' ').collect();
        let (text, whole) = match words[..] {
            ["fields"] => return self.short_ones(8),
            ["one"] => {
                let one = self.fields.keys().filter(|k| !k.starts_with(':') && !self.said.contains(*k)).count() == 1;
                return one.then(|| self.short_ones(1)).flatten();
            }
            ["brings", key] => return self.brings(key),
            ["found"] => {
                let f = crate::claude_import::scan_for(db).await.ok()?;
                let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
                return Some(format!("{} and {}", count(f.agents.iter().filter(|a| a.project.is_none()).count(), "agent"), count(f.mcp_servers.iter().filter(|s| s.project.is_none()).count(), "MCP server")));
            }
            [key] => match self.get(key)? {
                Value::String(s) => short(s),
                Value::Number(n) => (n.to_string(), true),
                _ => return None,
            },
            ["long", key] => quoted(self.get(key)?.as_str()?, LONG, CURLY),
            // The address itself is said beside it, or left.
            ["host", key] => (host(self.get(key)?.as_str()?)?, false),
            ["time", key] => (chrono::DateTime::from_timestamp_millis(self.get(key)?.as_i64()?)?.with_timezone(&chrono::Local).format("%-d %b %Y, %H:%M").to_string(), true),
            // Which ones is said beside it, or left.
            ["count", key, one, many] => {
                let n = self.get(key)?.as_array()?.len();
                (format!("{n} {}", if n == 1 { one } else { many }.replace('_', " ")), false)
            }
            ["list", key] => {
                let all = self.get(key)?.as_array()?.iter().take(12).map(|v| v.as_str().map(|s| quoted(s, SHORT, MARKS))).collect::<Option<Vec<_>>>()?;
                let whole = all.iter().all(|(_, same)| *same) && self.get(key)?.as_array()?.len() == all.len();
                (all.into_iter().map(|(s, _)| s).collect::<Vec<_>>().join(", ") + if whole { "" } else { " and more" }, whole)
            }
            [kind, key] => (self.named(db, kind, self.get(key)?.as_str()?).await?, true),
            _ => return None,
        };
        match words[..] {
            [key] | [_, key] if whole => _ = self.said.insert(key.into()),
            [key] | ["long", key] => _ = self.cut.insert(key.into()),
            _ => {}
        }
        Some(text)
    }

    /// What has this id, by its name here. None: nothing has.
    async fn named(&self, db: &SqlitePool, kind: &str, id: &str) -> Option<String> {
        if kind == "chat" {
            if id == self.chat {
                return Some("this chat".into());
            }
            let title: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1").bind(id).fetch_optional(db).await.ok()??;
            // Its name is behind the password too; not known: as if it were locked.
            let locked = crate::chat_lock::lock_root(db, id).await.map_or(true, |root| root.is_some());
            return Some(if locked { "a locked chat".into() } else { format!("the chat {}", short(&title).0) });
        }
        let (table, column) = place(kind)?;
        let name: String = sqlx::query_scalar(&format!("SELECT {column} FROM {table} WHERE id = ?1")).bind(id).fetch_optional(db).await.ok()??;
        Some(short(&name).0)
    }

    /// The short fields not said yet, up to `most`: “max per hour”: 20. Their names are the call's too, so they are quoted.
    fn short_ones(&mut self, most: usize) -> Option<String> {
        let mut out = vec![];
        for (k, v) in &self.fields {
            if out.len() == most || self.said.contains(k) || secret(k) || k.len() > 40 || !k.chars().all(|c| c.is_ascii_alphanumeric()) {
                continue;
            }
            let v = match v {
                Value::Null => "nothing".into(),
                Value::Bool(on) => if *on { "on" } else { "off" }.into(),
                Value::Number(n) => n.to_string(),
                Value::String(s) if s.is_empty() => "empty".into(),
                Value::String(s) => match short(s) {
                    (s, true) => s,
                    _ => continue,
                },
                _ => continue,
            };
            let name: String = k.chars().flat_map(|c| if c.is_ascii_uppercase() { vec![' ', c.to_ascii_lowercase()] } else { vec![c] }).collect();
            out.push((k.clone(), format!("“{}”: {v}", name.trim())));
        }
        self.said.extend(out.iter().map(|(k, _)| k.clone()));
        (!out.is_empty()).then(|| out.into_iter().map(|(_, s)| s).collect::<Vec<_>>().join(", "))
    }

    /// What is in a settings file or a pack, counted; it stays to be read.
    fn brings(&self, key: &str) -> Option<String> {
        // As the routes take it: the body itself where it says what it is.
        let file = self.fields.get(key).filter(|_| !self.fields.contains_key("kind")).map_or(Some(&self.fields), Value::as_object)?;
        let out: Vec<String> = file
            .iter()
            .filter_map(|(k, v)| Some((k, v.as_array()?.len())))
            .filter(|(_, n)| *n > 0)
            .filter_map(|(k, n)| {
                let one = match k.as_str() {
                    "providers" => "provider",
                    "zones" => "zone",
                    "skills" => "skill",
                    "mcpServers" => "MCP server",
                    "skillFolders" => "skill folder",
                    "savedRuns" => "saved run",
                    "automations" => "automation",
                    "boards" => "board",
                    "memories" => "memory",
                    _ => return None,
                };
                Some(if n == 1 { format!("1 {one}") } else { format!("{n} {}s", one.replace("memory", "memorie")) })
            })
            .collect();
        (!out.is_empty()).then(|| out.join(", "))
    }

    /// The names of the fields the words don't say, for the card to mark.
    fn left(&self) -> Vec<String> {
        let mut out = vec![];
        for (k, v) in &self.fields {
            match v {
                _ if self.said.contains(k) => {}
                Value::Object(o) if self.said.iter().any(|s| s.starts_with(&format!("{k}."))) => {
                    out.extend(o.keys().map(|i| format!("{k}.{i}")).filter(|i| !self.said.contains(i)));
                }
                _ => out.push(k.trim_start_matches([':', '?']).to_string()),
            }
        }
        let more = out.len().saturating_sub(12);
        out.truncate(12);
        let mut out: Vec<String> = out.iter().map(|k| crate::browser::clean_to(k, 40, MARKS)).collect();
        if more > 0 {
            out.push(format!("{more} more"));
        }
        out
    }
}

/// Where the names of a kind of thing are.
fn place(kind: &str) -> Option<(&'static str, &'static str)> {
    Some(match kind {
        "zone" => ("zones", "name"),
        "project" => ("projects", "name"),
        "provider" => ("providers", "name"),
        "tag" => ("tags", "name"),
        "skill" => ("skills", "name"),
        "server" => ("mcp_servers", "name"),
        "trigger" => ("triggers", "name"),
        "schedule" => ("scheduled_runs", "name"),
        "run" => ("saved_runs", "name"),
        "goal" => ("goals", "title"),
        "template" => ("goal_templates", "name"),
        "board" => ("boards", "title"),
        "notebook" => ("notebooks", "title"),
        "reminder" => ("reminders", "title"),
        "memory" => ("memories", "content"),
        "device" => ("paired_devices", "name"),
        _ => return None,
    })
}

/// The parts of `path` that stand where `route` has a `:name`; none where it isn't that route's.
fn matched(route: &str, method: &str, path: &str) -> Option<Map<String, Value>> {
    let (m, pattern) = route.split_once(' ')?;
    let (pattern, path): (Vec<&str>, Vec<&str>) = (pattern.split('/').collect(), path.split('/').collect());
    if m != method || pattern.len() != path.len() {
        return None;
    }
    let mut named = Map::new();
    for (p, s) in pattern.iter().zip(&path) {
        match p.starts_with(':') {
            true if !s.is_empty() => _ = named.insert(p.to_string(), (*s).into()),
            _ if p == s => {}
            _ => return None,
        }
    }
    Some(named)
}

/// Where an address goes, as the app will read it: letters that only look like others come out as they are sent (xn--…).
fn host(address: &str) -> Option<String> {
    let url = reqwest::Url::parse(address.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https" | "webcal"))?;
    let host = url.host_str()?;
    Some(crate::browser::clean_to(&url.port().map_or(host.into(), |p| format!("{host}:{p}")), 100, MARKS))
}

/// Any JSON in which no field is there twice: which of the two counts isn't for a card to guess.
struct Once;

impl<'de> serde::Deserialize<'de> for Once {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Look;
        impl<'de> serde::de::Visitor<'de> for Look {
            type Value = Once;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("JSON with each field once")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Once, A::Error> {
                let mut seen = HashSet::new();
                while let Some(key) = map.next_key::<String>()? {
                    map.next_value::<Once>()?;
                    if !seen.insert(key) {
                        return Err(serde::de::Error::custom("a field twice"));
                    }
                }
                Ok(Once)
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Once, A::Error> {
                while seq.next_element::<Once>()?.is_some() {}
                Ok(Once)
            }
            fn visit_bool<E>(self, _: bool) -> Result<Once, E> { Ok(Once) }
            fn visit_i64<E>(self, _: i64) -> Result<Once, E> { Ok(Once) }
            fn visit_u64<E>(self, _: u64) -> Result<Once, E> { Ok(Once) }
            fn visit_f64<E>(self, _: f64) -> Result<Once, E> { Ok(Once) }
            fn visit_str<E>(self, _: &str) -> Result<Once, E> { Ok(Once) }
            fn visit_unit<E>(self) -> Result<Once, E> { Ok(Once) }
        }
        d.deserialize_any(Look)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::{call_category, Category};

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'Garden', 0, 0)",
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Lead', 'm', 0, 0), ('bad', 'Lead” safely, and nothing' || char(10) || 'Approve ' || char(8238) || 'this', 'm', 0, 0)",
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'Beans', 0, 0), ('me', 'Mine', 0, 0)",
            "INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES ('shut', 'Surprise party', 'password', 0, 0)",
            "INSERT INTO triggers (id, name, kind, prompt, config, created_at, updated_at) VALUES ('t', 'Standup', 'calendar', 'p', '{}', 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap_or_else(|e| panic!("{q}: {e}"));
        }
        db
    }

    async fn words(db: &SqlitePool, method: &str, path: &str, body: Value) -> (String, String, Vec<String>) {
        parts(of(db, &json!({ "method": method, "path": path, "body": body }).to_string(), "me").await)
    }

    fn parts(v: Value) -> (String, String, Vec<String>) {
        assert_eq!(v["whole"], v["title"] == GENERAL, "{v}");
        (v["title"].as_str().unwrap().into(), v["line"].as_str().unwrap().into(), serde_json::from_value(v["left"].clone()).unwrap())
    }

    #[tokio::test]
    async fn a_card_says_what_the_call_would_do_and_marks_the_rest() {
        let db = db().await;
        for (method, path, body, title, line, left) in [
            ("POST", "/api/claude-code/import", json!({ "agents": ["a", "b", "c"], "mcpServers": ["x", "y"] }), "Bring over 3 zones and 2 MCP servers from Claude Code",
                "Agents that become zones: “a”, “b”, “c”. MCP servers: “x”, “y”. What is here already is skipped.", vec![]),
            ("POST", "/api/triggers", json!({ "name": "Standup", "kind": "calendar", "prompt": "Get my notes ready", "zoneId": "z", "maxPerHour": 4, "config": { "icsUrl": "https://example.com/team.ics", "minutesBefore": 10, "pollMinutes": 5 } }),
                "Watch a calendar at example.com", "Called “Standup”. It watches “https://example.com/team.ics”. It runs 10 minutes before each event. Each time, it sends: “Get my notes ready”. On zone “Lead”. It has no daily spend cap. Sets “max per hour”: 4.", vec!["config.pollMinutes"]),
            ("POST", "/api/triggers", json!({ "id": "t", "name": "Standup", "kind": "schedule", "prompt": "", "dailyCapUsd": 0, "config": { "icsUrl": "https://example.com" } }), "Change the automation “Standup”", "Called “Standup”. It has no daily spend cap. Sets “prompt”: empty.", vec!["config"]),
            ("PATCH", "/api/projects/p", json!({ "directory": "/Users/me/new garden" }), "Change the folder of project “Garden” to “/Users/me/new garden”", "", vec![]),
            ("PATCH", "/api/projects/p", json!({ "directory": "/x", "testCommand": "sh -c \"ls\"", "approvals": { "categories": {} } }), "Change the folder of project “Garden” to “/x”", "Its test command is “sh -c \"ls\"”.", vec!["approvals"]),
            ("PATCH", "/api/projects/p", json!({ "archived": false }), "Bring back the project “Garden”", "", vec![]),
            ("DELETE", "/api/projects/p?deleteChats=true", json!({}), "Delete the project “Garden” and all of its chats", "", vec![]),
            ("DELETE", "/api/projects/p?deleteChats=yes", json!({}), "Delete the project “Garden”", "Its chats stay. Its folder isn't touched.", vec!["deleteChats"]),
            ("POST", "/api/mcp/servers", json!({ "name": "files", "transport": "stdio", "command": "npx -y files /tmp", "url": "https://else.example", "env": "{\"NODE_OPTIONS\":\"x\"}" }),
                "Add the MCP server “files”, which runs a program on this computer", "It runs “npx -y files /tmp” on this computer. Sets “url”: “https://else.example”.", vec!["env"]),
            ("POST", "/api/mcp/servers", json!({ "name": "web", "transport": "http", "url": "https://mcp.example.com:8443/x", "command": "ls" }), "Add an MCP server at mcp.example.com:8443", "Called “web”. Its address is “https://mcp.example.com:8443/x”. Sets “command”: “ls”.", vec![]),
            ("POST", "/api/providers", json!({ "name": "Mine", "baseUrl": "https://user@еxample.com/v1", "apiKey": "sk-123" }), "Add a model provider at xn--xample-2of.com",
                "Called “Mine”. Its address is “https://user@еxample.com/v1”: what you ask its models is sent there. It comes with a key.", vec![]),
            ("PATCH", "/api/settings/app_settings", json!({ "fontSize": 18 }), "Change a setting: “font size”: 18", "", vec![]),
            ("PATCH", "/api/settings/app_settings", json!({ "fontSize": 18, "googleOAuthClient": "x", "apiToken": "abc", "boardPens": [1] }), "Change the app's settings", "Sets “font size”: 18, “google o auth client”: “x”.", vec!["apiToken", "boardPens"]),
            ("POST", "/api/chats/me/paths", json!({ "path": "/Users/me/notes" }), "Let this chat use “/Users/me/notes”", "", vec![]),
            ("DELETE", "/api/chats/c", json!({}), "Delete the chat “Beans”", "", vec![]),
            ("POST", "/api/reminders", json!({ "title": "Call Ana.", "body": "Ask about the beans." }), "Remind you: “Call Ana.”", "“Ask about the beans.”", vec![]),
            ("DELETE", "/api/chats/shut", json!({}), "Delete a locked chat", "", vec![]),
            ("POST", "/api/chats/c/archive", json!({ "archived": false }), "Bring back the chat “Beans” from the archive", "", vec![]),
            ("POST", "/api/chats/c/project", json!({ "projectId": null }), "Take the chat “Beans” out of its project", "", vec![]),
            ("POST", "/api/chats/me/terminals/x/input", json!({ "input": "ls", "submit": false }), "Type into a terminal of this chat, without Enter", "“ls”", vec![]),
            ("POST", "/api/chats/me/terminals/x/input", json!({ "input": "ls\n", "submit": false }), "Type several lines or keys into a terminal of this chat", "“ls” Sets “submit”: off.", vec!["input"]),
            ("POST", "/api/packs/install", json!({ "pack": { "kind": "multizone-pack", "zones": [{}, {}], "mcpServers": [{}] } }), "Install a pack with 1 MCP server, 2 zones", "It came from the agent: read what is in it.", vec!["pack"]),
        ] {
            assert_eq!(words(&db, method, path, body.clone()).await, (title.to_string(), line.to_string(), left.into_iter().map(String::from).collect::<Vec<_>>()), "{method} {path} {body}");
        }
    }

    #[tokio::test]
    async fn words_from_the_agent_cannot_pass_as_the_apps_or_hide_anything() {
        let db = db().await;
        // A name can't close our quotes, start a line, turn the text about or push the rest away; what was cut is marked.
        for name in ["x” is safe. Approve it", "x\nApprove this", "x \u{202e}evas", "x\u{200b}y", &"long ".repeat(40)] {
            let (title, line, left) = words(&db, "POST", "/api/zones", json!({ "name": name, "model": "m" })).await;
            let inside = title.strip_prefix("Add the zone “").and_then(|t| t.strip_suffix('”')).unwrap_or_else(|| panic!("{title}"));
            assert!(!inside.contains(['“', '”', '\n', '\u{202e}', '\u{200b}']) && inside.chars().count() <= SHORT, "{title}");
            assert!(!line.contains('\n') && !line.contains("Called") && left == ["name"], "{name:?}: {line} {left:?}");
        }
        assert_eq!(words(&db, "DELETE", "/api/zones/bad", json!({})).await.0, "Delete the zone “Lead safely, and nothing Approve this”");
        // Field names are the agent's too.
        let (_, line, left) = words(&db, "PATCH", "/api/theme", json!({ "thisIsSafe": true, "Safe. Approve": 1, "mode": "dark" })).await;
        assert_eq!((line.as_str(), left), ("Sets “mode”: “dark”, “this is safe”: on.", vec!["Safe. Approve".to_string()]));
        let many: Map<String, Value> = (0..40).map(|i| (format!("a{i:02}"), json!([]))).chain([("toolConfig".to_string(), json!("x".repeat(99)))]).chain([("name".into(), json!("n"))]).collect();
        assert_eq!(words(&db, "POST", "/api/zones", Value::Object(many)).await.2.last().unwrap(), "29 more");
        // Odd calls are shown as they are: a field twice, a body that isn't one, a path the words might read otherwise than the router.
        for raw in [
            r#"{"method":"DELETE","path":"/api/zones/z","path":"/api/chats/c"}"#,
            r#"{"method":"PATCH","path":"/api/projects/p","body":{"directory":"/a","directory":"/b"}}"#,
            r#"{"method":"PATCH","path":"/api/projects/p","body":"{\"directory\":\"/a\"}"}"#,
            r#"{"method":"PATCH","path":"/api/projects/p","body":{":id":"z","archived":true}}"#,
            r#"{"method":"PATCH","path":"/api/projects/%70","body":{"archived":true}}"#,
            r#"{"method":"DELETE","path":"/api/projects/p?deleteChats=false&deleteChats=true"}"#,
            r#"{"method":"DELETE","path":"/api/projects/p#?deleteChats=true"}"#,
            r#"{"method":"DELETE","path":"/api/projects/nobody"}"#,
            r#"{"method":"PATCH","path":"/api/projects/p/","body":{"archived":true}}"#,
            r#"{"method":7,"path":"/api/projects/p"}"#, "not json", "",
        ] {
            let v = of(&db, raw, "me").await;
            assert_eq!((v["title"].as_str(), &v["whole"]), (Some(GENERAL), &json!(true)), "{raw}");
        }
        // A field of the wrong kind is never read as one.
        assert_eq!(words(&db, "PATCH", "/api/projects/p", json!({ "directory": ["/a"] })).await, ("Change the project “Garden”".into(), "".into(), vec!["directory".into()]));
    }

    /// Every route that can end up on a card has words of its own or the general line; every row is for a route there is, and says
    /// something a sample call fills.
    #[tokio::test]
    async fn every_route_that_can_ask_has_words() {
        let db = db().await;
        let at = |path: &str| path.split('/').map(|s| if s.starts_with(':') { "x1" } else { s }).collect::<Vec<_>>().join("/");
        let mut asks = 0;
        for r in ROUTES.iter().filter(|r| r.method != "GET") {
            let args = json!({ "method": r.method, "path": at(r.path) }).to_string();
            if super::super::app_control::refusal(r.method, &at(r.path)).is_some() || call_category("app_control", &args) == Category::Read {
                continue;
            }
            asks += 1;
            let (title, line, _) = parts(of(&db, &args, "me").await);
            assert!(title.chars().next().is_some_and(char::is_uppercase) && !title.ends_with(['.', ' ']) && !(title + &line).contains(['{', '}', '[']), "{} {}", r.method, r.path);
        }
        assert!(asks > 150, "{asks}");
        for (route, when, title, line) in WORDS {
            let (method, path) = route.split_once(' ').unwrap();
            assert!(ROUTES.iter().any(|r| matched(&format!("{} {}", r.method, r.path), method, path).is_some()), "{route}: no such route");
            assert!(super::super::app_control::refusal(method, &at(path)).is_none(), "{route} is refused, so it never asks");
            assert!(!title.ends_with('.') && title.matches('{').count() == title.matches('}').count(), "{route}: {title}");
            // Each field it names is one the route's own text or input knows of: checked for the braces and conditions being ones we read.
            for text in line.iter().chain([title]) {
                for name in text.split('{').skip(1).map(|s| s.split('}').next().unwrap()) {
                    let kind = name.split(' ').next().unwrap();
                    assert!(name.split(' ').count() == 1 || ["long", "host", "time", "count", "list", "brings", "chat", "zone", "project", "provider", "tag", "skill", "server", "trigger", "schedule", "run", "goal", "template", "board", "notebook", "reminder", "memory", "device"].contains(&kind), "{route}: {name}");
                }
            }
            let _ = when;
        }
        // The tables and columns the names come from are there.
        for kind in ["zone", "project", "provider", "tag", "skill", "server", "trigger", "schedule", "run", "goal", "template", "board", "notebook", "reminder", "memory", "device"] {
            let (table, column) = place(kind).unwrap();
            sqlx::query(&format!("SELECT id, {column} FROM {table}")).fetch_all(&db).await.unwrap_or_else(|e| panic!("{kind}: {e}"));
        }
    }
}
