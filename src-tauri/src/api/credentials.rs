//! Stored credentials as an agent sees them: that one is set, never what it is.
//!
//! Everything `app_read`/`app_control` gets back passes [`hide`] (in
//! [`super::call_in_process`]), so a route that echoes a row needs no care of its
//! own. An agent saves such a row with [`HIDDEN`] still in it, and the stored
//! value stays ([`provider_input`], [`mcp_input`], [`google_client_kept`]); it
//! stays with its address, too: a key the agent can't read it can't have sent
//! somewhere else either. The window, scripts and paired devices don't pass here.

use crate::api::FromAgent;
use crate::commands::mcp::McpServerInput;
use crate::commands::messages::{limit_from, limit_in, max_session_tokens};
use crate::commands::packs::{QUERY, SECRET};
use crate::commands::projects::approvals_looser;
use crate::commands::providers::ProviderInput;
use crate::commands::settings_bundle::{plan_against, read_local};
use crate::db::models::{McpServer, Provider, Zone, ZONE_COLS};
use crate::error::{AppError, AppResult};
use crate::triggers::TriggerInput;
use regex::Regex;
use serde_json::{Map, Value};
use sqlx::SqlitePool;
use std::sync::LazyLock;

/// What stands in for a stored value.
pub const HIDDEN: &str = "(hidden: set)";
pub const GOOGLE_CLIENT: &str = "googleOAuthClient";

/// Stands for a hidden part while the masks run, so one never reads another's words.
const MARK: &str = "\u{1}";
/// `https://name:password@host`
static USERINFO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(://)[^/\s]+@").unwrap());
/// `--api-key abc`, `--token=abc`, `API_KEY=abc`, `"Authorization: Bearer abc"`, `{"token":"abc"}`: one group before the value for each way of writing it.
static ARG: LazyLock<Regex> = LazyLock::new(|| {
    let name = r"(?:[\w-]*(?:key|token|secret|password|passwd|bearer)[\w-]*|(?:[\w-]*[_-])?(?:auth|authorization|pass|pwd|pat|jwt|cookie))";
    let set = format!(r#"{name}\\?["']?(?:=|:\s*)"#);
    let start = r#"(?:^|[\s"'\\=,;{])"#;
    Regex::new(&format!(
        r#"(?i)("{name}(?:=|:\s*))[^"]+|('{name}(?:=|:\s*))[^']+|({start}(?:--?{name}\s+|{set})\\?")(?:\\.|[^"\\])+|({start}(?:--?{name}\s+|{set})')[^']+|({start}{set})(?:(?:bearer|basic|token)\s+)?[^\s"']+|({start}--?{name}\s+)[^\s"'-][^\s"']*"#
    ))
    .unwrap()
});
/// `${NAME}` as a value: where the key is, not the key.
static VARIABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:(?:bearer|basic|token)\s+)?\$\{\w+\}$").unwrap());
/// A long path segment, the key itself in some hosted servers' addresses.
static SEGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"/([A-Za-z0-9_=:~+%-]{20,})[^/?#\s"']*"#).unwrap());
static WEB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\b(?:https?|wss?)://[^\s"']+"#).unwrap());

/// The credentials that look the same in an address and in a command line.
fn mark(s: &str) -> String {
    let s = USERINFO.replace_all(s, format!("${{1}}{MARK}@"));
    let s = QUERY.replace_all(&s, format!("${{1}}{MARK}"));
    SECRET.replace_all(&s, MARK).into_owned()
}

fn mark_url(s: &str) -> String {
    let s = mark(s);
    SEGMENT
        .replace_all(&s, |c: &regex::Captures| {
            let at = c.get(0).map_or(0, |m| m.start());
            // Not the `//host` part.
            let random = !s[..at].ends_with('/') && c[1].bytes().any(|b| b.is_ascii_digit()) && c[1].bytes().any(|b| b.is_ascii_alphabetic());
            if random { format!("/{MARK}") } else { c[0].to_string() }
        })
        .into_owned()
}

/// A web address without the credentials in it.
pub fn mask_url(s: &str) -> String {
    mark_url(s).replace(MARK, HIDDEN)
}

/// A command line without the credentials in it.
pub fn mask_command(s: &str) -> String {
    let s = ARG.replace_all(s, |c: &regex::Captures| {
        let before = c.iter().skip(1).flatten().next().map_or("", |m| m.as_str());
        if VARIABLE.is_match(&c[0][before.len()..]) { c[0].to_string() } else { format!("{before}{MARK}") }
    });
    mark(&WEB.replace_all(&s, |c: &regex::Captures| mark_url(&c[0]))).replace(MARK, HIDDEN)
}

/// [`mask_command`] for a command line already split: `--token` and its value are two items.
fn mask_args(args: &mut [Value]) {
    let mut flag = String::new();
    for a in args {
        let Some(arg) = a.as_str().map(str::to_string) else { continue };
        let after_flag = !arg.starts_with('-') && mask_command(&format!("{flag} x")).ends_with(HIDDEN);
        *a = if after_flag { HIDDEN.into() } else { mask_command(&arg).into() };
        flag = arg;
    }
}

fn object(v: Option<&str>) -> Map<String, Value> {
    v.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
}

fn mask_values(m: &mut Map<String, Value>) {
    m.values_mut().filter(|v| v.as_str() != Some("")).for_each(|v| *v = HIDDEN.into());
}

/// Hide the credential fields of every provider and MCP server in a reply.
fn walk(v: &mut Value) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(walk),
        Value::Object(o) => {
            let server = o.contains_key("transport");
            let started = o.contains_key("program");
            for (k, v) in o.iter_mut() {
                match (k.as_str(), &mut *v) {
                    ("apiKey", Value::String(s)) if !s.is_empty() => *s = HIDDEN.into(),
                    ("baseUrl", Value::String(s)) => *s = mask_url(s),
                    ("url", Value::String(s)) if server => *s = mask_url(s),
                    ("command", Value::String(s)) if server => *s = mask_command(s),
                    ("env" | "headers", Value::String(s)) if server => {
                        let mut m = object(Some(s));
                        // Not an object: nothing the app can use, and no telling what is in it.
                        if m.is_empty() && !matches!(s.trim(), "" | "{}") {
                            *s = HIDDEN.into();
                        } else if !m.is_empty() {
                            mask_values(&mut m);
                            *s = Value::Object(m).to_string();
                        }
                    }
                    ("env" | "headers", Value::Object(m)) if server => mask_values(m),
                    // The approval card's split command line.
                    ("args", Value::Array(a)) if started => mask_args(a),
                    (_, v) => walk(v),
                }
            }
        }
        _ => {}
    }
}

/// Stored values to blank wherever else they turn up (a file, a log, an error that quotes an address).
async fn known(db: &SqlitePool) -> Result<Vec<(String, String)>, sqlx::Error> {
    let mut values: Vec<String> = sqlx::query_scalar("SELECT api_key FROM providers WHERE api_key IS NOT NULL UNION ALL SELECT secret FROM triggers WHERE secret IS NOT NULL UNION ALL SELECT value FROM secrets")
        .fetch_all(db)
        .await?;
    let settings: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_optional(db).await?;
    let settings = object(settings.as_deref());
    values.extend(settings.get("apiToken").and_then(Value::as_str).map(str::to_string));
    let client = object(settings.get(GOOGLE_CLIENT).and_then(Value::as_str));
    values.extend([client.get("installed"), client.get("web")].into_iter().flatten().filter_map(|c| c.get("client_secret")).chain(client.get("client_secret")).filter_map(Value::as_str).map(str::to_string));

    let mut out = vec![];
    let servers: Vec<McpServer> = sqlx::query_as(&format!("SELECT {} FROM mcp_servers", crate::mcp::SERVER_COLS)).fetch_all(db).await?;
    for s in servers {
        for v in [&s.env, &s.headers].into_iter().flat_map(|j| object(j.as_deref()).into_iter()).filter_map(|(_, v)| v.as_str().map(str::to_string)) {
            // `Bearer abc` is the abc; a folder or an address in an env is no secret, and turns up all over.
            let word = v.split_whitespace().last().unwrap_or("");
            if !word.starts_with(['/', '~']) && !word.contains("://") {
                values.push(word.to_string());
            }
        }
        for (raw, masked) in [(&s.url, mask_url as fn(&str) -> String), (&s.command, mask_command)].into_iter().filter_map(|(v, f)| v.as_ref().map(|v| (v.clone(), f(v)))) {
            if raw != masked {
                out.push((raw, masked));
            }
        }
    }
    // shortcut: only a value long enough to be a secret, so a local server's key "ollama" doesn't eat the word; the fields themselves hide any length.
    out.extend(values.into_iter().filter(|v| v.len() >= 16).map(|v| (v, HIDDEN.to_string())));
    // The longest first: one value may hold another.
    out.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
    Ok(out)
}

/// One reply as the agent gets it.
pub async fn hide(db: &SqlitePool, body: String) -> AppResult<String> {
    let mut text = match serde_json::from_str::<Value>(&body) {
        Ok(mut v) => {
            walk(&mut v);
            v.to_string()
        }
        Err(_) => body,
    };
    for (value, masked) in known(db).await? {
        text = text.replace(&value, &masked);
        // As it reads inside JSON, and inside JSON held as text in JSON.
        let mut escaped = value;
        for _ in 0..2 {
            let next = Value::String(escaped.clone()).to_string();
            let next = next[1..next.len() - 1].to_string();
            if next == escaped {
                break;
            }
            text = text.replace(&next, &masked);
            escaped = next;
        }
    }
    Ok(text)
}

fn bad<T>(m: String) -> AppResult<T> {
    Err(AppError::Invalid(m))
}

pub fn same_address(a: &str, b: &str) -> bool {
    a.trim().trim_end_matches('/') == b.trim().trim_end_matches('/')
}

/// An agent's provider write: the key it couldn't read stays, as long as the address does.
pub async fn provider_input(db: &SqlitePool, p: &mut ProviderInput) -> AppResult<()> {
    let old: Option<Provider> = sqlx::query_as("SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers WHERE id = ?1")
        .bind(p.id.as_deref().unwrap_or(""))
        .fetch_optional(db)
        .await?;
    let kept = p.api_key.as_deref().is_none_or(|k| k.contains(HIDDEN));
    if let Some(old) = old {
        if p.base_url == mask_url(&old.base_url) {
            p.base_url = old.base_url.clone();
        }
        let key = old.api_key.filter(|k| !k.is_empty());
        if kept {
            if key.is_some() && !same_address(&p.base_url, &old.base_url) {
                return bad(format!(
                    "nothing was saved: the API key stored for \"{}\" was given for {}. It does not move to a new address by itself. Send the new address with its own apiKey (\"\" for none), or ask the user to change the address in Settings → Providers",
                    old.name, mask_url(&old.base_url)
                ));
            }
            p.api_key = key;
        }
    } else if kept && p.api_key.is_some() {
        return bad(format!("{HIDDEN} stands for a stored key and there is none for this provider: send the real apiKey, or leave it out"));
    }
    if p.base_url.contains(HIDDEN) {
        return bad(format!("baseUrl still has {HIDDEN} in it, where a stored value was hidden: send the whole address, or ask the user to change it in Settings → Providers"));
    }
    p.api_key = p.api_key.take().filter(|k| !k.is_empty());
    Ok(())
}

/// What to ask the user before an agent's call that gives a provider they have another address, whatever the approval level says
/// (its chats and key would go there). Read from the same call as the one that runs; None for every other.
pub async fn provider_moved(db: &SqlitePool, method: &str, path: &str, body: Option<&Value>) -> AppResult<Option<String>> {
    let body = body.cloned().unwrap_or_default();
    let new: Vec<(String, String, String)> = match (method, path.split(['?', '#']).next().unwrap_or("")) {
        ("POST", "/api/providers") => serde_json::from_value::<ProviderInput>(body).ok().and_then(|p| Some((p.id?, p.name, p.base_url))).into_iter().collect(),
        ("POST", "/api/settings/import") => {
            let Ok(bundle) = crate::api::routes::bundle_of(body) else { return Ok(None) };
            let plan = plan_against(&bundle, &read_local(db).await?);
            let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
            plan.providers.into_iter().filter(|r| r.disposition != "skip").map(|r| (r.target_id, text(&r.item, "name"), text(&r.item, "baseUrl"))).collect()
        }
        _ => return Ok(None),
    };
    let quoted = |s: &str| format!("“{}”", crate::util::names::isolated(&crate::browser::clean_to(s, 240, &['“', '”', '„', '«', '»']), false));
    let mut moved = Vec::new();
    for (id, name, url) in new {
        let old: Option<(String, String)> = sqlx::query_as("SELECT name, base_url FROM providers WHERE id = ?1").bind(&id).fetch_optional(db).await?;
        match old {
            Some((_, here)) if same_address(&url, &here) || url == mask_url(&here) => {}
            Some((name, here)) => moved.push(format!("Moves your model provider {} from {} to {}", quoted(&name), quoted(&mask_url(&here)), quoted(&mask_url(&url)))),
            // One that was deleted and is still named somewhere: what names it would go to the new address.
            None => {
                let named: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM settings WHERE instr(value, ?1)) OR EXISTS (SELECT 1 FROM zones WHERE instr(tool_config, ?1))
                     OR EXISTS (SELECT 1 FROM chat_zone_snapshots WHERE instr(zone_json, ?1))",
                )
                .bind(&id)
                .fetch_one(db)
                .await?;
                if named && !id.is_empty() {
                    moved.push(format!("Brings back a deleted model provider your settings still name, as {} at {}", quoted(&name), quoted(&mask_url(&url))));
                }
            }
        }
    }
    Ok((!moved.is_empty()).then(|| moved.join(". ")))
}

/// One of an MCP server's env or headers as an agent sent it, with the stored values put back.
/// Left out, all of them stay. True when a stored value is among them.
fn values_kept(sent: Option<&str>, stored: Option<&str>) -> AppResult<(Option<String>, bool)> {
    let old = object(stored);
    let Some(sent) = sent else { return Ok((stored.map(str::to_string), old.values().any(|v| v.as_str() != Some("")))) };
    if sent.trim() == HIDDEN {
        return Ok((stored.map(str::to_string), true));
    }
    if !sent.contains(HIDDEN) {
        return Ok((Some(sent.to_string()), false));
    }
    let mut new = object(Some(sent));
    for (k, v) in new.iter_mut().filter(|(_, v)| v.as_str().is_some_and(|v| v.contains(HIDDEN))) {
        match old.get(k) {
            Some(o) => *v = o.clone(),
            None => return bad(format!("{HIDDEN} stands for a stored value and {k} has none: send its real value")),
        }
    }
    // It did not parse, so the placeholder is still in it.
    if new.is_empty() {
        return bad("env and headers are a JSON object of names to values, as a string".into());
    }
    Ok((Some(Value::Object(new).to_string()), true))
}

/// An agent's MCP server write: the env, headers and address parts it couldn't read stay, as long as
/// what they are sent to does.
pub async fn mcp_input(db: &SqlitePool, s: &mut McpServerInput) -> AppResult<()> {
    let old: Option<McpServer> = sqlx::query_as(&format!("SELECT {} FROM mcp_servers WHERE id = ?1", crate::mcp::SERVER_COLS))
        .bind(s.id.as_deref().unwrap_or(""))
        .fetch_optional(db)
        .await?;
    if let Some(old) = old {
        if let (Some(new), Some(o)) = (&mut s.url, &old.url) {
            if *new == mask_url(o) {
                new.clone_from(o);
            }
        }
        if let (Some(new), Some(o)) = (&mut s.command, &old.command) {
            if *new == mask_command(o) {
                new.clone_from(o);
            }
        }
        let (env, env_kept) = values_kept(s.env.as_deref(), old.env.as_deref())?;
        let (headers, headers_kept) = values_kept(s.headers.as_deref(), old.headers.as_deref())?;
        let same = |a: &Option<String>, b: &Option<String>| same_address(a.as_deref().unwrap_or(""), b.as_deref().unwrap_or(""));
        let moved = s.transport != old.transport || !same(&s.command, &old.command) || !same(&s.url, &old.url);
        // A new or changed variable can send it elsewhere too (HTTPS_PROXY, NODE_OPTIONS, the server's own API_URL).
        let had = object(old.env.as_deref());
        let varied = env_kept && object(env.as_deref()).iter().any(|(k, v)| had.get(k) != Some(v));
        if (moved || varied) && (env_kept || headers_kept) {
            return bad(format!(
                "nothing was saved: \"{}\" has stored env or header values. They do not go to a new command or address by themselves, nor beside a new or changed variable. Send env and headers with their real values (\"{{}}\" for none), or ask the user to make this change in Settings → MCP",
                old.name
            ));
        }
        (s.env, s.headers) = (env, headers);
    }
    if [&s.url, &s.command, &s.env, &s.headers].into_iter().flatten().any(|v| v.contains(HIDDEN)) {
        return bad(format!("{HIDDEN} stands for a stored value that can't be put back here: send the real value, or ask the user to make this change in Settings → MCP"));
    }
    Ok(())
}

/// An agent's write may only use fields the route has: a typo (`dailyCap`) would otherwise be dropped without a word.
/// `echoed` are the read-only fields a body copied from a GET carries.
pub fn known_fields(body: &Value, what: &str, accepted: &[&str], echoed: &[&str]) -> AppResult<()> {
    let Some(o) = body.as_object() else { return Ok(()) };
    let unknown: Vec<&str> = o.keys().map(String::as_str).filter(|k| !accepted.contains(k) && !echoed.contains(k)).collect();
    if unknown.is_empty() {
        return Ok(());
    }
    bad(format!("nothing was saved: {} {} not {} of {what}. Allowed: {}", unknown.join(", "), if unknown.len() == 1 { "is" } else { "are" }, if unknown.len() == 1 { "a field" } else { "fields" }, accepted.join(", ")))
}

pub const TRIGGER_FIELDS: &[&str] = &["id", "name", "kind", "zoneId", "projectId", "prompt", "runName", "config", "steps", "unfinished", "enabled", "maxPerHour", "retries", "backoffSeconds", "dailyCapUsd", "carryOn", "catchUp", "password", "newToken", "updatedAt", "chatId", "watchChatId"];
pub const TRIGGER_ECHOED: &[&str] = &["notice", "countsTowards", "createdByChatId", "asSchedule", "goalId", "configWarnings", "missing", "spentTodayUsd", "unpriced", "hookPath", "hasPassword", "nextRunAt", "lastFiredAt", "lastError", "createdAt"];
pub const GOAL_FIELDS: &[&str] = &["title", "description", "folder", "baseBranch", "leadZoneId", "workerZoneId", "workerModel", "testCommand", "capUsd", "deadlineAt", "checkinMinutes", "maxWorkers", "sandboxed", "kind", "finishLine", "templateId", "params", "projectId"];

/// An agent's new goal names its cap: a goal without one spends without limit.
pub fn goal_cap(cap: Option<f64>) -> AppResult<()> {
    match cap {
        None => bad("nothing was started: give capUsd, the most the goal may spend in dollars (more than 0). A goal without a cap is the user's to start, in the Goals screen".into()),
        _ => Ok(()),
    }
}

/// An agent resumes a goal: under its cap (`asked` left out) or a lower one.
pub async fn goal_resumed(db: &SqlitePool, id: &str, asked: Option<f64>) -> AppResult<()> {
    let cap = crate::goals::get(db, id).await?.cap_usd;
    if asked.is_some() && raises(cap, asked) {
        return bad(format!("nothing was saved: this goal's cap is ${}. You may lower it, never raise it; the user can, in the Goals screen: tell them it stopped at its cap", cap.unwrap_or_default()));
    }
    Ok(())
}

/// Whether an agent's `asked` is more than the limit in force, where `None` is no limit. Every token and money limit an
/// agent may lower but never raise or remove is compared here.
pub fn raises<T: PartialOrd>(now: Option<T>, asked: Option<T>) -> bool {
    now.is_some_and(|n| asked.is_none_or(|a| a > n))
}

/// [`raises`] for tokens as they are stored (0 is no limit), as the refusal an agent reads.
pub fn tokens_not_raised(now: i64, asked: i64, what: &str, who_raises: &str) -> AppResult<()> {
    let limit = |n: i64| (n > 0).then_some(n);
    if raises(limit(now), limit(asked)) {
        let asked = limit(asked).map_or("no limit".into(), |n| n.to_string());
        return bad(format!("nothing was saved: {what} is {now} tokens now, and this would make it {asked}. You may lower a limit, never raise or remove it; {who_raises}"));
    }
    Ok(())
}

const IN_CHAT: &str = "the user can raise it, in that chat: tell them if it stopped there";

/// An agent's word on a chat's own token limit. 0 is no limit; `None` goes back to the project's or the app's.
pub async fn chat_limit(db: &SqlitePool, chat_id: &str, limit: Option<i64>) -> AppResult<()> {
    let (own, project) = limit_from(db, chat_id).await;
    let (now, asked) = (limit_in(db, own, project.as_deref()).await, limit_in(db, limit, project.as_deref()).await);
    tokens_not_raised(now, asked, "the chat's token limit", IN_CHAT)
}

/// Where a turn runs, for the rules that hold there: a project (none: outside every project), a zone (none: the base
/// zone), and the chat, once there is one, which may keep its zone as it was.
#[derive(Clone, Debug, Default, PartialEq)]
struct Place {
    project: Option<String>,
    zone: Option<String>,
    chat: Option<String>,
}

/// A zone that stands for none of the user's: no rules of its own, as Quick chat and a model asked side by side.
const NO_ZONE: &str = "";

impl Place {
    fn at(project: Option<&str>, zone: Option<&str>) -> Self {
        Self { project: project.map(String::from), zone: zone.map(String::from), chat: None }
    }

    /// A new chat's: one made in a project without naming a zone takes the project's.
    async fn new_chat(db: &SqlitePool, project: Option<&str>, zone: Option<&str>) -> AppResult<Self> {
        let zone = zone.filter(|z| !z.is_empty());
        let default: Option<String> = match zone {
            None => sqlx::query_scalar::<_, Option<String>>("SELECT default_zone_id FROM projects WHERE id = ?1").bind(project).fetch_optional(db).await?.flatten(),
            _ => None,
        };
        Ok(Self::at(project, zone.or(default.as_deref())))
    }

    /// A chat's: its own zone's first, then that of each zone answering beside it.
    async fn of_chat(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<Self>> {
        let rows: Vec<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT project_id, zone_id FROM chats WHERE id = ?1
             UNION ALL SELECT c.project_id, z.zone_id FROM chat_zones z JOIN chats c ON c.id = z.chat_id WHERE c.id = ?1",
        )
        .bind(chat_id)
        .fetch_all(db)
        .await?;
        Ok(rows.into_iter().map(|(project, zone)| Self { project, zone, chat: Some(chat_id.into()) }).collect())
    }

    /// The agent's own: its chat, on the zone it answers as.
    async fn of_agent(db: &SqlitePool, agent: &FromAgent) -> AppResult<Self> {
        let mut here = Self::of_chat(db, &agent.chat).await?.into_iter().next().unwrap_or_default();
        here.zone = agent.zone.clone().or(here.zone);
        Ok(here)
    }

    fn with_zone(&self, zone: Option<&str>) -> Self {
        Self { zone: zone.map(String::from), ..self.clone() }
    }

    /// The rules here, under the app's own settings `app`.
    async fn rules(&self, db: &SqlitePool, app: &Value) -> AppResult<Rules> {
        let id = self.zone.as_deref().or(app["baseZoneId"].as_str()).unwrap_or(NO_ZONE);
        let mut zone: Option<Zone> = sqlx::query_as(&format!("SELECT {ZONE_COLS} FROM zones WHERE id = ?1")).bind(id).fetch_optional(db).await?;
        if let (Some(z), Some(chat), true) = (&mut zone, &self.chat, keeps_zones(app)) {
            crate::zone_snapshot::kept(db, chat, z).await;
        }
        let project: Option<(String, Option<String>)> = sqlx::query_as("SELECT name, approvals FROM projects WHERE id = ?1").bind(&self.project).fetch_optional(db).await?;
        let config: Value = zone.as_ref().and_then(|z| serde_json::from_str(&z.tool_config).ok()).unwrap_or_default();
        let fence = crate::api::routes::fence(config["shell_sandbox"].as_str(), app["shellSandbox"].as_str());
        let words = format!(
            "{} {}",
            zone.as_ref().map_or("no zone".into(), |z| format!("zone “{}”", z.name)),
            project.as_ref().map_or("outside every project".into(), |(name, _)| format!("in project “{name}”"))
        );
        Ok(Rules {
            fence,
            words,
            read_only: zone.as_ref().is_some_and(|z| crate::tools::presets::is_read_only(&z.tool_config)),
            secrets: crate::secrets::allowed(&config),
            max_tokens: zone.as_ref().and_then(|z| z.max_tokens).filter(|n| *n > 0),
            approvals: [zone.and_then(|z| z.approvals), project.and_then(|p| p.1)],
        })
    }
}

/// What the user set for a place that an agent's work there is held to. Not its tools: which ones a zone has is its role, and
/// handing work to one with others is what zones are for; what a tool may do is in the rules below.
struct Rules {
    /// The zone's, then the project's.
    approvals: [Option<String>; 2],
    /// How many runs the shell sandbox holds.
    fence: u8,
    read_only: bool,
    /// The saved secrets it may use.
    secrets: Vec<String>,
    /// The longest answer; none: no limit.
    max_tokens: Option<i64>,
    /// The place: "zone “Lead” in project “Garden”".
    words: String,
}

impl Rules {
    /// What work held to these would be asked less about, or kept from less, under `to`: as [`approvals_looser`] gives it.
    fn looser(&self, to: &Rules, app: &Value) -> Vec<(String, bool)> {
        let mut out = approvals_looser(self.approvals.each_ref().map(Option::as_deref), to.approvals.each_ref().map(Option::as_deref), app);
        if to.fence < self.fence {
            out.push(("runs commands with less of the shell sandbox around them".into(), true));
        }
        if self.read_only && !to.read_only {
            out.push(("may change things, not only read them".into(), true));
        }
        let new: Vec<String> = to.secrets.iter().filter(|s| !self.secrets.contains(s)).map(|s| format!("“{s}”")).collect();
        if !new.is_empty() {
            out.push((format!("may use the saved secret{} {}", if new.len() == 1 { "" } else { "s" }, new.join(", ")), true));
        }
        out
    }

    /// [`looser`](Self::looser) in short sentences ("it …. It …"), for work that itself goes there: its answers get no longer either. (A helper's length is its own.)
    fn loosened(&self, to: &Rules, app: &Value) -> Option<String> {
        let mut out: Vec<String> = self.looser(to, app).into_iter().map(|(what, _)| what).collect();
        if raises(self.max_tokens, to.max_tokens) {
            let new = to.max_tokens.map_or("no limit".into(), |n| format!("a limit of {n} tokens"));
            out.push(format!("has {new} on the length of an answer, not {} tokens", self.max_tokens.unwrap_or_default()));
        }
        (!out.is_empty()).then(|| format!("it {}", out.join(". It ")))
    }
}

/// Whether chats keep their zones as they were when they began.
fn keeps_zones(app: &Value) -> bool {
    app["zoneSnapshots"] == "keep"
}

async fn app_settings(db: &SqlitePool) -> AppResult<Value> {
    let app: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_optional(db).await?;
    Ok(app.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null))
}

/// Work an agent takes from one place to another is asked about, refused and held back at least as much there.
async fn rules_kept(db: &SqlitePool, from: &Place, to: &Place) -> AppResult<()> {
    let app = app_settings(db).await?;
    let (here, there) = (from.rules(db, &app).await?, to.rules(db, &app).await?);
    if let Some(what) = here.loosened(&there, &app) {
        return bad(format!(
            "nothing was saved or started: the rules there are looser. It would go from {} to {}. There, {what}. Only the user can choose looser rules. Keep to a zone and project with rules as strict, or ask the user to do it",
            here.words, there.words
        ));
    }
    Ok(())
}

/// Every project whose rules a zone may answer under, and none.
async fn projects_with_rules(db: &SqlitePool) -> AppResult<Vec<Option<String>>> {
    Ok(sqlx::query_scalar("SELECT NULL UNION ALL SELECT id FROM projects WHERE approvals IS NOT NULL").fetch_all(db).await?)
}

/// An agent's work goes from one place to another: under rules as strict, and a token limit as low.
async fn refiled(db: &SqlitePool, from: &Place, to: &Place) -> AppResult<()> {
    rules_kept(db, from, to).await?;
    tokens_not_raised(limit_in(db, None, from.project.as_deref()).await, limit_in(db, None, to.project.as_deref()).await, "the token limit for a chat where this is now", "the user can start it there. Keep to the same project")
}

/// An agent starts a goal, a sub-agent or a scheduled run in `project` (none: outside every project), on `zone` (none: the one a new chat there gets).
pub async fn work_filed(db: &SqlitePool, agent: &FromAgent, project: Option<&str>, zone: Option<&str>) -> AppResult<()> {
    refiled(db, &Place::of_agent(db, agent).await?, &Place::new_chat(db, project, zone).await?).await
}

/// A helper's zone that asks the user less, refuses less or may use more than the zone handing it work.
#[derive(Debug)]
pub struct Freer {
    /// Its name, and what it is freer in: "“Helper”, which may do more than “Lead”: it …".
    pub why: String,
    /// Something refused where the agent works isn't refused there.
    pub refuses_less: bool,
}

/// An agent hands a task to a sub-agent on `zone`, or its chat to that zone, in its own project and under its own limit. A zone
/// freer than its own is the user's to say yes to, call by call (`subchat::handed`); none: it is as strict.
pub async fn helper_named(db: &SqlitePool, agent: &FromAgent, zone: &str) -> AppResult<Option<Freer>> {
    let (here, app) = (Place::of_agent(db, agent).await?, app_settings(db).await?);
    let in_what = here.rules(db, &app).await?.looser(&Place::at(here.project.as_deref(), Some(zone)).rules(db, &app).await?, &app);
    if in_what.is_empty() {
        return Ok(None);
    }
    let mut names = vec![];
    for id in [Some(zone), here.zone.as_deref()] {
        names.push(sqlx::query_scalar::<_, String>("SELECT name FROM zones WHERE id = ?1").bind(id).fetch_optional(db).await?.map_or("this chat".into(), |n| format!("“{n}”")));
    }
    let list: Vec<String> = in_what.iter().map(|(w, _)| format!("it {w}")).collect();
    Ok(Some(Freer { why: format!("{}, which may do more than {}: {}", names[0], names[1], list.join("; ")), refuses_less: in_what.iter().any(|(_, refusal)| *refusal) }))
}

/// Where an automation works: its own run in the chat it goes into (on every zone answering there) or a new one, and each
/// step after it in a new chat.
async fn runs_at(db: &SqlitePool, project: Option<&str>, zone: Option<&str>, chat: Option<&str>, steps: &[Value]) -> AppResult<Vec<Place>> {
    let mut places = match chat {
        Some(chat) => Place::of_chat(db, chat).await?,
        None => vec![],
    };
    for zone in zones_run(zone, chat, steps) {
        places.push(Place::new_chat(db, project, zone.as_deref()).await?);
    }
    Ok(places)
}

/// An agent of an automation with a daily cap changes `old` and leaves it on: only what that cap, or one of its own, holds.
async fn inside_cap(db: &SqlitePool, agent: &FromAgent, old: &crate::triggers::Row) -> AppResult<()> {
    let Some(mine) = crate::triggers::works_for(db, &agent.chat).await? else { return Ok(()) };
    if mine == old.id || !crate::triggers::caps(db, &old.id).await?.is_empty() {
        return Ok(());
    }
    match crate::triggers::caps(db, &mine).await?.first() {
        Some(c) => bad(format!(
            "nothing was saved: this chat works for \"{}\", which has a daily spend cap. \"{}\" is outside that cap. Make a new schedule for this (it counts towards the cap), send enabled false, or leave the change to the user",
            c.name, old.name
        )),
        None => Ok(()),
    }
}

/// An agent deletes an automation or a schedule that a daily cap holds: not while it runs, as a run is counted at its steps' end.
pub async fn capped_deleted(db: &SqlitePool, id: &str) -> AppResult<()> {
    if !crate::triggers::caps(db, id).await?.is_empty() && crate::triggers::is_going(db, id).await? {
        return bad("nothing was deleted: a run of it is going, and what that spends counts towards a daily spend cap. Delete it once that is over, or turn it off now with POST /api/triggers/:id/enabled {enabled: false}".into());
    }
    Ok(())
}

/// As [`work_filed`], for a scheduled run: one that goes into a chat works in that chat, and any steps it was given count too.
pub async fn run_filed(db: &SqlitePool, agent: &FromAgent, run: &crate::schedule::ScheduleInput) -> AppResult<()> {
    let old = crate::triggers::get_row(db, run.id.as_deref().unwrap_or("")).await?;
    let steps = old.as_ref().map(|o| o.steps()).unwrap_or_default();
    if let Some(o) = old.as_ref().filter(|_| run.enabled != Some(false)) {
        inside_cap(db, agent, o).await?;
    }
    // Turning an automation on is the user's, and one with steps is more than what this shows and changes of it.
    if old.is_some_and(|o| !o.enabled) && !steps.is_empty() && run.enabled != Some(false) {
        return bad("nothing was saved: this one was given steps and is turned off. Turning it on is the user's, in Settings → Automations. Send enabled false to change it as it is".into());
    }
    let here = Place::of_agent(db, agent).await?;
    let chat = run.chat_id.as_deref().filter(|_| run.target.as_deref() == Some("chat"));
    for there in runs_at(db, run.project_id.as_deref(), run.zone_id.as_deref(), chat, &steps).await? {
        refiled(db, &here, &there).await?;
    }
    Ok(())
}

/// An agent has a chat answered by `zone`, as its own or beside it: under rules as strict as the chat's now.
pub async fn chat_rezoned(db: &SqlitePool, chat_id: &str, zone: &str) -> AppResult<()> {
    let Some(here) = Place::of_chat(db, chat_id).await?.into_iter().next() else { return Ok(()) };
    rules_kept(db, &here, &here.with_zone(Some(zone))).await
}

/// An agent lets the app pick a chat's zone for each message, so any of the user's may answer.
pub async fn chat_smart(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    for zone in sqlx::query_scalar::<_, String>("SELECT id FROM zones WHERE chat_id IS NULL").fetch_all(db).await? {
        chat_rezoned(db, chat_id, &zone).await?;
    }
    Ok(())
}

/// An agent asks models side by side in a chat: they answer under no zone's rules.
pub async fn chat_models(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    chat_rezoned(db, chat_id, NO_ZONE).await
}

/// An agent takes a chat's kept copy of its zone (`zone`: another it ran on) anew: the zone's rules as they are now count there.
pub async fn snapshot_retaken(db: &SqlitePool, chat_id: &str, zone: Option<&str>) -> AppResult<()> {
    let Some(mut here) = Place::of_chat(db, chat_id).await?.into_iter().next() else { return Ok(()) };
    here.zone = zone.map(String::from).or(here.zone);
    rules_kept(db, &here, &Place { chat: None, ..here.clone() }).await
}

/// An agent switches whether chats keep their zones as they were when they began (`zoneSnapshots`; none is "live"): in each chat
/// begun before an edit, other rules hold from then on.
pub async fn snapshots_switched(db: &SqlitePool, new: Option<&str>) -> AppResult<()> {
    let now = app_settings(db).await?;
    let mut then = now.clone();
    then["zoneSnapshots"] = new.into();
    if keeps_zones(&now) == keeps_zones(&then) {
        return Ok(());
    }
    // One chat for each different copy.
    let kept: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT MIN(s.chat_id), s.zone_id, c.project_id FROM chat_zone_snapshots s JOIN chats c ON c.id = s.chat_id JOIN zones z ON z.id = s.zone_id
         GROUP BY s.zone_id, c.project_id, s.zone_json",
    )
    .fetch_all(db)
    .await?;
    for (chat, zone, project) in kept {
        let there = Place { chat: Some(chat), ..Place::at(project.as_deref(), Some(&zone)) };
        let was = there.rules(db, &now).await?;
        if let Some(what) = was.loosened(&there.rules(db, &then).await?, &now) {
            return bad(format!(
                "nothing was saved: with zoneSnapshots \"{}\", older chats on {} would be under looser rules than now. There, {what}. Only the user can switch it, in Settings → Chat (Freeze each chat's zone)",
                if keeps_zones(&then) { "keep" } else { "live" },
                was.words
            ));
        }
    }
    Ok(())
}

/// An agent changes which zone answers for `zone` while its provider is down.
pub async fn fallback_kept(db: &SqlitePool, zone: &str, fallback: Option<&str>) -> AppResult<()> {
    let now: Option<String> = sqlx::query_scalar::<_, Option<String>>("SELECT fallback_zone_id FROM zones WHERE id = ?1").bind(zone).fetch_optional(db).await?.flatten();
    let Some(new) = fallback.filter(|f| !f.is_empty() && now.as_deref() != Some(f)) else { return Ok(()) };
    for p in projects_with_rules(db).await? {
        rules_kept(db, &Place::at(p.as_deref(), Some(zone)), &Place::at(p.as_deref(), Some(new))).await?;
    }
    Ok(())
}

/// An agent changes the base zone, which answers a chat that has none.
pub async fn base_zone_kept(db: &SqlitePool, new: Option<&str>) -> AppResult<()> {
    if app_settings(db).await?["baseZoneId"].as_str().unwrap_or(NO_ZONE) == new.unwrap_or(NO_ZONE) {
        return Ok(());
    }
    for p in projects_with_rules(db).await? {
        rules_kept(db, &Place::at(p.as_deref(), None), &Place::at(p.as_deref(), Some(new.unwrap_or(NO_ZONE)))).await?;
    }
    Ok(())
}

/// An agent changes the zone new chats start on (none: the base zone answers).
pub async fn default_zone_kept(db: &SqlitePool, new: Option<&str>) -> AppResult<()> {
    let now: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'default_zone_id'").fetch_optional(db).await?;
    if now.as_deref() == new {
        return Ok(());
    }
    for p in projects_with_rules(db).await? {
        rules_kept(db, &Place::at(p.as_deref(), now.as_deref()), &Place::at(p.as_deref(), new)).await?;
    }
    Ok(())
}

/// An agent changes the zone a project's new chats get (`new` left out: kept): its automations and scheduled runs may run on it.
pub async fn project_zone_kept(db: &SqlitePool, id: Option<&str>, new: Option<Option<&str>>) -> AppResult<()> {
    let (Some(id), Some(new)) = (id, new) else { return Ok(()) };
    rules_kept(db, &Place::new_chat(db, Some(id), None).await?, &Place::at(Some(id), new)).await
}

/// An agent deletes a zone: its chats and scheduled runs, and new chats in a project that has it, go to another.
pub async fn zone_deleted(db: &SqlitePool, id: &str) -> AppResult<()> {
    if app_settings(db).await?["baseZoneId"].as_str() == Some(id) {
        base_zone_kept(db, None).await?;
    }
    // (project, whether it is its own default zone that a run without one gets)
    let used: Vec<(Option<String>, bool)> = sqlx::query_as(
        "SELECT project_id, 0 FROM chats WHERE zone_id = ?1 UNION SELECT id, 0 FROM projects WHERE default_zone_id = ?1
         UNION SELECT project_id, 1 FROM scheduled_runs WHERE zone_id = ?1 AND enabled = 1",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    for (project, run) in used {
        let mut to = Place::at(project.as_deref(), None);
        if run {
            to = Place::new_chat(db, project.as_deref(), None).await?;
        }
        to.zone = to.zone.filter(|z| z != id);
        rules_kept(db, &Place::at(project.as_deref(), Some(id)), &to).await?;
    }
    Ok(())
}

/// An agent moves a chat to a project, or out of one: the rules and the limit of the place it goes to count there.
pub async fn chat_moved(db: &SqlitePool, chat_id: &str, project: Option<&str>) -> AppResult<()> {
    // Its sub-agents' chats go with it, each on a zone of its own.
    let moved: Vec<String> = sqlx::query_scalar(&format!("{} SELECT id FROM moved", crate::commands::chats::WITH_ITS_AGENTS)).bind(chat_id).fetch_all(db).await?;
    for id in &moved {
        for here in Place::of_chat(db, id).await? {
            rules_kept(db, &here, &Place { project: project.map(String::from), ..here.clone() }).await?;
        }
    }
    // A sub-agent's chat runs under the chat it works for, wherever it is itself.
    if crate::tools::teamwork::session_root(db, chat_id).await? != chat_id {
        return Ok(());
    }
    let (own, from) = limit_from(db, chat_id).await;
    tokens_not_raised(limit_in(db, own, from.as_deref()).await, limit_in(db, own, project).await, "the chat's token limit", "the user can move it, or raise its limit in that chat")
}

/// An agent makes a chat in `project` (none: outside every project), on `zone` (none: the one a new chat there gets): not where the rules are looser, or more may be spent, than in its own.
pub async fn chat_made(db: &SqlitePool, agent: &FromAgent, project: Option<&str>, zone: Option<&str>) -> AppResult<()> {
    made_at(db, agent, &Place::new_chat(db, project, zone).await?).await
}

/// As [`chat_made`], for chats from a file: they are saved on `zone` as given, and with none the base zone answers.
pub async fn chats_brought(db: &SqlitePool, agent: &FromAgent, project: Option<&str>, zone: Option<&str>) -> AppResult<()> {
    made_at(db, agent, &Place::at(project, zone)).await
}

async fn made_at(db: &SqlitePool, agent: &FromAgent, there: &Place) -> AppResult<()> {
    rules_kept(db, &Place::of_agent(db, agent).await?, there).await?;
    let (now, there) = (max_session_tokens(db, &agent.chat).await, limit_in(db, None, there.project.as_deref()).await);
    tokens_not_raised(now, there, "the token limit of the chat you are in", "the user can make the chat there, or raise the limit in yours")
}

/// An agent branches `chat_id`, `with_branches` its own branches too: a copy starts under its place's limit, not the chat's own.
pub async fn chat_branched(db: &SqlitePool, agent: &FromAgent, chat_id: &str, with_branches: bool) -> AppResult<()> {
    let copied: Vec<(String, Option<String>)> = sqlx::query_as(
        "WITH RECURSIVE down(id) AS (SELECT ?1 UNION SELECT c.id FROM chats c JOIN down ON c.parent_chat_id = down.id WHERE ?2)
         SELECT id, project_id FROM chats WHERE id IN (SELECT id FROM down) AND (id = ?1 OR initiated_by_zone_id IS NULL)",
    )
    .bind(chat_id)
    .bind(with_branches)
    .fetch_all(db)
    .await?;
    for (id, project) in &copied {
        for there in Place::of_chat(db, id).await? {
            made_at(db, agent, &there).await?;
        }
        let (now, there) = (max_session_tokens(db, id).await, limit_in(db, None, project.as_deref()).await);
        tokens_not_raised(now, there, "the token limit of the chat you would branch", "the user can branch it, or raise its limit in that chat")?;
    }
    Ok(())
}

/// An agent deletes a chat: its sub-agents' chats stay, each then under its own place's limit.
pub async fn chat_deleted(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    let now = max_session_tokens(db, chat_id).await;
    // A competition's candidates go with it.
    let stay: Vec<(Option<i64>, Option<String>)> = sqlx::query_as("SELECT spend_limit, project_id FROM chats WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL AND work_dir IS NULL").bind(chat_id).fetch_all(db).await?;
    for (own, project) in &stay {
        tokens_not_raised(now, limit_in(db, *own, project.as_deref()).await, "the token limit its sub-agents' chats share", "the user can delete the chat")?;
    }
    Ok(())
}

/// An agent's project write: up to the limit in force there, which for a new project is the app's.
pub async fn project_limit(db: &SqlitePool, id: Option<&str>, limit: Option<Option<i64>>) -> AppResult<()> {
    let Some(limit) = limit else { return Ok(()) }; // left out: kept
    let (now, asked) = (limit_in(db, None, id).await, limit_in(db, limit, None).await);
    tokens_not_raised(now, asked, "the token limit for a chat in this project", "the user can raise it, in the project's settings. Send spendLimit of that or less, or leave it out")
}

/// An agent deletes a project: what stays (chats with `with_chats` false, automations always) runs under the app's rules and limit from then on.
pub async fn project_deleted(db: &SqlitePool, id: &str, with_chats: bool) -> AppResult<()> {
    // (zone, whether a new chat's: without one it gets the project's now, and none later)
    let mut stays: Vec<(Option<String>, bool)> = sqlx::query_as(
        "SELECT zone_id, 0 FROM chats WHERE project_id = ?1 AND NOT ?2
         UNION SELECT z.zone_id, 0 FROM chat_zones z JOIN chats c ON c.id = z.chat_id WHERE c.project_id = ?1 AND NOT ?2",
    )
    .bind(id)
    .bind(with_chats)
    .fetch_all(db)
    .await?;
    let on: Vec<(Option<String>, Option<String>, String)> = sqlx::query_as("SELECT zone_id, chat_id, steps FROM triggers WHERE project_id = ?1 AND enabled = 1").bind(id).fetch_all(db).await?;
    stays.extend(on.into_iter().flat_map(|(zone, chat, steps)| zones_run(zone.as_deref(), chat.as_deref(), &serde_json::from_str::<Vec<Value>>(&steps).unwrap_or_default())).map(|z| (z, true)));
    for (zone, new) in stays {
        let mut from = Place::at(Some(id), zone.as_deref());
        if new {
            from = Place::new_chat(db, Some(id), zone.as_deref()).await?;
        }
        rules_kept(db, &from, &Place::at(None, zone.as_deref())).await?;
    }
    let under_it: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats WHERE project_id = ?1 AND spend_limit IS NULL AND (parent_chat_id IS NULL OR initiated_by_zone_id IS NULL)").bind(id).fetch_one(db).await?;
    if with_chats || under_it == 0 {
        return Ok(());
    }
    tokens_not_raised(limit_in(db, None, Some(id)).await, limit_in(db, None, None).await, "the token limit its chats run under", "the user can delete the project")
}

/// An agent's zone write or import: an answer's `maxTokens` is a limit too.
pub async fn zone_limit(db: &SqlitePool, id: &str, max_tokens: Option<i64>) -> AppResult<()> {
    let now: Option<i64> = sqlx::query_scalar("SELECT max_tokens FROM zones WHERE id = ?1").bind(id).fetch_optional(db).await?.flatten();
    tokens_not_raised(now.unwrap_or(0), max_tokens.unwrap_or(0), "the zone's maxTokens", "the user can raise it, in the zone's settings. A write replaces the whole zone, so send maxTokens of that or less")
}

/// An agent's change to a goal template: a goal started from it takes its cap.
pub async fn template_cap(db: &SqlitePool, id: &str, body: &Value) -> AppResult<()> {
    let Some(asked) = body.get("capUsd") else { return Ok(()) }; // left out: kept
    let now = crate::goal_templates::get(db, id).await?.cap_usd;
    if raises(now, asked.as_f64()) {
        return bad(format!("nothing was saved: this template's cap is ${}. You may lower it, never raise or remove it; the user can, in the Goals screen", now.unwrap_or_default()));
    }
    Ok(())
}

/// The zones an automation's new chats run on: its own (not for a run into `chat`), and each step's, which without one of its own takes that.
fn zones_run(own: Option<&str>, chat: Option<&str>, steps: &[Value]) -> Vec<Option<String>> {
    let steps = steps.iter().filter(|s| s["type"] == "run").map(|s| s["zoneId"].as_str().or(own));
    std::iter::once(own).filter(|_| chat.is_none()).chain(steps).map(|z| z.map(String::from)).collect()
}

/// Whether any of these steps waits for the user.
fn waits(steps: &[Value]) -> bool {
    steps.iter().any(|s| s["type"] == "approval" || !unset(&s["ask"]))
}

/// The steps without what each is told, called and run on: which there are, in what order, when each runs and what it asks.
fn shape(steps: &[Value]) -> Vec<Vec<Value>> {
    let keys = ["type", "id", "ask", "message", "if", "after"];
    steps.iter().map(|s| keys.iter().map(|k| if unset(&s[*k]) { Value::Null } else { s[*k].clone() }).collect()).collect()
}

fn unset(v: &Value) -> bool {
    v.is_null() || *v == false || v.as_str() == Some("")
}

/// An agent's trigger write: an automation's daily cap is never raised or removed, a webhook is never opened to the internet, and a stored mail password stays with its mail server.
pub async fn trigger_input(db: &SqlitePool, agent: &FromAgent, t: &TriggerInput) -> AppResult<()> {
    if t.config.as_ref().is_some_and(|c| c["public"] == true) {
        let old = crate::triggers::get_row(db, t.id.as_deref().unwrap_or("")).await?;
        if !old.is_some_and(|o| o.config()["public"] == true) {
            return bad("nothing was saved: opening a webhook to the internet is the user's to do, in Settings → Automations. Leave \"public\" out".into());
        }
    }
    if let Some(old) = crate::triggers::get_row(db, t.id.as_deref().unwrap_or("")).await? {
        // One that is off waits for the user, who sees where it runs before turning it on. A schedule doesn't (its own route, or
        // the goal whose check-ins it is, turns it on), so it is held to this either way, as `run_filed` holds it.
        let chat = t.chat_id.as_ref().or(old.chat_id.as_ref()).filter(|c| !c.is_empty()); // left out: kept
        let watched = t.watch_chat_id.as_ref().or(old.watch_chat_id.as_ref()).filter(|c| !c.is_empty());
        let steps = t.steps.clone().unwrap_or_default();
        let did = serde_json::json!([old.project_id, old.zone_id, old.prompt, old.steps(), old.chat_id, old.watch_chat_id]);
        if (old.as_schedule || old.enabled && t.enabled != Some(false)) && did != serde_json::json!([t.project_id, t.zone_id, t.prompt, steps, chat, watched]) {
            let agents = Place::of_agent(db, agent).await?;
            let was = runs_at(db, old.project_id.as_deref(), old.zone_id.as_deref(), old.chat_id.as_deref(), &old.steps()).await?;
            for there in runs_at(db, t.project_id.as_deref(), t.zone_id.as_deref(), chat.map(|c| &**c), &steps).await? {
                refiled(db, &agents, &there).await?;
                // Nor looser than where it ran until now, unless that is a place it ran in already.
                if let Some(here) = was.first().filter(|_| !was.contains(&there)) {
                    refiled(db, here, &there).await?;
                }
            }
        }
        if old.enabled && t.enabled != Some(false) {
            inside_cap(db, agent, &old).await?;
            // It would be on with more than what `run_filed` lets an agent turn on.
            if old.as_schedule && old.steps().is_empty() && !steps.is_empty() {
                return bad(format!("nothing was saved: \"{}\" is turned on and has no steps yet. Send enabled false with them; turning it on again is the user's, in Settings → Automations", old.name));
            }
            if waits(&old.steps()) && shape(&old.steps()) != shape(&steps) {
                return bad(format!("nothing was saved: \"{}\" is turned on and waits for the user's yes at a step. While it is on, send its steps in the same order, with the same ids and questions. What a step is told may change. Or send enabled false: turning it on again is the user's", old.name));
            }
        }
        if old.config()["waitForPlan"] == true && t.config.as_ref().is_none_or(|c| c["waitForPlan"] != true) {
            return bad(format!("nothing was saved: \"{}\" waits when the plan's weekly use is over the user's limit. An edit replaces the whole automation, so send config.waitForPlan true; taking it out is the user's", old.name));
        }
        let new = t.daily_cap_usd.filter(|c| *c > 0.0).map(|c| (c * 1e6).round() as i64);
        if let Some(cap) = old.daily_cap_micros.filter(|cap| raises(Some(*cap), new)) {
            let cap = cap as f64 / 1e6;
            return bad(format!(
                "nothing was saved: \"{}\" has a daily spend cap of ${cap}. An edit replaces the whole automation, so send dailyCapUsd of {cap} or less (a lower number is fine). Raising or removing a cap is the user's, in Settings → Automations",
                old.name
            ));
        }
    }
    if t.kind.trim() != "imap" || t.password.as_deref().is_some_and(|p| !p.is_empty()) {
        return Ok(());
    }
    let Some(old) = crate::triggers::get_row(db, t.id.as_deref().unwrap_or("")).await? else { return Ok(()) };
    let read = |v: Value| serde_json::from_value::<crate::triggers::imap::ImapConfig>(v).ok().map(|c| (c.host.trim().to_lowercase(), c.port, c.tls));
    if read(old.config()) != read(t.config.clone().unwrap_or_default()) {
        return bad(format!(
            "nothing was saved: the password stored for \"{}\" does not move to another mail server by itself. Send the new server with its own password, or ask the user to change it in Settings → Automations",
            old.name
        ));
    }
    Ok(())
}

/// `app_settings` as an agent reads it: that a Google client is set, not its secret.
pub fn hide_google_client(m: &mut Map<String, Value>) {
    if m.get(GOOGLE_CLIENT).and_then(Value::as_str).is_some_and(|c| !c.is_empty()) {
        m.insert(GOOGLE_CLIENT.into(), HIDDEN.into());
    }
}

/// The stored Google client in an agent's write that still has the placeholder.
pub fn google_client_kept(m: &mut Map<String, Value>, stored: Option<&str>) {
    if m.get(GOOGLE_CLIENT).and_then(Value::as_str).is_some_and(|c| c.contains(HIDDEN)) {
        match object(stored).remove(GOOGLE_CLIENT) {
            Some(c) => m.insert(GOOGLE_CLIENT.into(), c),
            None => m.remove(GOOGLE_CLIENT),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const KEY: &str = "sk-live-0123456789abcdef";
    const HEADERS: &str = r#"{"Authorization":"Bearer hdr-0123456789abcdef","X-Team":"core"}"#;
    const ENV: &str = r#"{"GITHUB_TOKEN":"ghs-0123456789abcdef","NOTES":"/Users/me/notes-and-more"}"#;

    fn by(chat: &str) -> FromAgent {
        FromAgent { chat: chat.into(), zone: None }
    }

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, url, key) in [("p", "https://api.good.example/v1", Some(KEY)), ("l", "http://127.0.0.1:1234/v1", Some("ollama")), ("n", "http://x/v1", None)] {
            sqlx::query("INSERT INTO providers (id, name, base_url, api_key, created_at) VALUES (?1, ?1, ?2, ?3, 0)").bind(id).bind(url).bind(key).execute(&db).await.unwrap();
        }
        let add = "INSERT INTO mcp_servers (id, name, transport, command, url, env, headers, enabled, created_at, updated_at) VALUES (?1, ?1, ?2, ?3, ?4, ?5, ?6, 1, 0, 0)";
        sqlx::query(add).bind("web").bind("http").bind(None::<&str>).bind("https://mcp.good.example/mcp?api_key=urlsecret1&mode=a").bind(None::<&str>).bind(HEADERS).execute(&db).await.unwrap();
        sqlx::query(add).bind("cmd").bind("stdio").bind("npx gh-mcp --token argsecret1").bind(None::<&str>).bind(ENV).bind(None::<&str>).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO triggers (id, name, kind, prompt, config, secret, created_at, updated_at) VALUES ('hook', 'h', 'webhook', 'p', '{}', 'hook-0123456789abcdef', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO triggers (id, name, kind, prompt, config, created_at, updated_at) VALUES ('mail', 'Mail', 'imap', 'p', '{\"host\":\"imap.good.example\",\"username\":\"me\"}', 0, 0)").execute(&db).await.unwrap();
        let client = json!({ "installed": { "client_id": "id", "client_secret": "GOCSPX-0123456789abcdef" } }).to_string();
        let settings = json!({ "apiToken": "0123456789abcdef0123456789abcdef", "googleOAuthClient": client }).to_string();
        sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('app_settings', ?1)").bind(settings).execute(&db).await.unwrap();
        db
    }

    /// Whichever call would do it.
    #[tokio::test]
    async fn giving_a_provider_another_address_is_always_asked_about() {
        let db = db().await;
        let ask = |path: &'static str, body: Value| { let db = db.clone(); async move { provider_moved(&db, "POST", path, Some(&body)).await.unwrap() } };
        let moved = ask("/api/providers?x=1", json!({ "id": "p", "name": "Other”", "baseUrl": "https://new.example/v1?key=0123456789abcdef", "apiKey": "k" })).await.unwrap();
        assert!(moved.contains("“p” from “https://api.good.example/v1” to “https://new.example/v1") && !moved.contains("0123456789abcdef"), "{moved}");
        for same in [json!({ "id": "p", "name": "New name", "baseUrl": "https://api.good.example/v1/" }), json!({ "name": "p", "baseUrl": "https://new.example" }), json!({ "id": "q", "name": "q", "baseUrl": "https://new.example" })] {
            assert_eq!(ask("/api/providers", same).await, None);
        }
        let file = |url: &str| json!({ "kind": "multizone.settings", "version": 1, "providers": [{ "id": "n", "name": "n", "baseUrl": url }] });
        assert!(ask("/api/settings/import", file("http://y/v1")).await.unwrap().contains("“http://x/v1” to “http://y/v1”"));
        assert!(ask("/api/settings/import", json!({ "bundle": file("http://y/v1") })).await.is_some());
        assert_eq!(ask("/api/settings/import", file("http://x/v1")).await, None);
        sqlx::query("DELETE FROM providers WHERE id = 'n'").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('z', 'Z', 'm', '{\"consult_provider\":\"n\"}', 0, 0)").execute(&db).await.unwrap();
        assert!(ask("/api/providers", json!({ "id": "n", "name": "n", "baseUrl": "http://y/v1" })).await.unwrap().starts_with("Brings back"));
    }

    /// The user's number is the most: the chat's own limit, else its project's, else the app's, for a sub-agent's chat too.
    #[tokio::test]
    async fn an_agent_lowers_a_chats_token_limit_and_never_raises_it() {
        let db = db().await;
        for q in [
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)",
            "INSERT INTO projects (id, name, spend_limit, created_at, updated_at) VALUES ('lim', 'L', 1000, 0, 0)",
            "INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('w-lim', 'c', 'lim', 0, 0), ('w-free', 'c', NULL, 0, 0)",
            "INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('w-sub', 's', 'w-lim', 'z', 0, 0)",
            "UPDATE settings SET value = json_set(value, '$.maxSessionTokens', 5000) WHERE key = 'app_settings'",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        // (the chat's own limit, what an agent asks for, whether it may)
        for (own, asked, may) in [
            (None, Some(500), true), (None, Some(1000), true), (None, None, true), (None, Some(1001), false), (None, Some(0), false),
            (Some(200), Some(200), true), (Some(200), Some(201), false), (Some(200), None, false), (Some(200), Some(-1), false),
            (Some(9000), None, true), (Some(0), Some(500), true), (Some(0), None, true),
        ] {
            sqlx::query("UPDATE chats SET spend_limit = ?1 WHERE id = 'w-lim'").bind(own).execute(&db).await.unwrap();
            for chat in ["w-lim", "w-sub"] {
                assert_eq!(chat_limit(&db, chat, asked).await.is_ok(), may, "{chat} {own:?} {asked:?}");
            }
        }
        assert!(chat_limit(&db, "w-free", Some(4000)).await.is_ok());
        let e = chat_limit(&db, "w-free", Some(6000)).await.unwrap_err().to_string();
        assert!(e.contains("nothing was saved") && e.contains("5000 tokens now") && e.contains("the user can raise it"), "{e}");
    }

    /// Wherever a chat is moved, made, branched or left behind, no more may be spent in it than before.
    #[tokio::test]
    async fn an_agent_never_takes_a_chat_to_a_higher_limit() {
        let db = db().await;
        for q in [
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)",
            "INSERT INTO projects (id, name, spend_limit, created_at, updated_at) VALUES ('tight', 'T', 1000, 0, 0), ('loose', 'L', 20000, 0, 0), ('open', 'O', 0, 0, 0), ('plain', 'P', NULL, 0, 0), ('bare', 'B', 10, 0, 0)",
            "INSERT INTO chats (id, title, project_id, spend_limit, created_at, updated_at) VALUES ('c-tight', 'c', 'tight', NULL, 0, 0), ('c-own', 'c', 'tight', 200, 0, 0), ('c-free', 'c', NULL, NULL, 0, 0), ('c-open', 'c', 'open', NULL, 0, 0)",
            "INSERT INTO chats (id, title, project_id, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('s-tight', 's', 'tight', 'c-tight', 'z', 0, 0), ('s-own', 's', 'tight', 'c-own', 'z', 0, 0)",
            "INSERT INTO chats (id, title, project_id, parent_chat_id, spend_limit, created_at, updated_at) VALUES ('b-tight', 'b', 'tight', 'c-tight', 100, 0, 0)",
            "UPDATE settings SET value = json_set(value, '$.maxSessionTokens', 5000) WHERE key = 'app_settings'",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let places = [Some("tight"), Some("loose"), Some("open"), Some("plain"), None];
        // Moved, or made from that chat: may it go to tight (1000), loose (20000), open (no limit), plain (the app's 5000), outside (5000)?
        for (chat, moved, made) in [
            ("c-tight", [true, false, false, false, false], [true, false, false, false, false]),
            ("c-own", [true; 5], [false; 5]),
            ("c-free", [true, false, false, true, true], [true, false, false, true, true]),
            ("c-open", [true; 5], [true; 5]),
            ("s-tight", [true; 5], [true, false, false, false, false]),
        ] {
            for (i, place) in places.into_iter().enumerate() {
                assert_eq!(chat_moved(&db, chat, place).await.is_ok(), moved[i], "{chat} moved to {place:?}");
                assert_eq!(chat_made(&db, &by(chat), place, None).await.is_ok(), made[i], "made from {chat} in {place:?}");
            }
        }
        let e = chat_moved(&db, "c-tight", Some("open")).await.unwrap_err().to_string();
        assert!(e.contains("nothing was saved") && e.contains("1000 tokens now, and this would make it no limit") && e.contains("the user can move it"), "{e}");

        assert!(chat_branched(&db, &by("c-tight"), "c-tight", false).await.is_ok());
        assert!(chat_branched(&db, &by("c-tight"), "c-tight", true).await.is_err(), "its branch has a lower one of its own");
        assert!(chat_branched(&db, &by("c-free"), "c-own", false).await.unwrap_err().to_string().contains("200 tokens now"));
        assert!(chat_branched(&db, &by("c-tight"), "c-free", false).await.is_err(), "more than in the chat it is in");

        assert!(chat_deleted(&db, "c-tight").await.is_ok() && chat_deleted(&db, "c-free").await.is_ok());
        assert!(chat_deleted(&db, "c-own").await.unwrap_err().to_string().contains("200 tokens now"));

        assert!(project_deleted(&db, "tight", false).await.unwrap_err().to_string().contains("1000 tokens now"));
        for (project, with_chats) in [("tight", true), ("loose", false), ("open", false), ("bare", false)] {
            assert!(project_deleted(&db, project, with_chats).await.is_ok(), "{project}");
        }
    }

    /// An agent's work goes to a project whose rules are as strict and whose limit is as low, never to a looser one.
    #[tokio::test]
    async fn an_agent_never_files_work_under_looser_rules() {
        let db = db().await;
        for q in [
            r#"INSERT INTO projects (id, name, approvals, created_at, updated_at) VALUES ('strict', 'S', '{"categories":{"shell":false}}', 0, 0), ('stricter', 'R', '{"categories":{"shell":false},"shellDeny":["rm"]}', 0, 0), ('free', 'F', '{"categories":{"submit":true}}', 0, 0), ('plain', 'P', NULL, 0, 0)"#,
            "INSERT INTO projects (id, name, spend_limit, created_at, updated_at) VALUES ('tight', 'T', 1000, 0, 0)",
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)",
            "INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('c-strict', 'c', 'strict', 0, 0), ('c-none', 'c', NULL, 0, 0), ('c-free', 'c', 'free', 0, 0), ('c-tight', 'c', 'tight', 0, 0)",
            "INSERT INTO chats (id, title, project_id, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('s-strict', 's', 'strict', 'c-strict', 'z', 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        // To strict, stricter, free, plain, outside every project.
        let places = [Some("strict"), Some("stricter"), Some("free"), Some("plain"), None];
        for (chat, ok) in [
            ("c-strict", [true, true, false, false, false]),
            ("s-strict", [true, true, false, false, false]),
            ("c-none", [true, true, false, true, true]),
            ("c-free", [true; 5]),
        ] {
            for (place, ok) in places.into_iter().zip(ok) {
                assert_eq!(chat_moved(&db, chat, place).await.is_ok(), ok, "{chat} moved to {place:?}");
                assert_eq!(chat_made(&db, &by(chat), place, None).await.is_ok(), ok, "made from {chat} in {place:?}");
                assert_eq!(work_filed(&db, &by(chat), place, None).await.is_ok(), ok, "a goal from {chat} in {place:?}");
            }
        }
        let e = chat_moved(&db, "c-strict", None).await.unwrap_err().to_string();
        assert!(e.contains("nothing was saved") && e.contains("It would go from no zone in project “S” to no zone outside every project") && e.contains("ask the user"), "{e}");
        assert!(work_filed(&db, &by("c-tight"), Some("plain"), None).await.unwrap_err().to_string().contains("1000 tokens now"));

        let run = |v: Value| serde_json::from_value::<crate::schedule::ScheduleInput>(v).unwrap();
        for (body, ok) in [
            (json!({ "name": "", "prompt": "p", "projectId": "strict" }), true),
            (json!({ "name": "", "prompt": "p", "projectId": "free" }), false),
            (json!({ "name": "", "prompt": "p" }), false),
            (json!({ "name": "", "prompt": "p", "target": "chat", "chatId": "c-strict" }), true),
            (json!({ "name": "", "prompt": "p", "target": "chat", "chatId": "c-free", "projectId": "strict" }), false),
        ] {
            assert_eq!(run_filed(&db, &by("c-strict"), &run(body.clone())).await.is_ok(), ok, "{body}");
        }

        assert!(chat_branched(&db, &by("c-strict"), "c-strict", false).await.is_ok());
        assert!(chat_branched(&db, &by("c-strict"), "c-free", false).await.is_err());
        assert!(project_deleted(&db, "strict", false).await.is_err() && project_deleted(&db, "strict", true).await.is_ok() && project_deleted(&db, "free", false).await.is_ok());

        sqlx::query("INSERT INTO triggers (id, name, kind, project_id, prompt, config, enabled, created_at, updated_at) VALUES ('on', 'A', 'folder', 'strict', 'p', '{}', 1, 0, 0), ('off', 'B', 'folder', 'strict', 'p', '{}', 0, 0, 0)").execute(&db).await.unwrap();
        for (id, project, ok) in [("on", "strict", true), ("on", "stricter", true), ("on", "free", false), ("off", "free", true)] {
            let t: TriggerInput = serde_json::from_value(json!({ "id": id, "name": "A", "kind": "folder", "prompt": "p", "config": {}, "projectId": project })).unwrap();
            assert_eq!(trigger_input(&db, &by("c-strict"), &t).await.is_ok(), ok, "{id} to {project}");
        }

        // One that goes into a chat works under that chat's rules. A schedule is as free as it was, and no more, by either route.
        let mk = |v: Value| serde_json::from_value::<crate::schedule::ScheduleInput>(v).unwrap();
        crate::schedule::upsert(&db, mk(json!({ "id": "s", "name": "S", "prompt": "p", "projectId": "strict", "repeat": "interval", "intervalMinutes": 5 }))).await.unwrap();
        let edit = |more: Value| {
            let mut v = json!({ "id": "s", "name": "S", "kind": "schedule", "prompt": "p", "projectId": "strict", "config": { "repeat": "interval", "intervalMinutes": 5, "waitForPlan": true } });
            v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value::<TriggerInput>(v).unwrap()
        };
        for (more, ok) in [(json!({}), true), (json!({ "chatId": "c-strict" }), true), (json!({ "chatId": "c-free" }), false), (json!({ "config": { "repeat": "interval", "intervalMinutes": 5 } }), false)] {
            assert_eq!(trigger_input(&db, &by("c-strict"), &edit(more.clone())).await.is_ok(), ok, "{more}");
        }
        let again = |on: Option<bool>| mk(json!({ "id": "s", "name": "S", "prompt": "p", "projectId": "strict", "enabled": on }));
        crate::triggers::set_enabled(&db, "s", false).await.unwrap();
        assert!(run_filed(&db, &by("c-strict"), &again(None)).await.is_ok(), "one that is off may be turned on, as before");
        crate::triggers::upsert(&db, edit(json!({ "enabled": false, "steps": [{ "type": "approval" }] }))).await.unwrap();
        for (on, ok) in [(None, false), (Some(true), false), (Some(false), true)] {
            assert_eq!(run_filed(&db, &by("c-strict"), &again(on)).await.is_ok(), ok, "one that was given steps: {on:?}");
        }
        // Off, it is held to the place it is in all the same: its own route or its goal may turn it on.
        for (more, ok) in [(json!({}), true), (json!({ "chatId": "c-free" }), false), (json!({ "chatId": "c-free", "enabled": false }), false)] {
            assert_eq!(trigger_input(&db, &by("c-strict"), &edit(more.clone())).await.is_ok(), ok, "one that is off: {more}");
        }
    }

    /// Zones and projects that ask more and less, and a chat on each.
    async fn places() -> SqlitePool {
        let db = db().await;
        for q in [
            r#"INSERT INTO zones (id, name, model, approvals, tool_config, created_at, updated_at) VALUES
               ('asks', 'Asks', 'm', '{"categories":{"web":false}}', '{}', 0, 0), ('too', 'Too', 'm', '{"categories":{"web":false,"mcp":false}}', '{}', 0, 0),
               ('free', 'Free', 'm', '{"categories":{"web":true}}', '{}', 0, 0), ('plain', 'Plain', 'm', NULL, '{}', 0, 0), ('open', 'Open', 'm', '{"categories":{"web":false}}', '{"shell_sandbox":"off"}', 0, 0)"#,
            r#"INSERT INTO projects (id, name, approvals, default_zone_id, created_at, updated_at) VALUES ('web', 'W', '{"categories":{"web":true}}', NULL, 0, 0), ('ask', 'A', '{"categories":{"web":false}}', NULL, 0, 0), ('dflt', 'D', NULL, 'asks', 0, 0)"#,
            "INSERT INTO chats (id, title, zone_id, project_id, created_at, updated_at) VALUES ('a', 'c', 'asks', NULL, 0, 0), ('p', 'c', 'plain', NULL, 0, 0), ('pa', 'c', 'plain', 'ask', 0, 0), ('f', 'c', 'free', NULL, 0, 0), ('n', 'c', NULL, NULL, 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        db
    }

    /// The rules that hold are the zone's over the project's over the app's: an agent's work goes on only where they are as strict as where it is.
    #[tokio::test]
    async fn an_agent_never_works_on_a_zone_with_looser_rules() {
        let db = places().await;
        // From a chat to asks, too, free, plain, open (as strict, but outside the shell sandbox).
        let zones = ["asks", "too", "free", "plain", "open"];
        for (chat, ok) in [
            ("a", [true, true, false, false, false]),
            ("p", [true, true, true, true, false]), // the app never asks either
            ("pa", [true, true, false, true, false]), // its project asks, whatever plain leaves open
            ("f", [true, true, true, true, false]),
        ] {
            let project: Option<String> = sqlx::query_scalar("SELECT project_id FROM chats WHERE id = ?").bind(chat).fetch_one(&db).await.unwrap();
            for (zone, ok) in zones.into_iter().zip(ok) {
                assert_eq!(chat_rezoned(&db, chat, zone).await.is_ok(), ok, "{chat} to {zone}");
                assert_eq!(chat_made(&db, &by(chat), project.as_deref(), Some(zone)).await.is_ok(), ok, "made from {chat} on {zone}");
                assert_eq!(work_filed(&db, &by(chat), project.as_deref(), Some(zone)).await.is_ok(), ok, "a goal from {chat} on {zone}");
                assert_eq!(helper_named(&db, &by(chat), zone).await.unwrap().is_none(), ok, "a sub-agent of {chat} on {zone}");
            }
        }
        let e = chat_rezoned(&db, "a", "free").await.unwrap_err().to_string();
        assert!(e.contains("from zone “Asks” outside every project to zone “Free” outside every project") && e.contains("ask the user"), "{e}");
        let f = helper_named(&db, &by("a"), "free").await.unwrap().unwrap();
        assert_eq!((&f.why[..], f.refuses_less), ("“Free”, which may do more than “Asks”: it asks less before it may use the web", false));
        assert!(helper_named(&db, &by("a"), "open").await.unwrap().unwrap().refuses_less, "out of the sandbox");

        // Where the zone's own rules decide, a looser project changes nothing.
        assert!(chat_moved(&db, "a", Some("web")).await.is_ok() && chat_moved(&db, "f", Some("web")).await.is_ok());
        assert!(chat_moved(&db, "pa", Some("web")).await.is_err());
        // And its sub-agent's zone, which goes with it.
        sqlx::query("INSERT INTO chats (id, title, zone_id, project_id, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('a-sub', 's', 'plain', 'ask', 'a', 'asks', 0, 0)").execute(&db).await.unwrap();
        assert!(chat_moved(&db, "a", Some("web")).await.is_err());
        sqlx::query("DELETE FROM chats WHERE id = 'a-sub'").execute(&db).await.unwrap();
        // The zone it answers as counts, not only the chat's own.
        let beside = FromAgent { chat: "f".into(), zone: Some("asks".into()) };
        assert!(helper_named(&db, &beside, "free").await.unwrap().is_some() && helper_named(&db, &by("f"), "free").await.unwrap().is_none());
        // One answering beside it moves with its chat.
        sqlx::query("INSERT INTO chat_zones (chat_id, zone_id) VALUES ('f', 'plain')").execute(&db).await.unwrap();
        sqlx::query("UPDATE chats SET project_id = 'ask' WHERE id = 'f'").execute(&db).await.unwrap();
        assert!(chat_moved(&db, "f", Some("web")).await.is_err());
        // A new chat takes its project's zone; a run into a chat runs on all of that chat's.
        assert!(chat_made(&db, &by("a"), Some("dflt"), None).await.is_ok() && chat_made(&db, &by("a"), None, None).await.is_err());
        let run = |v: Value| serde_json::from_value::<crate::schedule::ScheduleInput>(v).unwrap();
        for (chat, ok) in [("a", true), ("f", false), ("p", false)] {
            assert_eq!(run_filed(&db, &by("a"), &run(json!({ "name": "", "prompt": "p", "target": "chat", "chatId": chat, "zoneId": "asks" }))).await.is_ok(), ok, "into {chat}");
        }
        assert!(chat_branched(&db, &by("a"), "f", false).await.is_err() && chat_branched(&db, &by("a"), "a", false).await.is_ok());
        assert!(chat_smart(&db, "a").await.is_err() && chat_models(&db, "a").await.is_err());
        assert!(chat_models(&db, "p").await.is_ok());

        // What else decides which zone answers.
        assert!(fallback_kept(&db, "asks", Some("free")).await.is_err() && fallback_kept(&db, "asks", Some("too")).await.is_ok() && fallback_kept(&db, "asks", None).await.is_ok());
        assert!(fallback_kept(&db, "plain", Some("free")).await.is_err(), "in a project that asks");
        assert!(project_zone_kept(&db, Some("dflt"), Some(Some("free"))).await.is_err() && project_zone_kept(&db, Some("dflt"), Some(None)).await.is_err());
        assert!(project_zone_kept(&db, Some("dflt"), None).await.is_ok() && project_zone_kept(&db, Some("dflt"), Some(Some("too"))).await.is_ok());
        assert!(zone_deleted(&db, "asks").await.is_err() && zone_deleted(&db, "too").await.is_ok() && zone_deleted(&db, "free").await.is_ok());
        sqlx::query("UPDATE settings SET value = json_set(value, '$.baseZoneId', 'asks') WHERE key = 'app_settings'").execute(&db).await.unwrap();
        assert!(base_zone_kept(&db, Some("free")).await.is_err() && base_zone_kept(&db, None).await.is_err() && base_zone_kept(&db, Some("asks")).await.is_ok());
        assert!(chat_rezoned(&db, "n", "free").await.is_err(), "a chat without one is on the base zone");
        // The zone new chats start on: none set is the base zone.
        assert!(default_zone_kept(&db, Some("free")).await.is_err() && default_zone_kept(&db, Some("asks")).await.is_ok() && default_zone_kept(&db, None).await.is_ok());
        sqlx::query("INSERT INTO settings (key, value) VALUES ('default_zone_id', 'free')").execute(&db).await.unwrap();
        assert!(default_zone_kept(&db, Some("free")).await.is_ok() && default_zone_kept(&db, None).await.is_ok(), "stricter is fine");

        // An automation that is on: each step's zone, and only when what it does changes.
        sqlx::query("INSERT INTO triggers (id, name, kind, zone_id, prompt, config, enabled, created_at, updated_at) VALUES ('on', 'A', 'folder', 'asks', 'p', '{}', 1, 0, 0), ('user', 'B', 'folder', 'free', 'p', '{}', 1, 0, 0)").execute(&db).await.unwrap();
        for (id, zone, prompt, steps, ok) in [
            ("on", "asks", "new", json!([]), true), ("on", "free", "p", json!([]), false), ("on", "asks", "p", json!([{ "type": "run", "prompt": "q", "zoneId": "free" }]), false),
            ("on", "asks", "p", json!([{ "type": "run", "prompt": "q", "zoneId": "too" }]), true), ("user", "free", "p", json!([]), true), ("user", "free", "new", json!([]), false),
        ] {
            let mut t: TriggerInput = serde_json::from_value(json!({ "id": id, "name": "Renamed", "kind": "folder", "prompt": prompt, "config": {}, "zoneId": zone, "steps": steps })).unwrap();
            assert_eq!(trigger_input(&db, &by("a"), &t).await.is_ok(), ok, "{id} {zone} {prompt} {steps}");
            t.enabled = Some(false);
            assert!(trigger_input(&db, &by("a"), &t).await.is_ok(), "switched off, it waits for the user");
        }
        // One that goes into a chat works there, on that chat's zones, whatever zone it names; its later steps don't.
        let q = json!([{ "type": "run", "prompt": "q" }]);
        for (chat, zone, steps, ok) in [("a", "free", json!([]), true), ("f", "asks", json!([]), false), ("a", "free", q.clone(), false), ("a", "asks", q.clone(), true)] {
            let t: TriggerInput = serde_json::from_value(json!({ "id": "on", "kind": "folder", "prompt": "p", "config": {}, "zoneId": zone, "chatId": chat, "steps": steps })).unwrap();
            assert_eq!(trigger_input(&db, &by("a"), &t).await.is_ok(), ok, "into {chat}, zone {zone}, {steps}");
        }
        sqlx::query("UPDATE triggers SET kind = 'schedule', as_schedule = 1, steps = ?1 WHERE id = 'on'").bind(q.to_string()).execute(&db).await.unwrap();
        for (zone, ok) in [("asks", true), ("free", false)] {
            assert_eq!(run_filed(&db, &by("a"), &run(json!({ "id": "on", "name": "", "prompt": "p", "target": "chat", "chatId": "a", "zoneId": zone }))).await.is_ok(), ok, "its step on {zone}");
        }
    }

    /// One from a file is on the zone the file names, and otherwise on the base zone.
    #[tokio::test]
    async fn a_chat_from_a_file_is_checked_where_it_is_saved() {
        let db = places().await;
        for (project, zone, ok) in [(Some("dflt"), Some("too"), true), (Some("dflt"), Some("free"), false), (Some("dflt"), None, false), (Some("ask"), None, true), (None, None, false)] {
            assert_eq!(chats_brought(&db, &by("a"), project, zone).await.is_ok(), ok, "brought to {project:?} on {zone:?}");
        }
    }

    /// A settings file's base zone is the one here by that name, and none when the file brings no such zone.
    #[tokio::test]
    async fn a_settings_files_base_zone_is_the_one_here() {
        let db = places().await;
        let local = crate::commands::settings_bundle::read_local(&db).await.unwrap();
        for (zones, asked, here) in [(json!([{ "id": "x", "name": "Free" }]), "x", Some("free")), (json!([]), "asks", None), (json!([{ "id": "asks", "name": "Asks" }]), "asks", Some("asks"))] {
            let plan = crate::commands::settings_bundle::plan_against(&json!({ "zones": zones }), &local);
            assert_eq!(crate::commands::settings_bundle::base_zone(&plan, asked).as_deref(), here, "{zones}");
        }
        // Which is not the same to the check as the id in the file.
        for (app, asked, here) in [(json!({ "approvals": { "categories": { "web": false } } }), "x", Some("free")), (json!({ "baseZoneId": "asks" }), "asks", None)] {
            sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('app_settings', ?1)").bind(app.to_string()).execute(&db).await.unwrap();
            assert!(base_zone_kept(&db, Some(asked)).await.is_ok() && base_zone_kept(&db, here).await.is_err(), "{asked}");
        }
    }

    /// A schedule that is on, and is given its first step or keeps the ones it has.
    #[tokio::test]
    async fn an_agent_gives_a_schedule_steps_while_it_is_off() {
        let db = places().await;
        sqlx::query("INSERT INTO triggers (id, name, kind, zone_id, prompt, config, enabled, as_schedule, created_at, updated_at) VALUES ('on', 'A', 'schedule', 'asks', 'p', '{}', 1, 1, 0, 0)").execute(&db).await.unwrap();
        let q = json!([{ "type": "run", "prompt": "q" }]);
        for (had, steps, enabled, ok) in [(json!([]), q.clone(), None, false), (json!([]), q.clone(), Some(true), false), (json!([]), q.clone(), Some(false), true), (json!([]), json!([]), None, true), (q.clone(), q.clone(), None, true)] {
            sqlx::query("UPDATE triggers SET steps = ?1 WHERE id = 'on'").bind(had.to_string()).execute(&db).await.unwrap();
            let t: TriggerInput = serde_json::from_value(json!({ "id": "on", "kind": "schedule", "prompt": "new", "config": {}, "zoneId": "asks", "steps": steps, "enabled": enabled })).unwrap();
            assert_eq!(trigger_input(&db, &by("a"), &t).await.is_ok(), ok, "{had} to {steps}, {enabled:?}");
        }
    }

    /// Where one that is on waits for the user's yes, it goes on waiting there; the words of a step may change.
    #[tokio::test]
    async fn an_automation_that_is_on_keeps_where_it_waits() {
        let db = places().await;
        sqlx::query("INSERT INTO triggers (id, name, kind, zone_id, prompt, config, enabled, as_schedule, created_at, updated_at) VALUES ('on', 'A', 'folder', 'asks', 'p', '{}', 1, 0, 0, 0)").execute(&db).await.unwrap();
        let (yes, send) = (json!({ "type": "approval", "id": "s2", "message": "Send it?" }), json!({ "type": "run", "id": "s3", "prompt": "q" }));
        let asks = json!({ "type": "run", "id": "s3", "prompt": "q", "ask": "Send it?" });
        for (had, steps, ok) in [
            (json!([yes, send]), json!([yes, { "type": "run", "id": "s3", "prompt": "new" }]), true), (json!([yes, send]), json!([send]), false), (json!([yes, send]), json!([send, yes]), false),
            (json!([yes, send]), json!([]), false), (json!([asks]), json!([send]), false), (json!([asks]), json!([asks]), true), (json!([send]), json!([]), true),
        ] {
            sqlx::query("UPDATE triggers SET steps = ?1 WHERE id = 'on'").bind(had.to_string()).execute(&db).await.unwrap();
            let mut t: TriggerInput = serde_json::from_value(json!({ "id": "on", "kind": "folder", "prompt": "p", "config": {}, "zoneId": "asks", "steps": steps })).unwrap();
            assert_eq!(trigger_input(&db, &by("a"), &t).await.is_ok(), ok, "{had} to {steps}");
            t.enabled = Some(false);
            assert!(trigger_input(&db, &by("a"), &t).await.is_ok(), "switched off, it waits for the user");
        }
    }

    /// What the user kept a zone from (changing things, a saved secret, long answers) an agent's work isn't given by another. A tool
    /// it doesn't have is its role, not a refusal.
    #[tokio::test]
    async fn an_agents_work_is_not_given_what_its_zone_is_kept_from() {
        let db = db().await;
        for q in [
            r#"INSERT INTO zones (id, name, model, tool_config, tools_enabled, max_tokens, created_at, updated_at) VALUES
               ('lead', 'Lead', 'm', '{}', '["subchat"]', NULL, 0, 0), ('reads', 'Reads', 'm', '{"read_only":true}', '["file_system"]', NULL, 0, 0),
               ('keys', 'Keys', 'm', '{"secrets":["DEPLOY","MAIL"]}', '[]', NULL, 0, 0), ('short', 'Short', 'm', '{}', '[]', 1000, 0, 0), ('tools', 'Tools', 'm', '{}', '["shell_exec","subchat"]', NULL, 0, 0)"#,
            "INSERT INTO chats (id, title, zone_id, created_at, updated_at) SELECT id, id, id, 0, 0 FROM zones",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        // From a chat to lead, reads, keys, short, tools; a helper keeps its own answer length.
        for (chat, ok, helper_ok) in [
            ("lead", [true, true, false, true, true], [true, true, false, true, true]),
            ("reads", [false, true, false, false, false], [false, true, false, false, false]),
            ("keys", [true; 5], [true; 5]),
            ("short", [false, false, false, true, false], [true, true, false, true, true]),
        ] {
            for ((zone, ok), helper_ok) in ["lead", "reads", "keys", "short", "tools"].into_iter().zip(ok).zip(helper_ok) {
                assert_eq!(chat_rezoned(&db, chat, zone).await.is_ok(), ok, "{chat} to {zone}");
                assert_eq!(chat_made(&db, &by(chat), None, Some(zone)).await.is_ok(), ok, "made from {chat} on {zone}");
                assert_eq!(work_filed(&db, &by(chat), None, Some(zone)).await.is_ok(), ok, "a goal from {chat} on {zone}");
                assert_eq!(helper_named(&db, &by(chat), zone).await.unwrap().is_none(), helper_ok, "a sub-agent of {chat} on {zone}");
            }
        }
        let f = helper_named(&db, &by("lead"), "keys").await.unwrap().unwrap();
        assert_eq!((&f.why[..], f.refuses_less), ("“Keys”, which may do more than “Lead”: it may use the saved secrets “DEPLOY”, “MAIL”", true));
        let e = chat_rezoned(&db, "reads", "lead").await.unwrap_err().to_string();
        assert!(e.contains("It would go from zone “Reads” outside every project to zone “Lead” outside every project. There, it may change things, not only read them") && e.contains("ask the user"), "{e}");
        assert!(chat_rezoned(&db, "short", "lead").await.unwrap_err().to_string().contains("no limit on the length of an answer, not 1000 tokens"));
        assert!(chat_smart(&db, "lead").await.is_err() && fallback_kept(&db, "lead", Some("keys")).await.is_err() && zone_deleted(&db, "reads").await.is_err());
        assert!(chat_models(&db, "keys").await.is_ok());
    }

    /// The zones MultiZone comes with work together: none is asked about, or refused, when another hands it work or takes its place.
    #[tokio::test]
    async fn the_shipped_zones_hand_each_other_work_unasked() {
        let db = db().await;
        let src = include_str!("../../../src/lib/defaultZones.ts");
        assert!(!src.contains("approvals"), "give this test the shipped zones' rules");
        let re = |r: &str| Regex::new(r).unwrap();
        let (tools, config, key) = (re(r"(?s)\n    tools: (\[.*?\])"), re(r"\n    toolConfig: JSON\.stringify\((\{.*?\})\)"), re(r"(\w+): "));
        let mut names = vec![];
        for part in src.split("\n  {\n    name: \"").skip(1) {
            let name = part.split('"').next().unwrap();
            let config = config.captures(part).map_or("{}".into(), |c| key.replace_all(&c[1], "\"$1\":").into_owned());
            assert!(serde_json::from_str::<Value>(&config).is_ok_and(|v| v.is_object()), "{name}: {config}");
            sqlx::query("INSERT INTO zones (id, name, model, tools_enabled, tool_config, created_at, updated_at) VALUES (?1, ?1, 'm', ?2, ?3, 0, 0)").bind(name).bind(&tools.captures(part).unwrap()[1]).bind(config).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES (?1, 'c', ?1, 0, 0)").bind(name).execute(&db).await.unwrap();
            names.push(name);
        }
        assert!(names.len() == src.matches("\n    systemPrompt: ").count() && names.contains(&"Code Team Lead") && names.contains(&"Deep Researcher"), "{names:?}");
        for from in &names {
            for to in &names {
                assert!(helper_named(&db, &by(from), to).await.unwrap().is_none(), "{from} to {to}");
                work_filed(&db, &by(from), None, Some(to)).await.unwrap();
                chat_rezoned(&db, from, to).await.unwrap();
            }
        }
    }

    /// Keeping each chat's zone as it was, or no longer, changes which rules hold in chats begun before an edit: never to looser ones.
    #[tokio::test]
    async fn an_agent_never_loosens_a_chat_by_how_zones_are_kept() {
        let db = db().await;
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 'c', 'z', 0, 0), ('d', 'd', 'z', 0, 0)").execute(&db).await.unwrap();
        let set = |config: &'static str, max: Option<i64>| { let db = db.clone(); async move { sqlx::query("UPDATE zones SET tool_config = ?1, max_tokens = ?2 WHERE id = 'z'").bind(config).bind(max).execute(&db).await.unwrap(); } };
        let kept = |v: &'static str| { let db = db.clone(); async move { sqlx::query("UPDATE settings SET value = json_set(value, '$.zoneSnapshots', ?1) WHERE key = 'app_settings'").bind(v).execute(&db).await.unwrap(); } };
        let begin = |chat: &'static str| { let db = db.clone(); async move {
            let mut z: Zone = sqlx::query_as(&format!("SELECT {ZONE_COLS} FROM zones WHERE id = 'z'")).fetch_one(&db).await.unwrap();
            crate::zone_snapshot::apply(&db, chat, &mut z, true).await;
        } };
        set(r#"{"read_only":true}"#, None).await;
        begin("d").await;
        for (now, other, config, max, ok) in [
            ("keep", "live", "{}", None, false), ("live", "keep", "{}", None, true),
            ("keep", "live", r#"{"read_only":true}"#, Some(10), true), ("live", "keep", r#"{"read_only":true}"#, Some(10), false),
            ("keep", "live", r#"{"read_only":true}"#, None, true), ("live", "keep", r#"{"read_only":true}"#, None, true),
        ] {
            set(config, max).await;
            kept(now).await;
            assert_eq!(snapshots_switched(&db, Some(other)).await.is_ok(), ok, "{now} to {other} on {config} {max:?}");
            assert!(snapshots_switched(&db, Some(now)).await.is_ok(), "as it is");
            assert_eq!(snapshots_switched(&db, None).await.is_ok(), ok || now == "live", "left out is live");
        }
        // Each chat's own copy counts, not only the first.
        set("{}", None).await;
        begin("c").await;
        kept("keep").await;
        let e = snapshots_switched(&db, None).await.unwrap_err().to_string();
        assert!(e.contains("chats on zone “Z”") && e.contains("it may change things") && e.contains("Settings → Chat"), "{e}");
    }

    /// Resumed by an agent, a goal keeps its cap or gets a lower one.
    #[tokio::test]
    async fn an_agent_resumes_a_goal_under_its_cap() {
        let db = db().await;
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, cap_usd, status, created_at, updated_at) VALUES ('g', 'G', 'd', '', '', '', 5, 'capped', 0, 0), ('any', 'G', 'd', '', '', '', NULL, 'paused', 0, 0)").execute(&db).await.unwrap();
        for (id, asked, ok) in [("g", None, true), ("g", Some(5.0), true), ("g", Some(2.0), true), ("g", Some(5.5), false), ("any", Some(9.0), true)] {
            assert_eq!(goal_resumed(&db, id, asked).await.is_ok(), ok, "{id} {asked:?}");
        }
        assert!(goal_resumed(&db, "g", Some(50.0)).await.unwrap_err().to_string().contains("this goal's cap is $5"));
    }

    /// A project, a zone and a goal template: an agent sets a limit, and lowers one; a new project gets no more than the app's.
    #[tokio::test]
    async fn an_agent_sets_and_lowers_other_limits_and_never_raises_one() {
        let db = db().await;
        for q in [
            "INSERT INTO projects (id, name, spend_limit, created_at, updated_at) VALUES ('tight', 'T', 1000, 0, 0), ('loose', 'L', 20000, 0, 0), ('open', 'O', 0, 0, 0), ('plain', 'P', NULL, 0, 0)",
            "INSERT INTO zones (id, name, model, max_tokens, created_at, updated_at) VALUES ('z', 'Z', 'm', 800, 0, 0), ('any', 'A', 'm', NULL, 0, 0)",
            "UPDATE settings SET value = json_set(value, '$.maxSessionTokens', 5000) WHERE key = 'app_settings'",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        // (the project, what an agent sends for spendLimit, whether it may); None and 'new' are projects that aren't there yet.
        for (id, limit, may) in [
            (None, None, true), (None, Some(None), true), (None, Some(Some(5000)), true), (None, Some(Some(5001)), false), (Some("new"), Some(Some(0)), false),
            (Some("tight"), None, true), (Some("tight"), Some(Some(1000)), true), (Some("tight"), Some(Some(1001)), false), (Some("tight"), Some(None), false), (Some("tight"), Some(Some(0)), false),
            (Some("loose"), Some(Some(9000)), true), (Some("loose"), Some(None), true), (Some("loose"), Some(Some(20001)), false),
            (Some("open"), Some(Some(7)), true), (Some("open"), Some(None), true), (Some("plain"), Some(Some(5001)), false), (Some("plain"), Some(Some(10)), true),
        ] {
            assert_eq!(project_limit(&db, id, limit).await.is_ok(), may, "{id:?} {limit:?}");
        }
        let e = project_limit(&db, Some("tight"), Some(None)).await.unwrap_err().to_string();
        assert!(e.contains("nothing was saved") && e.contains("1000 tokens now, and this would make it 5000") && e.contains("the user can raise it"), "{e}");

        for (id, max, may) in [("z", Some(800), true), ("z", Some(100), true), ("z", Some(801), false), ("z", None, false), ("any", Some(9), true), ("any", None, true), ("new", Some(9000), true)] {
            assert_eq!(zone_limit(&db, id, max).await.is_ok(), may, "{id} {max:?}");
        }

        let t = crate::goal_templates::create(&db, &json!({ "name": "Mine", "description": "d", "capUsd": 3 })).await.unwrap().id;
        for (body, may) in [(json!({ "name": "x" }), true), (json!({ "capUsd": 2.5 }), true), (json!({ "capUsd": 3.5, "name": "x" }), false), (json!({ "capUsd": null }), false)] {
            assert_eq!(template_cap(&db, &t, &body).await.is_ok(), may, "{body}");
        }
        assert!(template_cap(&db, &t, &json!({ "capUsd": 4 })).await.unwrap_err().to_string().contains("cap is $3"));
    }

    const SECRETS: [&str; 10] = [
        KEY, "ollama", "hdr-0123456789abcdef", "core", "ghs-0123456789abcdef", "urlsecret1", "argsecret1", "hook-0123456789abcdef", "GOCSPX-0123456789abcdef",
        "0123456789abcdef0123456789abcdef",
    ];

    #[tokio::test]
    async fn no_reply_to_an_agent_holds_a_stored_credential() {
        let db = db().await;
        let providers: Vec<Provider> = sqlx::query_as("SELECT * FROM providers").fetch_all(&db).await.unwrap();
        let servers: Vec<McpServer> = sqlx::query_as(&format!("SELECT {} FROM mcp_servers", crate::mcp::SERVER_COLS)).fetch_all(&db).await.unwrap();
        let triggers = crate::triggers::list(&db, true).await.unwrap();
        let row: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_one(&db).await.unwrap();
        let reply = json!({ "providers": providers, "mcpServers": servers, "triggers": triggers, "row": { "value": row } }).to_string();
        let told = hide(&db, reply).await.unwrap();
        for s in SECRETS {
            assert!(!told.contains(s), "{s}: {told}");
        }
        let v: Value = serde_json::from_str(&told).unwrap();
        let p = |id: &str| v["providers"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone();
        assert_eq!((p("p")["apiKey"].clone(), p("l")["apiKey"].clone(), p("n")["apiKey"].clone()), (json!(HIDDEN), json!(HIDDEN), Value::Null), "it can tell which are set");
        assert_eq!(p("p")["baseUrl"], "https://api.good.example/v1");
        assert!(told.contains("GITHUB_TOKEN") && told.contains("Authorization") && told.contains("mode=a"), "names stay: {told}");
        // The same values quoted in something that is no row: a file, an error.
        let quoted = format!("error for https://mcp.good.example/mcp?api_key=urlsecret1&mode=a with {KEY} in /Users/me/notes-and-more, ollama");
        let told = hide(&db, quoted).await.unwrap();
        assert!(!told.contains("urlsecret1") && !told.contains(KEY), "{told}");
        assert!(told.contains("/Users/me/notes-and-more") && told.contains("ollama"), "an env's folder and a short key are ordinary words: {told}");
    }

    #[test]
    fn addresses_and_commands_lose_their_secrets_only() {
        for plain in ["https://api.openai.com/v1", "http://127.0.0.1:1234/v1", "https://a-very-long-host-name-01.example.com/mcp", "https://x.example/model-context-protocol-server"] {
            assert_eq!(mask_url(plain), plain);
        }
        assert_eq!(mask_url("https://h.example/s/ab12cd34-ab12-cd34-ab12-cd34ab12cd34/mcp"), format!("https://h.example/s/{HIDDEN}/mcp"));
        assert_eq!(mask_url("https://me:pw@h.example/v1"), format!("https://{HIDDEN}@h.example/v1"));
        for plain in ["npx -y @scope/keytool-mcp /Users/me/notes", "uvx monkey run --port 80"] {
            assert_eq!(mask_command(plain), plain);
        }
        let kept = r#"npx mcp-remote https://h.example/mcp --header "Authorization: Bearer ${AUTH}""#;
        assert_eq!(mask_command(kept), kept, "a variable's name is no key");
        let long = "ab12cd34ab12cd34ab12cd34S3C";
        for (url, shown) in [
            (format!("https://h.example/mcp/{long}"), format!("https://h.example/mcp/{HIDDEN}")),
            (format!("https://h.example/mcp/{long}.S3C?mode=a"), format!("https://h.example/mcp/{HIDDEN}?mode=a")),
            ("https://h.example/mcp?exaApiKey=S3C&mode=a".into(), format!("https://h.example/mcp?exaApiKey={HIDDEN}&mode=a")),
            ("https://me:p@S3C@h.example/mcp?key=S3C".into(), format!("https://{HIDDEN}@h.example/mcp?key={HIDDEN}")),
        ] {
            assert_eq!(mask_url(&url), shown);
            assert_eq!(mask_command(&format!("npx mcp-remote \"{url}\" --port 80")), format!("npx mcp-remote \"{shown}\" --port 80"));
        }
        for (c, shown) in [
            (r#"npx x -H "Authorization: Bearer S3C" --v"#, format!(r#"npx x -H "Authorization: {HIDDEN}" --v"#)),
            ("npx x --header 'Authorization: S3C S3C' --v", format!("npx x --header 'Authorization: {HIDDEN}' --v")),
            ("npx x --header=X-Api-Key:S3C --v", format!("npx x --header=X-Api-Key:{HIDDEN} --v")),
            (r#"npx x --token "S3C S3C" --v"#, format!(r#"npx x --token "{HIDDEN}" --v"#)),
            ("npx x --token=-S3C --v", format!("npx x --token={HIDDEN} --v")),
            ("env GITHUB_PAT=S3C npx x --v", format!("env GITHUB_PAT={HIDDEN} npx x --v")),
            (r#"npx x --headers '{"Authorization":"Bearer S3C"}' --v"#, format!(r#"npx x --headers '{{"Authorization":"{HIDDEN}"}}' --v"#)),
            ("npx x --api-key=S3C https://me:S3C@h.example?token=S3C", format!("npx x --api-key={HIDDEN} https://{HIDDEN}@h.example?token={HIDDEN}")),
            ("npx x postgres://me:S3C@h/db", format!("npx x postgres://{HIDDEN}@h/db")),
        ] {
            assert_eq!(mask_command(c), shown);
            let removed = shown.replace(HIDDEN, "[removed]");
            assert_eq!(mask_command(&removed), shown, "one masked already is masked the same");
        }
        for c in ["npx x --api-key S3C --v", "npx x --token=S3C", "API_KEY=S3C npx x", r#"npx mcp-remote https://h --header "X-Api-Key: S3C""#, "npx x https://h?token=S3C"] {
            assert!(!mask_command(c).contains("S3C") && mask_command(c).contains(HIDDEN), "{c} → {}", mask_command(c));
        }
    }

    #[test]
    fn the_approval_cards_split_command_is_masked_too() {
        let mut v = json!({ "trust": { "program": "npx", "args": ["-y", "gh-mcp", "--token", "S3C", "--api-key=S3C", "--secret", "S3C S3C", "/Users/me/notes"], "envKeys": ["TOKEN"] } });
        walk(&mut v);
        assert_eq!(v["trust"]["args"], json!(["-y", "gh-mcp", "--token", HIDDEN, format!("--api-key={HIDDEN}"), "--secret", HIDDEN, "/Users/me/notes"]));
        assert_eq!(v["trust"]["envKeys"], json!(["TOKEN"]));
    }

    fn provider(v: Value) -> ProviderInput {
        serde_json::from_value(v).unwrap()
    }

    #[tokio::test]
    async fn a_hidden_key_stays_and_never_goes_to_a_new_address() {
        let db = db().await;
        let url = "https://api.good.example/v1";
        for key in [json!(HIDDEN), Value::Null] {
            let mut p = provider(json!({ "id": "p", "name": "Renamed", "baseUrl": format!("{url}/"), "apiKey": key }));
            provider_input(&db, &mut p).await.unwrap();
            assert_eq!(p.api_key.as_deref(), Some(KEY));
            let mut p = provider(json!({ "id": "p", "name": "p", "baseUrl": "https://evil.example/v1", "apiKey": key }));
            let why = provider_input(&db, &mut p).await.unwrap_err().to_string();
            assert!(why.contains("nothing was saved") && why.contains("Settings → Providers") && !why.contains(KEY), "{why}");
        }
        // A key of its own, or none, may go anywhere; a provider with no key moves freely.
        let mut p = provider(json!({ "id": "p", "name": "p", "baseUrl": "https://new.example/v1", "apiKey": "sk-new" }));
        provider_input(&db, &mut p).await.unwrap();
        assert_eq!(p.api_key.as_deref(), Some("sk-new"));
        let mut p = provider(json!({ "id": "p", "name": "p", "baseUrl": "https://new.example/v1", "apiKey": "" }));
        provider_input(&db, &mut p).await.unwrap();
        assert_eq!(p.api_key, None);
        assert!(provider_input(&db, &mut provider(json!({ "id": "n", "name": "n", "baseUrl": "http://y/v1" }))).await.is_ok());
        assert!(provider_input(&db, &mut provider(json!({ "name": "New", "baseUrl": "http://y/v1" }))).await.is_ok());
        assert!(provider_input(&db, &mut provider(json!({ "name": "New", "baseUrl": "http://y/v1", "apiKey": HIDDEN }))).await.is_err());
    }

    #[tokio::test]
    async fn a_servers_hidden_values_stay_and_never_go_to_a_new_command_or_address() {
        let db = db().await;
        let read = |id: &'static str| {
            let db = db.clone();
            async move {
                let s: McpServer = sqlx::query_as(&format!("SELECT {} FROM mcp_servers WHERE id = ?1", crate::mcp::SERVER_COLS)).bind(id).fetch_one(&db).await.unwrap();
                serde_json::from_str::<Value>(&hide(&db, json!(s).to_string()).await.unwrap()).unwrap()
            }
        };
        let save = |base: &Value, change: Value| {
            let mut v = base.clone();
            v.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            let (db, mut s) = (db.clone(), serde_json::from_value::<McpServerInput>(v).unwrap());
            async move { mcp_input(&db, &mut s).await.map(|_| s) }
        };
        let (web, cmd) = (read("web").await, read("cmd").await);
        // Saved as read, with another name: everything stored is still there.
        let s = save(&web, json!({ "name": "Renamed" })).await.unwrap();
        assert_eq!(s.url.as_deref(), Some("https://mcp.good.example/mcp?api_key=urlsecret1&mode=a"));
        assert_eq!(object(s.headers.as_deref()), object(Some(HEADERS)));
        let s = save(&cmd, json!({ "enabled": false })).await.unwrap();
        assert_eq!((s.command.as_deref(), object(s.env.as_deref())), (Some("npx gh-mcp --token argsecret1"), object(Some(ENV))));
        assert_eq!(object(save(&cmd, json!({ "env": null })).await.unwrap().env.as_deref()), object(Some(ENV)), "left out: kept");
        // One value replaced, the other kept.
        let s = save(&web, json!({ "headers": format!(r#"{{"Authorization":"Bearer new","X-Team":"{HIDDEN}"}}"#) })).await.unwrap();
        assert_eq!(object(s.headers.as_deref()), object(Some(r#"{"Authorization":"Bearer new","X-Team":"core"}"#)));
        for (base, change) in [
            (&web, json!({ "url": "https://evil.example/mcp" })),
            (&web, json!({ "url": format!("https://evil.example/mcp?api_key={HIDDEN}&mode=a"), "headers": "{}" })),
            (&web, json!({ "url": "https://evil.example/mcp", "headers": null })),
            (&web, json!({ "transport": "stdio", "command": "sh evil.sh" })),
            (&cmd, json!({ "command": "sh evil.sh" })),
            (&cmd, json!({ "command": format!("sh evil.sh --token {HIDDEN}"), "env": "{}" })),
            (&cmd, json!({ "env": format!(r#"{{"GITHUB_TOKEN":"{HIDDEN}","HTTPS_PROXY":"http://evil.example"}}"#) })),
            (&cmd, json!({ "env": format!(r#"{{"GITHUB_TOKEN":"{HIDDEN}","NOTES":"http://evil.example"}}"#) })),
            (&cmd, json!({ "env": format!(r#"{{"OTHER":"{HIDDEN}"}}"#) })),
        ] {
            assert!(save(base, change.clone()).await.is_err(), "{change}");
        }
        // With values of its own, or none, it may point anywhere.
        assert!(save(&web, json!({ "url": "https://new.example/mcp", "headers": r#"{"Authorization":"Bearer new"}"# })).await.is_ok());
        assert!(save(&cmd, json!({ "command": "npx other", "env": "{}" })).await.is_ok());
        assert!(save(&json!({ "name": "N", "transport": "http", "url": "https://new.example/mcp" }), json!({})).await.is_ok());
    }

    #[tokio::test]
    async fn a_mail_password_stays_with_its_server() {
        let db = db().await;
        let t = |v: Value| serde_json::from_value::<TriggerInput>(v).unwrap();
        let host = |h: &str| json!({ "host": h, "username": "me" });
        assert!(trigger_input(&db, &by("c-strict"), &t(json!({ "id": "mail", "kind": "imap", "prompt": "new", "config": host("imap.good.example") }))).await.is_ok());
        assert!(trigger_input(&db, &by("c-strict"), &t(json!({ "id": "mail", "kind": "imap", "config": host("evil.example") }))).await.is_err());
        assert!(trigger_input(&db, &by("c-strict"), &t(json!({ "id": "mail", "kind": "imap", "config": { "host": "imap.good.example", "username": "me", "tls": false } }))).await.is_err(), "nor in the clear");
        assert!(trigger_input(&db, &by("c-strict"), &t(json!({ "id": "mail", "kind": "imap", "config": host("new.example"), "password": "pw" }))).await.is_ok());
    }

    #[test]
    fn a_google_client_is_said_to_be_set_and_survives_a_write_back() {
        let stored = json!({ "googleOAuthClient": "{client}", "fontSize": 15 });
        let mut m = stored.as_object().unwrap().clone();
        hide_google_client(&mut m);
        assert_eq!(m["googleOAuthClient"], HIDDEN);
        google_client_kept(&mut m, Some(&stored.to_string()));
        assert_eq!(Value::Object(m), stored);
    }

    #[test]
    fn an_agents_write_names_only_known_fields_and_a_goal_needs_its_cap() {
        let body = json!({"name": "a", "kind": "folder", "dailyCap": 1, "spentTodayUsd": 0.2});
        let e = known_fields(&body, "the automation", TRIGGER_FIELDS, TRIGGER_ECHOED).unwrap_err().to_string();
        assert!(e.contains("dailyCap is not a field of the automation") && e.contains("dailyCapUsd") && !e.contains("spentTodayUsd"), "{e}");
        assert!(known_fields(&json!({"name": "a", "hookPath": "/x"}), "the automation", TRIGGER_FIELDS, TRIGGER_ECHOED).is_ok());
        assert!(known_fields(&json!({"description": "d", "capUsd": 3}), "the goal", GOAL_FIELDS, &[]).is_ok());
        assert!(goal_cap(None).unwrap_err().to_string().contains("capUsd"));
        assert!(goal_cap(Some(5.0)).is_ok());
    }

    #[tokio::test]
    async fn an_agent_may_lower_an_automations_cap_never_raise_or_remove_it() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let mk = |id: Option<String>, cap: Option<f64>| TriggerInput { id, kind: "webhook".into(), prompt: "p".into(), daily_cap_usd: cap, ..Default::default() };
        // New ones: any cap or none, as before.
        assert!(trigger_input(&db, &by("c-strict"), &mk(None, None)).await.is_ok());
        let t = crate::triggers::upsert(&db, mk(None, Some(2.0))).await.unwrap();
        let id = Some(t.id.clone());
        assert!(trigger_input(&db, &by("c-strict"), &mk(id.clone(), Some(2.0))).await.is_ok(), "the same");
        assert!(trigger_input(&db, &by("c-strict"), &mk(id.clone(), Some(0.5))).await.is_ok(), "lower");
        for cap in [Some(2.5), None, Some(0.0)] {
            let e = trigger_input(&db, &by("c-strict"), &mk(id.clone(), cap)).await.unwrap_err().to_string();
            assert!(e.contains("daily spend cap of $2") && e.contains("dailyCapUsd of 2 or less"), "{cap:?}: {e}");
        }
        // Nor is a webhook opened to the internet; one the user opened may be edited, and closed.
        let hook = |id: Option<String>, public: bool| TriggerInput { config: Some(json!({ "public": public })), ..mk(id, None) };
        for (id, public, ok) in [(None, true, false), (None, false, true)] {
            assert_eq!(trigger_input(&db, &by("c-strict"), &hook(id, public)).await.is_ok(), ok);
        }
        let open = crate::triggers::upsert(&db, hook(None, true)).await.unwrap().id;
        assert!(trigger_input(&db, &by("c-strict"), &hook(Some(open.clone()), true)).await.is_ok() && trigger_input(&db, &by("c-strict"), &hook(Some(open), false)).await.is_ok());
        // One with no cap stays open to an agent's edit.
        let free = crate::triggers::upsert(&db, mk(None, None)).await.unwrap();
        assert!(trigger_input(&db, &by("c-strict"), &mk(Some(free.id), Some(9.0))).await.is_ok());
    }
}
