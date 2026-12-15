//! Tool search for MCP tools (idea 5 of docs/research/tool-descriptions-harnesses.md).
//! A zone with many MCP tools would send every description each request. Past a
//! threshold the request carries one `tool_search` function whose description
//! lists the tool names by server; the model looks tools up by words or
//! `select:a,b`, gets the full definitions, and those tools are offered from the
//! next step on, for the rest of the chat (stored in `chats.loaded_tools`, next
//! to the `load_tools` groups).
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::BTreeMap;

pub const NAME: &str = "tool_search";
/// Search results are capped: a loose query must not load the whole catalogue.
const MAX_RESULTS: usize = 8;
/// Absolute ceiling of the threshold, in tokens.
const THRESHOLD_TOKENS: i64 = 8_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Off,
    Auto,
    Always,
}

/// The zone's `mcp_tool_search` ("off" | "auto" | "always"); no key means auto.
pub fn mode(tool_config: &str) -> Mode {
    match serde_json::from_str::<Value>(tool_config).ok().as_ref().and_then(|c| c["mcp_tool_search"].as_str()) {
        Some("off") => Mode::Off,
        Some("always") => Mode::Always,
        _ => Mode::Auto,
    }
}

/// Rough size of these definitions as sent (4 chars a token, as everywhere else).
pub fn tokens(tools: &[Tool]) -> i64 {
    crate::commands::usage::estimate_tokens(serde_json::to_string(tools).map(|s| s.chars().count()).unwrap_or(0) as i64)
}

/// Below this many tokens the threshold (5% of the window) is passed only by a window under 8k: not worth asking for it.
pub const FLOOR_TOKENS: i64 = 400;

/// Whether the MCP tools go behind `tool_search`: always, or in auto when their
/// definitions pass min(5% of the window, 8k tokens). `window` is the model's
/// context from the provider lookup; unknown counts as 160k+, i.e. the 8k ceiling.
pub fn should_defer(mode: Mode, mcp: &[Tool], window: Option<i64>) -> bool {
    match mode {
        Mode::Off => false,
        Mode::Always => !mcp.is_empty(),
        Mode::Auto => tokens(mcp) > THRESHOLD_TOKENS.min(window.unwrap_or(200_000) / 20),
    }
}

/// Server display names by short id.
async fn server_names(db: &SqlitePool) -> BTreeMap<String, String> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM mcp_servers").fetch_all(db).await.unwrap_or_default();
    rows.into_iter().map(|(id, name)| (crate::mcp::short_id(&id), name)).collect()
}

/// `tool_search` with the held-back tool names grouped by server. Its text
/// depends only on the zone's tools, never on what is loaded (cache prefix).
pub async fn definition(db: &SqlitePool, held: &[Tool]) -> Tool {
    let names = server_names(db).await;
    let mut by_server: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for t in held {
        let short = crate::mcp::parse_qualified(&t.function.name).map(|(s, _)| s).unwrap_or_default();
        by_server.entry(short).or_default().push(&t.function.name);
    }
    let list: String = by_server
        .iter()
        .map(|(short, tools)| format!("\n{}: {}", names.get(short).map(String::as_str).unwrap_or(short), tools.join(", ")))
        .collect();
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: NAME.into(),
            description: format!(
                "MCP tools whose descriptions are held back, by server. Look up the ones the task needs: `query` is words about what you want to do (+word requires it in the name) or `select:name1,name2` for exact names. The result has their full definitions, and they can be called from your next step on, for the rest of this chat.{list}"
            ),
            parameters: json!({
                "type": "object",
                "properties": { "query": { "type": "string", "description": "words, or select:name1,name2" } },
                "required": ["query"]
            }),
        },
    }
}

/// The zone's MCP tools (what `tool_search` can find).
pub async fn held(db: &SqlitePool, zone_id: Option<&str>) -> Vec<Tool> {
    let Some(zid) = zone_id else { return Vec::new() };
    let ids: Vec<String> = sqlx::query_scalar::<_, String>("SELECT tools_enabled FROM zones WHERE id = ?1")
        .bind(zid)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    crate::mcp::tool_defs_for_ids(db, &ids).await
}

/// The MCP tools this chat has loaded, in load order.
pub async fn loaded(db: &SqlitePool, chat_id: &str) -> Vec<String> {
    super::load_tools::loaded(db, chat_id).await.into_iter().filter(|g| crate::mcp::is_mcp_tool(g)).collect()
}

async fn load(db: &SqlitePool, chat_id: &str, names: &[String]) {
    let mut all = super::load_tools::loaded(db, chat_id).await;
    let before = all.len();
    for n in names {
        if !all.contains(n) {
            all.push(n.clone());
        }
    }
    if all.len() != before {
        let _ = sqlx::query("UPDATE chats SET loaded_tools = ?1 WHERE id = ?2")
            .bind(serde_json::to_string(&all).unwrap_or_default())
            .bind(chat_id)
            .execute(db)
            .await;
    }
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// `select:` names, else the best matches. Per query word: 3 for a word of the tool's name (5 for its
/// first, the verb), 2 in the server's name, 1 in the description, times an IDF over the held tools so
/// that words most of them share ("get", "list") count less. `+word` must be in the name.
fn find<'a>(query: &str, held: &'a [Tool], servers: &BTreeMap<String, String>) -> Vec<&'a Tool> {
    if let Some(list) = query.trim().strip_prefix("select:") {
        let want: Vec<&str> = list.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        return want.iter().filter_map(|w| held.iter().find(|t| t.function.name == *w || t.function.name.ends_with(&format!("__{w}")))).collect();
    }
    let (mut need, mut any) = (Vec::new(), Vec::new());
    for w in query.split_whitespace() {
        match w.strip_prefix('+') {
            Some(r) => need.extend(words(r)),
            None => any.extend(words(w)),
        }
    }
    // (name words, server words, description words) of each tool.
    let docs: Vec<_> = held
        .iter()
        .map(|t| {
            let name = crate::mcp::parse_qualified(&t.function.name).map(|(s, n)| (s, words(&n))).unwrap_or_default();
            let server = servers.get(&name.0).map(|s| words(s)).unwrap_or_default();
            (name.1, server, words(&t.function.description))
        })
        .collect();
    let n = docs.len() as f64;
    let idf = |w: &String| {
        let df = docs.iter().filter(|(a, b, c)| a.contains(w) || b.contains(w) || c.contains(w)).count() as f64;
        (1.0 + (n - df + 0.5) / (df + 0.5)).ln()
    };
    let mut scored: Vec<(f64, &Tool)> = held
        .iter()
        .zip(&docs)
        .filter_map(|(t, (name, server, desc))| {
            if !need.iter().all(|w| name.contains(w)) {
                return None;
            }
            let score: f64 = need
                .iter()
                .chain(&any)
                .map(|w| {
                    let weight = if name.first() == Some(w) { 5.0 } else if name.contains(w) { 3.0 } else if server.contains(w) { 2.0 } else if desc.contains(w) { 1.0 } else { 0.0 };
                    weight * idf(w)
                })
                .sum();
            (score > 0.0).then_some((score, t))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(MAX_RESULTS).map(|(_, t)| t).collect()
}

fn full(t: &Tool) -> Value {
    json!({ "name": t.function.name, "description": t.function.description, "parameters": t.function.parameters })
}

/// The `tool_search` call: finds, loads and returns the definitions.
pub async fn run(args: &Value, db: &SqlitePool, chat_id: &str, held: &[Tool]) -> String {
    let query = args["query"].as_str().unwrap_or("").trim();
    if query.is_empty() {
        return json!({ "error": "`query` is empty: send words about what you need, or select:name1,name2." }).to_string();
    }
    let found = find(query, held, &server_names(db).await);
    if found.is_empty() {
        return json!({ "error": format!("No tool matches `{query}`. Try other words, or select: with a name from the list.") }).to_string();
    }
    load(db, chat_id, &found.iter().map(|t| t.function.name.clone()).collect::<Vec<_>>()).await;
    json!({ "tools": found.iter().map(|t| full(t)).collect::<Vec<_>>(), "note": "Loaded: call them from your next step." }).to_string()
}

/// A call to a held-back tool. `None`: the arguments are valid, it is loaded and
/// the call runs now. `Some(result)`: it is loaded too, but the call is answered
/// with the schema (named problem first) and the model calls again.
pub async fn on_call(db: &SqlitePool, chat_id: &str, name: &str, arguments: &str, held: &[Tool]) -> Option<String> {
    let t = held.iter().find(|t| t.function.name == name)?;
    load(db, chat_id, &[name.to_string()]).await;
    match crate::llm::repair::repair(name, arguments, std::slice::from_ref(t)) {
        crate::llm::repair::Outcome::Unchanged => None,
        out => {
            let why = match out {
                crate::llm::repair::Outcome::Invalid(m) => m,
                _ => "The arguments needed fixing.".to_string(),
            };
            Some(json!({ "error": format!("`{name}` was held back and is loaded now, but this call was not run. {why} Call it again."), "error_kind": "loaded", "tool": full(t) }).to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(server: &str, name: &str, desc: &str, req: &[&str]) -> Tool {
        let props: serde_json::Map<String, Value> = req.iter().map(|k| (k.to_string(), json!({"type": "string"}))).collect();
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: format!("mcp__{server}__{name}"),
                description: desc.into(),
                parameters: json!({"type": "object", "properties": props, "required": req}),
            },
        }
    }

    #[test]
    fn mode_and_threshold() {
        assert_eq!(mode("{}"), Mode::Auto);
        assert_eq!(mode(r#"{"mcp_tool_search":"off"}"#), Mode::Off);
        assert_eq!(mode(r#"{"mcp_tool_search":"always"}"#), Mode::Always);
        let small = vec![tool("aaaaaaaa", "echo", "Echo.", &["text"])];
        let big: Vec<Tool> = (0..80).map(|i| tool("aaaaaaaa", &format!("t{i}"), &"does a thing with many words ".repeat(20), &["a", "b"])).collect();
        assert!(!should_defer(Mode::Auto, &small, Some(200_000)));
        assert!(should_defer(Mode::Auto, &big, Some(200_000)));
        assert!(should_defer(Mode::Always, &small, Some(200_000)));
        assert!(!should_defer(Mode::Off, &big, Some(200_000)));
        assert!(!should_defer(Mode::Always, &[], Some(200_000)));
    }

    #[test]
    fn search_by_words_name_requirement_and_select() {
        let held = vec![
            tool("aaaaaaaa", "create_issue", "Open a new issue in a repository", &["title"]),
            tool("aaaaaaaa", "list_issues", "List issues", &[]),
            tool("bbbbbbbb", "send_email", "Send an email message", &["to"]),
        ];
        let servers = BTreeMap::from([("aaaaaaaa".to_string(), "GitHub".to_string())]);
        let names = |q: &str| find(q, &held, &servers).iter().map(|t| t.function.name.clone()).collect::<Vec<_>>();
        assert_eq!(names("open issue")[0], "mcp__aaaaaaaa__create_issue");
        assert_eq!(names("+email message"), ["mcp__bbbbbbbb__send_email"]);
        assert_eq!(names("github").len(), 2);
        assert_eq!(names("select:send_email,mcp__aaaaaaaa__list_issues").len(), 2);
        assert!(names("zebra").is_empty());
    }

    /// 122 tools on 5 servers, as the mock MCP server of the w2ts check made them (noun x verb, realistic descriptions).
    fn fixture() -> (Vec<Tool>, BTreeMap<String, String>) {
        let doms: [(&str, usize, &[&str], &[&str]); 5] = [
            ("github", 30, &["issue", "pull request", "branch", "release", "workflow run", "repository", "commit", "label", "milestone", "review comment", "gist", "deployment"], &["create", "get", "list", "update", "close", "search", "delete"]),
            ("calendar", 30, &["event", "calendar", "attendee", "reminder", "meeting room", "availability slot", "recurring series", "invitation"], &["create", "get", "list", "update", "cancel", "search", "export"]),
            ("database", 24, &["table", "row", "index", "schema", "query plan", "migration", "view", "backup", "connection pool"], &["describe", "list", "insert", "update", "delete", "run", "explain"]),
            ("crm", 24, &["contact", "company", "deal", "note", "task", "pipeline stage", "invoice", "email thread"], &["create", "get", "list", "update", "merge", "search", "archive"]),
            ("storage", 14, &["bucket", "object", "folder", "share link", "version", "access policy", "upload session"], &["create", "get", "list", "copy", "delete", "search", "sign"]),
        ];
        let (mut tools, mut servers) = (Vec::new(), BTreeMap::new());
        for (i, (d, count, nouns, verbs)) in doms.iter().enumerate() {
            let short = format!("{:08}", i);
            servers.insert(short.clone(), d.to_string());
            for (n, v) in nouns.iter().flat_map(|n| verbs.iter().map(move |v| (n, v))).take(*count) {
                let desc = format!("{} a {n} in {d}. Acts on a single {n} and returns the updated record as JSON. Use this when the user asks to {v} {n}s, and prefer a more specific tool when one exists. Requires the {d} credentials configured on the server.", v.to_uppercase().chars().next().unwrap().to_string() + &v[1..]);
                tools.push(tool(&short, &format!("{v}_{}", n.replace(' ', "_")), &desc, &["id"]));
            }
        }
        (tools, servers)
    }

    #[test]
    fn ranking_on_a_realistic_catalogue() {
        let (held, servers) = fixture();
        assert_eq!(held.len(), 122);
        let top = |q: &str, k: usize| find(q, &held, &servers).iter().take(k).map(|t| t.function.name.rsplit("__").next().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(top("describe table customers", 1), ["describe_table"]);
        assert_eq!(top("create issue", 1), ["create_issue"]);
        assert!(top("cancel meeting", 3).contains(&"cancel_event".to_string()), "{:?}", top("cancel meeting", 3));
    }

    #[tokio::test]
    async fn a_call_to_a_held_tool_loads_it_and_runs_only_when_valid() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1','t',0,0)").execute(&pool).await.unwrap();
        let held = vec![tool("aaaaaaaa", "create_issue", "Open a new issue", &["title"])];
        let name = "mcp__aaaaaaaa__create_issue";
        let bad = on_call(&pool, "c1", name, "{}", &held).await.unwrap();
        assert!(bad.contains("title") && bad.contains("\"parameters\""));
        assert_eq!(loaded(&pool, "c1").await, [name]);
        assert!(on_call(&pool, "c1", name, r#"{"title":"x"}"#, &held).await.is_none());
        assert_eq!(loaded(&pool, "c1").await.len(), 1, "loaded once");
        let out: Value = serde_json::from_str(&run(&json!({"query": "select:create_issue"}), &pool, "c1", &held).await).unwrap();
        assert_eq!(out["tools"][0]["name"], name);
    }
}
