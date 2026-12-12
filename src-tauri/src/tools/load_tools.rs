//! Tools on demand (docs/TOOLS_ON_DEMAND.md). The heavy, rarely used tool
//! groups go out as one index line each inside the `load_tools` function; the
//! model loads a group by name and its full schemas are added from the next step
//! on, for the rest of the chat.
use super::ToolId;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub const NAME: &str = "load_tools";

/// The index line for a group sent on demand; `None` for the core, sent in full.
/// Picked by size and by how rarely a turn needs them (the sizes are in
/// `toolset_is_concise`'s report).
pub fn summary(id: ToolId) -> Option<&'static str> {
    Some(match id {
        ToolId::RenderGraph => "charts, function plots and diagrams shown inline",
        ToolId::Terminal => "terminals that keep running between calls (servers, REPLs)",
        ToolId::Browser => "your own web browser: open pages, click, type, screenshot",
        ToolId::Boards => "read and draw on the user's drawing boards",
        ToolId::AppControl => "read and change MultiZone itself (zones, settings, providers)",
        ToolId::Schedule => "run a prompt later or on a repeating schedule",
        ToolId::Google => "search Gmail, read mail, list Calendar events; draft an email (you approve)",
        ToolId::GitHub => "comment on or label a GitHub issue (the user approves each)",
        ToolId::SmartCrawl => "crawl several pages of one site",
        _ => return None,
    })
}

/// Whether this zone gets the index rather than every schema: its tool_config
/// `tools_on_demand` when set, else the app setting `toolsOnDemand`.
pub fn on_demand(tool_config: &str, app_default: bool) -> bool {
    serde_json::from_str::<Value>(tool_config).ok().and_then(|c| c["tools_on_demand"].as_bool()).unwrap_or(app_default)
}

/// `load_tools` for the groups this zone holds back. The text depends only on
/// the zone's groups, never on what is loaded, so loading appends tools and
/// leaves every byte before them unchanged (prompt caches keep their prefix).
pub fn definition(groups: &[ToolId]) -> Tool {
    let index: String = groups.iter().filter_map(|g| summary(*g).map(|s| format!("\n- {}: {s}", g.as_str()))).collect();
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: NAME.into(),
            description: format!("Adds a tool group's functions from your next step on, for the rest of this chat. Load one only when the task needs it. Groups:{index}"),
            parameters: json!({
                "type": "object",
                "properties": { "group": { "type": "string", "enum": groups.iter().map(|g| g.as_str()).collect::<Vec<_>>() } },
                "required": ["group"]
            }),
        },
    }
}

/// The groups this chat has loaded, in load order.
pub async fn loaded(db: &SqlitePool, chat_id: &str) -> Vec<String> {
    sqlx::query_scalar::<_, Option<String>>("SELECT loaded_tools FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub async fn run(args: &Value, db: &SqlitePool, chat_id: &str, zone_id: Option<&str>) -> String {
    let name = args["group"].as_str().unwrap_or("").trim();
    let Some(id) = ToolId::from_str(name).filter(|id| summary(*id).is_some()) else {
        let groups: Vec<&str> = super::ALL_TOOL_IDS.iter().filter(|g| summary(**g).is_some()).map(|g| g.as_str()).collect();
        return json!({ "error": format!("`{name}` is not a tool group to load. Groups: {}", groups.join(", ")) }).to_string();
    };
    if let Some(zid) = zone_id {
        let enabled: Vec<String> = sqlx::query_scalar::<_, String>("SELECT tools_enabled FROM zones WHERE id = ?1")
            .bind(zid)
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if !enabled.iter().any(|e| ToolId::from_str(e) == Some(id)) {
            return json!({ "error": format!("This zone does not have the `{}` tools; the user can turn them on in the zone's settings.", id.as_str()) }).to_string();
        }
    }
    let mut groups = loaded(db, chat_id).await;
    if !groups.iter().any(|g| g == id.as_str()) {
        groups.push(id.as_str().to_string());
        if let Err(e) = sqlx::query("UPDATE chats SET loaded_tools = ?1 WHERE id = ?2")
            .bind(serde_json::to_string(&groups).unwrap_or_default())
            .bind(chat_id)
            .execute(db)
            .await
        {
            return json!({ "error": format!("Could not load `{}`: {e}", id.as_str()) }).to_string();
        }
    }
    let names: Vec<String> = id.definitions(&super::ToolContext::default()).into_iter().map(|t| t.function.name).collect();
    json!({ "loaded": id.as_str(), "functions": names, "note": "Call them from your next step." }).to_string()
}

/// Puts the loaded groups' functions after everything the turn added (plan mode,
/// ask_zone…), in load order, so a load appends to the request's tool list and
/// every tool before it stays byte-identical. Stable: nothing else moves.
pub fn move_loaded_last(tools: &mut [Tool], loaded: &[String]) {
    let ctx = super::ToolContext::default();
    let groups: Vec<Vec<String>> = loaded
        .iter()
        .filter_map(|g| ToolId::from_str(g))
        .map(|id| id.definitions(&ctx).into_iter().map(|t| t.function.name).collect())
        .collect();
    tools.sort_by_key(|t| groups.iter().position(|g| g.contains(&t.function.name)).map_or(0, |i| i + 1));
}

/// A call to a function of a group this step holds back (a skill or the model's
/// priors named it): the group is loaded and the model told to call again,
/// rather than refused as unknown. `step` is what the step offered.
pub async fn autoload(db: &SqlitePool, chat_id: &str, zone_id: Option<&str>, name: &str, step: &[Tool]) -> Option<String> {
    let offer = step.iter().find(|t| t.function.name == NAME)?;
    let groups = offer.function.parameters["properties"]["group"]["enum"].as_array()?;
    let id = groups.iter().filter_map(|g| g.as_str().and_then(ToolId::from_str)).find(|id| {
        id.definitions(&super::ToolContext::default()).iter().any(|t| t.function.name == name)
    })?;
    let out = run(&json!({ "group": id.as_str() }), db, chat_id, zone_id).await;
    if out.contains("\"error\"") {
        return Some(out);
    }
    Some(json!({
        "error": format!("`{name}` is in the `{}` tools, which were not loaded. They are now: call it again.", id.as_str()),
        "error_kind": "loaded",
    }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_has_one_line_per_group_and_a_zone_can_opt_out() {
        let d = definition(&[ToolId::Browser, ToolId::Schedule]);
        assert_eq!(d.function.description.matches("\n- ").count(), 2);
        assert!(d.function.description.contains("\n- browser: "));
        assert_eq!(d.function.parameters["properties"]["group"]["enum"], json!(["browser", "schedule"]));
        assert!(summary(ToolId::FileSystem).is_none(), "the file tools are core");
        assert!(on_demand("{}", true));
        assert!(!on_demand("{}", false));
        assert!(!on_demand(r#"{"tools_on_demand":false}"#, true));
        assert!(on_demand(r#"{"tools_on_demand":true}"#, false));
    }

    #[tokio::test]
    async fn loading_persists_per_chat_in_order_once() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1','t',0,0)").execute(&db).await.unwrap();
        assert!(loaded(&db, "c1").await.is_empty());
        let out = run(&json!({"group": "browser"}), &db, "c1", None).await;
        assert!(out.contains("browser_"), "{out}");
        run(&json!({"group": "schedule"}), &db, "c1", None).await;
        run(&json!({"group": "browser"}), &db, "c1", None).await;
        assert_eq!(loaded(&db, "c1").await, vec!["browser", "schedule"]);
        // The core and unknown names are refused, and nothing is stored for them.
        assert!(run(&json!({"group": "file_system"}), &db, "c1", None).await.contains("error"));
        assert!(run(&json!({"group": "nope"}), &db, "c1", None).await.contains("error"));
        assert_eq!(loaded(&db, "c1").await.len(), 2);
        // Calling a held-back function loads its group; one not held back is left alone.
        let step = vec![definition(&[ToolId::Boards, ToolId::Terminal])];
        let out = autoload(&db, "c1", None, "board_read", &step).await.unwrap();
        assert!(out.contains("call it again"), "{out}");
        assert_eq!(loaded(&db, "c1").await, vec!["browser", "schedule", "boards"]);
        assert!(autoload(&db, "c1", None, "browser_open", &step).await.is_none());
        assert!(autoload(&db, "c1", None, "board_read", &[]).await.is_none());
    }

    #[test]
    fn loaded_groups_move_after_the_turns_own_tools_in_load_order() {
        let t = |n: &str| Tool { tool_type: "function".into(), function: ToolFunction { name: n.into(), description: String::new(), parameters: json!({}) } };
        let mut tools = vec![t("read"), t("schedule_run"), t("load_tools"), t("browser_open"), t("enter_plan_mode")];
        move_loaded_last(&mut tools, &["schedule".into(), "browser".into()]);
        let names: Vec<_> = tools.iter().map(|t| t.function.name.as_str()).collect();
        assert_eq!(names, ["read", "load_tools", "enter_plan_mode", "schedule_run", "browser_open"]);
    }
}
