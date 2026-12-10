use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};

pub fn definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "ask_user".into(),
            description:
                "Ask the user one to four short questions mid-task and wait for the answers. Use it \
                 when a choice is the user's to make and guessing would waste work. Each question has \
                 2 to 4 options (mark at most one `recommended`); the user can always type their own \
                 answer, and may skip with \"decide yourself\". The call returns the answers in the \
                 same turn: carry on from them. If it returns `skipped`, decide yourself and say what \
                 you chose. Always call it as a proper tool call, never inline in your text."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "questions": {
                        "type": "array",
                        "description": "One to four questions asked together.",
                        "minItems": 1,
                        "maxItems": 4,
                        "items": {
                            "type": "object",
                            "properties": {
                                "question": { "type": "string" },
                                "options": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 4 },
                                "recommended": { "type": "string", "description": "The option you would pick; must be one of `options`." },
                                "multi_select": { "type": "boolean", "description": "More than one option may be chosen (default false)." },
                                "allow_free_text": { "type": "boolean", "default": true }
                            },
                            "required": ["question"]
                        }
                    },
                    "question": { "type": "string", "description": "Shorthand for a single question; use with `options`." },
                    "options": { "type": "array", "items": { "type": "string" }, "maxItems": 4 },
                    "recommended": { "type": "string" },
                    "multi_select": { "type": "boolean" },
                    "allow_free_text": { "type": "boolean", "default": true },
                    "timeout_secs": { "type": "integer", "minimum": 30, "description": "Give up waiting after this long and decide yourself. Omit to wait for the user." }
                }
            }),
        },
    }
}

/// The questions as the card and the API carry them: 1 to 4, each with at most 4 options
/// (whatever shape they arrived in), an optional recommended option that is one of them, and a
/// multi-select flag. `Err` is the sentence the model reads when there is nothing to ask.
pub fn normalize(args: &Value) -> Result<Vec<Value>, String> {
    let raw: Vec<Value> = match args.get("questions").and_then(Value::as_array) {
        Some(a) if !a.is_empty() => a.clone(),
        Some(_) => return Err("ask_user: questions array must not be empty".into()),
        None => vec![args.clone()],
    };
    let out: Vec<Value> = raw
        .iter()
        .filter_map(|q| {
            let question = q.get("question").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if question.is_empty() {
                return None;
            }
            let mut options = option_labels(q.get("options"));
            options.truncate(4);
            let recommended = q.get("recommended").and_then(Value::as_str).map(str::trim).filter(|r| options.iter().any(|o| o == r));
            Some(json!({
                "question": question,
                "options": options,
                "recommended": recommended,
                "multi_select": q.get("multi_select").and_then(Value::as_bool).unwrap_or(false),
                "allow_free_text": q.get("allow_free_text").and_then(Value::as_bool).unwrap_or(true),
            }))
        })
        .take(4)
        .collect();
    if out.is_empty() { Err("ask_user requires a question".into()) } else { Ok(out) }
}

/// Returns the question/options structure so the UI can render an interactive widget.
/// The agentic loop in messages.rs special-cases this tool and terminates the turn
/// instead of looping into another assistant response.
pub async fn run(args: &Value) -> AppResult<String> {
    let qs = match normalize(args) {
        Ok(q) => q,
        Err(e) => return Ok(json!({ "error": e }).to_string()),
    };
    if args.get("questions").and_then(Value::as_array).is_some() {
        return Ok(json!({ "rendered": "ask_user", "mode": "multi", "questions": qs, "status": "waiting_for_user" }).to_string());
    }
    let q = &qs[0];
    Ok(json!({
        "rendered": "ask_user", "mode": "single", "question": q["question"], "options": q["options"],
        "recommended": q["recommended"], "multi_select": q["multi_select"],
        "allow_free_text": q["allow_free_text"], "status": "waiting_for_user"
    })
    .to_string())
}

/// The options as strings, whatever shape the model sent them in (0.17.9).
///
/// The schema says `string[]`, and models mostly comply — but a model that
/// has seen enough form libraries will send `{label, value}` objects, and
/// the card used to hand each one to React as a child, which took the whole
/// chat panel down with "objects are not valid as a React child". An object
/// is read for its `label`, `value`, `text` or `title`; a number is written
/// out; anything else is dropped rather than shown as `[object Object]`.
fn option_labels(raw: Option<&Value>) -> Vec<String> {
    raw.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|o| match o {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    Value::Bool(b) => Some(b.to_string()),
                    Value::Object(m) => ["label", "value", "text", "title", "option"]
                        .iter()
                        .find_map(|k| m.get(*k))
                        .and_then(|v| match v {
                            Value::String(s) => Some(s.clone()),
                            Value::Number(n) => Some(n.to_string()),
                            _ => None,
                        }),
                    _ => None,
                })
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_come_out_as_strings_whatever_went_in() {
        let raw = json!(["Yes", { "label": "No", "value": "n" }, { "value": "maybe" }, 3, null, { "x": 1 }, "  "]);
        assert_eq!(option_labels(Some(&raw)), vec!["Yes", "No", "maybe", "3"]);
        assert!(option_labels(None).is_empty());
        assert!(option_labels(Some(&json!("not a list"))).is_empty());
    }

    #[test]
    fn questions_are_capped_and_the_recommendation_must_be_an_option() {
        let qs = normalize(&json!({ "questions": [
            { "question": "A?", "options": ["1", "2", "3", "4", "5"], "recommended": "2", "multi_select": true },
            { "question": "B?", "options": ["x", "y"], "recommended": "z" },
            { "question": "" }, { "question": "C?" }, { "question": "D?" }, { "question": "E?" }
        ] })).unwrap();
        assert_eq!(qs.len(), 4);
        assert_eq!(qs[0]["options"].as_array().unwrap().len(), 4);
        assert_eq!(qs[0]["recommended"], "2");
        assert_eq!(qs[0]["multi_select"], true);
        assert!(qs[1]["recommended"].is_null());
        assert!(normalize(&json!({})).is_err());
        assert_eq!(normalize(&json!({ "question": "One?", "options": ["a", "b"] })).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn object_options_reach_the_card_as_labels() {
        let out = run(&json!({ "question": "Which?", "options": [{ "label": "A", "value": "a" }, "B"] })).await.unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["options"], json!(["A", "B"]));
        let out = run(&json!({ "questions": [{ "question": "Q1", "options": [{ "label": "A", "value": "a" }] }] })).await.unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["questions"][0]["options"], json!(["A"]));
    }
}
