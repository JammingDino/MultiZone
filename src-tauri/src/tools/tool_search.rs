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

/// Whether the MCP tools go behind `tool_search`: always, or in auto when their
/// definitions pass min(5% of the window, 8k tokens). shortcut: the window is
/// the model-name table (the provider lookup is async and networked); an
/// unknown model counts as 160k+, i.e. the 8k ceiling.
pub fn should_defer(mode: Mode, mcp: &[Tool], model: &str) -> bool {
    match mode {
        Mode::Off => false,
        Mode::Always => !mcp.is_empty(),
        Mode::Auto => {
            let window = crate::llm::context_window::heuristic(model).unwrap_or(200_000);
            tokens(mcp) > THRESHOLD_TOKENS.min(window / 20)
        }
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

/// `select:` names, else the best matches: a word scores 3 in the name, 2 in the
/// server's name, 1 in the description; `+word` must be in the name.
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
    let mut scored: Vec<(i32, &Tool)> = held
        .iter()
        .filter_map(|t| {
            let name = crate::mcp::parse_qualified(&t.function.name).map(|(s, n)| (s, words(&n))).unwrap_or_default();
            let server = servers.get(&name.0).map(|s| words(s)).unwrap_or_default();
            let desc = words(&t.function.description);
            if !need.iter().all(|w| name.1.contains(w)) {
                return None;
            }
            let score: i32 = need.iter().chain(&any).map(|w| if name.1.contains(w) { 3 } else if server.contains(w) { 2 } else if desc.contains(w) { 1 } else { 0 }).sum();
            (score > 0).then_some((score, t))
        })
        .collect();
    scored.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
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
        assert!(!should_defer(Mode::Auto, &small, "gpt-5"));
        assert!(should_defer(Mode::Auto, &big, "gpt-5"));
        assert!(should_defer(Mode::Always, &small, "gpt-5"));
        assert!(!should_defer(Mode::Off, &big, "gpt-5"));
        assert!(!should_defer(Mode::Always, &[], "gpt-5"));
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
