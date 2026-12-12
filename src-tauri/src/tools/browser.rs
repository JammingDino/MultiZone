//! The `browser` tool group: the agent's own browser (docs/BROWSER.md). The
//! work is in `crate::browser`; this is what the model is offered.

use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub const NAMES: [&str; 10] = [
    "browser_open", "browser_look", "browser_read", "browser_click", "browser_type",
    "browser_key", "browser_scroll", "browser_wait", "browser_back", "browser_close",
];

fn tool(name: &str, description: &str, parameters: Value) -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction { name: name.into(), description: description.into(), parameters },
    }
}

fn target(extra: Value) -> Value {
    let mut p = json!({
        "ref": { "type": "integer" },
        "text": { "type": "string", "description": "Visible label" }
    });
    if let (Some(p), Some(e)) = (p.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    json!({ "type": "object", "properties": p })
}

pub fn definitions(vision: bool) -> Vec<Tool> {
    let look = if vision {
        "The page's links, buttons and fields as numbered [ref]s, with a screenshot. Refs change with the page."
    } else {
        "The page's links, buttons and fields as numbered [ref]s. Refs change with the page."
    };
    vec![
        tool(
            "browser_open",
            "Open a URL in your own browser (a throwaway profile, none of the user's logins; they can watch and take over). For pages that need clicking, typing or JavaScript; smart_fetch just reads.",
            json!({ "type": "object", "properties": { "url": { "type": "string" } }, "required": ["url"] }),
        ),
        tool(
            "browser_look",
            look,
            json!({ "type": "object", "properties": { "screenshot": { "type": "boolean" } } }),
        ),
        tool(
            "browser_read",
            "The page's visible text (cheaper than a screenshot).",
            json!({ "type": "object", "properties": { "max_chars": { "type": "integer" } } }),
        ),
        tool(
            "browser_click",
            "Click by ref, label or x/y. Submitting, signing in or paying may need the user's approval.",
            target(json!({ "x": { "type": "number" }, "y": { "type": "number" } })),
        ),
        tool(
            "browser_type",
            "Type into a field (ref, `field` label, or the focused one); clears it unless clear is false; enter presses Enter after.",
            json!({ "type": "object", "properties": {
                "ref": { "type": "integer" },
                "field": { "type": "string" },
                "text": { "type": "string" },
                "clear": { "type": "boolean" },
                "enter": { "type": "boolean" }
            }, "required": ["text"] }),
        ),
        tool(
            "browser_key",
            "Press a key: Enter, Tab, Escape, Backspace, ArrowDown, PageDown, …",
            json!({ "type": "object", "properties": { "key": { "type": "string" } }, "required": ["key"] }),
        ),
        tool(
            "browser_scroll",
            "Scroll the page by pages, or to an element by ref or label.",
            target(json!({ "direction": { "type": "string", "enum": ["down", "up"] }, "pages": { "type": "number" } })),
        ),
        tool(
            "browser_wait",
            "Wait for text to appear, or some seconds.",
            json!({ "type": "object", "properties": { "text": { "type": "string" }, "seconds": { "type": "number" } } }),
        ),
        tool("browser_back", "Go back one page.", json!({ "type": "object", "properties": {} })),
        tool(
            "browser_close",
            "Close the browser when done; its profile is deleted.",
            json!({ "type": "object", "properties": {} }),
        ),
    ]
}

pub async fn run(name: &str, args: &Value, zone_config: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let vision = zone_config.get("vision_capable").and_then(Value::as_bool).unwrap_or(true);
    Ok(match crate::browser::act(db, chat_id, name, args, vision).await {
        Ok((out, None)) => out.to_string(),
        Ok((out, Some(jpeg))) => {
            use base64::Engine;
            let url = format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(jpeg));
            json!([
                { "type": "text", "text": out.to_string() },
                { "type": "image_url", "image_url": { "url": url } }
            ])
            .to_string()
        }
        Err(e) => json!({ "error": e }).to_string(),
    })
}
