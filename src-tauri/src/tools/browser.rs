//! The `browser` tool group: the agent's own browser (docs/BROWSER.md). The
//! work is in `crate::browser`; this is what the model is offered.

use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub const NAMES: [&str; 14] = [
    "browser_open", "browser_look", "browser_read", "browser_click", "browser_type",
    "browser_key", "browser_scroll", "browser_wait", "browser_back", "browser_tabs", "browser_upload", "browser_show", "browser_hide", "browser_close",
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
        "text": { "type": "string" }
    });
    if let (Some(p), Some(e)) = (p.as_object_mut(), extra.as_object()) {
        p.extend(e.clone());
    }
    json!({ "type": "object", "properties": p })
}

pub fn definitions(vision: bool) -> Vec<Tool> {
    let look = if vision {
        "The page's links, buttons and fields as numbered [ref]s, with a screenshot."
    } else {
        "The page's links, buttons and fields as numbered [ref]s. Refs change."
    };
    vec![
        tool(
            "browser_open",
            "Open a URL in your own browser (throwaway profile). It is hidden: the user sees no window until browser_show. For pages needing clicks or JavaScript; smart_fetch just reads.",
            json!({ "type": "object", "properties": { "url": { "type": "string" } }, "required": ["url"] }),
        ),
        tool(
            "browser_look",
            look,
            json!({ "type": "object", "properties": { "screenshot": { "type": "boolean" } } }),
        ),
        tool(
            "browser_read",
            "The page's visible text.",
            json!({ "type": "object", "properties": { "max_chars": { "type": "integer" } } }),
        ),
        tool(
            "browser_click",
            "Click by ref, label or x/y. Submit, sign-in and pay may need approval.",
            target(json!({ "x": { "type": "number" }, "y": { "type": "number" } })),
        ),
        tool(
            "browser_type",
            "Type into a field (ref, `field` label, or focused); clear:false keeps text; enter presses Enter.",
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
            "Press a key: Enter, Tab, Escape, arrows, PageDown…",
            json!({ "type": "object", "properties": { "key": { "type": "string" } }, "required": ["key"] }),
        ),
        tool(
            "browser_scroll",
            "Scroll by pages, or to a ref or label.",
            target(json!({ "direction": { "type": "string", "enum": ["down", "up"] }, "pages": { "type": "number" } })),
        ),
        tool(
            "browser_wait",
            "Wait for text, or seconds.",
            json!({ "type": "object", "properties": { "text": { "type": "string" }, "seconds": { "type": "number" } } }),
        ),
        tool("browser_back", "Go back.", json!({ "type": "object", "properties": {} })),
        tool(
            "browser_tabs",
            "List tabs, or `switch` to tab n. New tabs become current.",
            json!({ "type": "object", "properties": { "switch": { "type": "integer" } } }),
        ),
        tool(
            "browser_upload",
            "Fill a file field (ref) with attachments by name or project files. May need approval.",
            json!({ "type": "object", "properties": { "ref": { "type": "integer" }, "files": { "type": "array", "items": { "type": "string" } } }, "required": ["files", "ref"] }),
        ),
        tool(
            "browser_show",
            "Open this browser as a real window on the user's computer and give them the controls, e.g. to sign in or solve a captcha. Only after it succeeds is there a window to tell them about. `reason`: a few words they read.",
            json!({ "type": "object", "properties": { "reason": { "type": "string" } }, "required": ["reason"] }),
        ),
        tool("browser_hide", "Take that window away and carry on hidden.", json!({ "type": "object", "properties": {} })),
        tool(
            "browser_close",
            "Close when done.",
            json!({ "type": "object", "properties": {} }),
        ),
    ]
}

pub async fn run(name: &str, args: &Value, zone_config: &Value, db: &SqlitePool, chat_id: &str, project_dir: Option<&str>, zone_id: Option<&str>) -> AppResult<String> {
    let vision = zone_config.get("vision_capable").and_then(Value::as_bool).unwrap_or(true);
    // The zone keeps its browser profile between runs only when it says so (tool_config `browser_profile`).
    let keep_zone = zone_id.filter(|_| zone_config.get("browser_profile").and_then(Value::as_bool) == Some(true));
    let env = crate::browser::Env { vision, project_dir, keep_zone };
    Ok(match crate::browser::act(db, chat_id, name, args, &env).await {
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
