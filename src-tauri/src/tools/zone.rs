use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub const CHANGE: &str = "change_zone";

/// Tool definitions for discovering and switching the chat's active zone.
/// Both are exposed under the `switch_zone` tool id.
pub fn definitions() -> Vec<Tool> {
    vec![list_definition(), change_definition()]
}

fn list_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "list_zones".into(),
            description:
                "List the available zones (LLM configurations) you can switch this \
                 conversation to. Returns each zone's id, name and model. Call this \
                 before change_zone if you are unsure of the exact name."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {},
            }),
        },
    }
}

fn change_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: CHANGE.into(),
            description:
                "Switch the current conversation to a different zone (a different LLM \
                 configuration: model, system prompt, tools, etc.). The switch is \
                 permanent for this chat and takes effect immediately — subsequent steps \
                 in this same turn run under the new zone. Use this when the user's request \
                 is better handled by another zone; one with looser rules asks the user first. If the requested zone cannot be found, \
                 the call returns an error and the conversation simply continues on the \
                 current zone."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "zone": {
                        "type": "string",
                        "description": "The zone to switch to — its name (case-insensitive) or its id. Call list_zones first if unsure."
                    }
                },
                "required": ["zone"]
            }),
        },
    }
}

/// Return all zones as a compact JSON array the model can read back.
pub async fn list_zones(db: &SqlitePool) -> AppResult<String> {
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, name, model FROM zones WHERE chat_id IS NULL ORDER BY name")
            .fetch_all(db)
            .await?;
    let zones: Vec<Value> = rows
        .into_iter()
        .map(|(id, name, model)| json!({ "id": id, "name": name, "model": model }))
        .collect();
    Ok(json!({ "zones": zones }).to_string())
}

/// Resolve `zone` (by id or case-insensitive name) and set it as the chat's
/// primary zone. Returns a small JSON status the model (and the step UI) reads.
pub async fn change_zone(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let query = args
        .get("zone")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if query.is_empty() {
        return Ok(json!({ "error": "change_zone requires a non-empty 'zone'" }).to_string());
    }

    // Try id first, then exact case-insensitive name.
    let matches: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, name FROM zones WHERE id = ?1 OR (chat_id IS NULL AND lower(name) = lower(?1))",
    )
    .bind(&query)
    .fetch_all(db)
    .await?;

    let (zone_id, zone_name) = match matches.as_slice() {
        [] => {
            return Ok(json!({
                "error": format!("no zone matching '{query}'. Call list_zones to see available zones."),
            })
            .to_string());
        }
        [one] => one.clone(),
        _many => {
            return Ok(json!({
                "error": format!("multiple zones match '{query}'; specify the exact id instead."),
            })
            .to_string());
        }
    };

    // The turn loop asked the user where the zone is freer (`subchat::freer_helper`); without their yes it is held to the chat's rules.
    if !super::take_approval(chat_id, CHANGE, &json!(zone_id)) {
        if let Err(e) = crate::api::credentials::chat_rezoned(db, chat_id, &zone_id).await {
            return Ok(json!({ "error": e.to_string() }).to_string());
        }
    }
    crate::commands::chats::set_zone(db, chat_id, Some(&zone_id)).await?;

    Ok(json!({
        "status": "ok",
        "switched_to": { "id": zone_id, "name": zone_name },
        "note": "This chat is now using the new zone; continue with it."
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chat goes by itself to a zone as strict as its own; to a freer one, or one the user has write more, only with their yes to that zone.
    #[tokio::test]
    async fn a_chat_switches_to_a_freer_zone_only_with_a_yes() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query(r#"INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('a', 'Plain', 'm', '{}', 0, 0), ('b', 'Other', 'm', '{}', 0, 0), ('k', 'Keys', 'm', '{"secrets":["DEPLOY"]}', 0, 0)"#).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('sw', 'c', 'a', 0, 0)").execute(&db).await.unwrap();
        let to = |zone: &'static str| { let db = db.clone(); async move {
            let out = change_zone(&json!({ "zone": zone }), &db, "sw").await.unwrap();
            let now: String = sqlx::query_scalar("SELECT zone_id FROM chats WHERE id = 'sw'").fetch_one(&db).await.unwrap();
            (now, out)
        } };
        assert_eq!(to("Other").await.0, "b");
        let (now, out) = to("keys").await;
        assert!(now == "b" && out.contains("the saved secret “DEPLOY”") && out.contains("ask the user"), "{out}");
        let agent = crate::api::FromAgent { chat: "sw".into(), zone: Some("b".into()) };
        let asked = crate::tools::subchat::freer_helper(&db, &agent, CHANGE, &json!({ "zone": "keys" })).await.unwrap();
        assert_eq!(asked.map(|(zone, _)| zone).as_deref(), Some("k"), "the turn asks the user");
        crate::tools::approve_call("sw", CHANGE, &json!("k").to_string());
        assert_eq!(to("keys").await.0, "k");
        assert!(to("Other").await.0 == "b" && to("keys").await.0 == "b", "one yes is to one switch");
    }
}
