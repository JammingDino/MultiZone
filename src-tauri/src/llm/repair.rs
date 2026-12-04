//! Tool-call repair (0.22.0).
//!
//! A model that means the right thing and spells it slightly wrong — a trailing
//! comma, single quotes, a JSON object sent as a JSON *string*, `"5"` where the
//! schema says integer, `Read` for `read` — used to fail the whole step: the
//! tool got `null` arguments and answered with a confusing "missing path". Local
//! models do this constantly, and every failed step is a paid round trip.
//!
//! Repair is deterministic and only where the intent is unambiguous. The rule
//! that decides "unambiguous": never invent content. Closing a brace a stream
//! cut off is safe; closing a *string* it cut off is not — that string may be a
//! file's contents, and writing half a file is worse than asking again. What
//! cannot be repaired comes back as a sentence naming the schema problem, which
//! is what the model needs to fix the call itself.

use crate::llm::types::Tool;
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The call was fine as sent.
    Unchanged,
    /// The call was fixed; `fixes` says how, for the user and for replay.
    Repaired { name: String, arguments: String, fixes: Vec<String> },
    /// The call cannot be run; the message is for the model.
    Invalid(String),
}

/// Check and, where unambiguous, fix one call against the offered `tools`.
///
/// A name that matches no offered tool and no near miss is left alone: the
/// loop already answers withheld and retired names in its own words.
pub fn repair(name: &str, arguments: &str, tools: &[Tool]) -> Outcome {
    let mut fixes = Vec::new();
    let tool = match tools.iter().find(|t| t.function.name == name) {
        Some(t) => t,
        None => match near_name(name, tools) {
            Some(t) => {
                fixes.push(format!("tool name `{name}` → `{}`", t.function.name));
                t
            }
            None => return Outcome::Unchanged,
        },
    };
    let schema = &tool.function.parameters;

    let mut value = match parse_lenient(arguments, &mut fixes) {
        Some(v) => v,
        None => {
            return Outcome::Invalid(format!(
                "The arguments for `{}` were not valid JSON and could not be repaired without guessing \
                 (a cut-off string is never completed). Send one JSON object. {}{}",
                tool.function.name,
                schema_hint(&tool.function.name, schema),
                resend_hint(arguments, schema)
            ))
        }
    };
    // `"{\"path\": \"a\"}"`: the object, encoded twice.
    if let Value::String(s) = &value {
        if let Ok(inner @ Value::Object(_)) = serde_json::from_str::<Value>(s) {
            fixes.push("arguments were a JSON string holding the object; unwrapped".into());
            value = inner;
        }
    }
    if value.is_null() {
        value = Value::Object(Map::new());
    }
    let Value::Object(obj) = &mut value else {
        return Outcome::Invalid(format!(
            "The arguments for `{}` must be a JSON object, not {}. {}",
            tool.function.name,
            kind_of(&value),
            schema_hint(&tool.function.name, schema)
        ));
    };
    fit_to_schema(obj, schema, &mut fixes);

    let missing: Vec<&str> = required(schema).into_iter().filter(|k| !obj.contains_key(*k)).collect();
    if !missing.is_empty() {
        return Outcome::Invalid(format!(
            "`{}` is missing required argument{} {}. {}",
            tool.function.name,
            if missing.len() == 1 { "" } else { "s" },
            missing.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(", "),
            schema_hint(&tool.function.name, schema)
        ));
    }
    if fixes.is_empty() {
        return Outcome::Unchanged;
    }
    Outcome::Repaired {
        name: tool.function.name.clone(),
        arguments: value.to_string(),
        fixes,
    }
}

/// One line describing what a tool takes, e.g.
/// "`edit` expects {path: string, old_string: string, replace_all?: boolean}."
pub fn schema_hint(name: &str, schema: &Value) -> String {
    let req = required(schema);
    let Some(props) = schema.get("properties").and_then(Value::as_object) else {
        return format!("`{name}` takes an object.");
    };
    if props.is_empty() {
        return format!("`{name}` takes no arguments: send {{}}.");
    }
    let fields: Vec<String> = props
        .iter()
        .map(|(k, p)| {
            let opt = if req.contains(&k.as_str()) { "" } else { "?" };
            format!("{k}{opt}: {}", declared_type(p).unwrap_or("any"))
        })
        .collect();
    format!("`{name}` expects {{{}}}.", fields.join(", "))
}

/// How to send it again, for the slip Haiku makes in `edit` (5 Dec, 31 of 32
/// refused edits in w5's bench chats): `{"edits": [{"old_text">…raw text…,,0}`,
/// a key closed with `">`, its text never quoted, and no `new_text` at all, so
/// there is nothing to recover. The flat form never broke, so the hint asks for it.
fn resend_hint(raw: &str, schema: &Value) -> String {
    let mut out = String::new();
    if let Some(at) = raw.find("\">") {
        let key = raw[..at].rsplit('"').next().unwrap_or("");
        if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            out.push_str(&format!(" It broke at `\"{key}\">`: write `\"{key}\": \"` and the text as a quoted string, newlines as \\n."));
        }
    }
    let props = schema.get("properties");
    let has = |k: &str| props.and_then(|p| p.get(k)).is_some();
    if raw.contains("\"edits\"") && has("edits") && has("old_text") && has("new_text") {
        out.push_str(
            " Leave out `edits` and send one change per call, flat: \
             {\"path\": \"pkg/mod.py\", \"old_text\": \"x = 1\\n\", \"new_text\": \"x = 2\\n\"}.",
        );
    }
    out
}

/// The first `max` characters of `s`, for event details and nudges.
pub fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn required(schema: &Value) -> Vec<&str> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// The first non-null type a property declares (`"type": ["string", "null"]`
/// is common in MCP schemas).
fn declared_type(prop: &Value) -> Option<&str> {
    match prop.get("type")? {
        Value::String(s) => Some(s.as_str()),
        Value::Array(a) => a.iter().filter_map(Value::as_str).find(|t| *t != "null"),
        _ => None,
    }
}

fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Array(_) => "an array",
        Value::String(_) => "a string",
        Value::Number(_) => "a number",
        Value::Bool(_) => "a boolean",
        Value::Null => "null",
        Value::Object(_) => "an object",
    }
}

/// Lowercase with separators removed: `Read_File`, `read-file` and `readFile`
/// all become `readfile`.
fn squash(s: &str) -> String {
    let s = s.trim().trim_end_matches("()");
    let s = s.strip_prefix("functions.").or_else(|| s.strip_prefix("function.")).unwrap_or(s);
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A near-miss name with exactly one plausible target: same letters ignoring
/// case and separators, else within a small edit distance of one tool only.
fn near_name<'a>(name: &str, tools: &'a [Tool]) -> Option<&'a Tool> {
    // `Read_File` is the legacy `read_file` too, not only the exact spelling.
    let lower = name.trim().to_ascii_lowercase();
    let canon = crate::tools::canonical_name(&lower);
    if canon != lower {
        return tools.iter().find(|t| t.function.name == canon);
    }
    let want = squash(name);
    let same: Vec<&Tool> = tools.iter().filter(|t| squash(&t.function.name) == want).collect();
    if same.len() == 1 {
        return Some(same[0]);
    }
    if !same.is_empty() {
        return None;
    }
    // Short names are too close to each other (`read`, `edit`, `bash`) for a
    // typo to say which one was meant.
    let limit = match want.len() {
        0..=4 => return None,
        5..=7 => 1,
        _ => 2,
    };
    let mut best: Option<(&Tool, usize)> = None;
    let mut tie = false;
    for t in tools {
        let d = levenshtein(&want, &squash(&t.function.name));
        if d > limit {
            continue;
        }
        match best {
            Some((_, bd)) if d == bd => tie = true,
            Some((_, bd)) if d > bd => {}
            _ => {
                best = Some((t, d));
                tie = false;
            }
        }
    }
    if tie { None } else { best.map(|(t, _)| t) }
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            cur.push((prev[j] + usize::from(ca != *cb)).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Parse, and if that fails, clean up the usual damage and parse again.
fn parse_lenient(raw: &str, fixes: &mut Vec<String>) -> Option<Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(Value::Null);
    }
    if let Ok(v) = serde_json::from_str(trimmed) {
        return Some(v);
    }
    let mut s = trimmed.to_string();
    let mut local = Vec::new();
    if s.starts_with("```") {
        s = s.trim_start_matches('`').to_string();
        // The language tag after the opening fence (`json`, `JSON`, …).
        if let Some(nl) = s.find('\n') {
            if !s[..nl].contains('{') {
                s = s[nl + 1..].to_string();
            }
        }
        s = s.trim_end().trim_end_matches('`').trim().to_string();
        local.push("removed a code fence");
    }
    let (cleaned, notes) = clean(&s)?;
    local.extend(notes);
    let v = serde_json::from_str(&cleaned).ok()?;
    fixes.push(format!("arguments were not valid JSON ({})", local.join(", ")));
    Some(v)
}

/// One pass outside strings: single quotes to double, Python literals to JSON,
/// trailing commas dropped, missing closing brackets added. `None` when the
/// text ends inside a string — that is a cut-off value, not a missing brace.
fn clean(s: &str) -> Option<(String, Vec<&'static str>)> {
    let mut out = String::with_capacity(s.len() + 4);
    let mut notes: Vec<&'static str> = Vec::new();
    fn note(n: &'static str, notes: &mut Vec<&'static str>) {
        if !notes.contains(&n) {
            notes.push(n);
        }
    }
    let mut stack: Vec<char> = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' | '\'' => {
                if c == '\'' {
                    note("single quotes", &mut notes);
                }
                out.push('"');
                i += 1;
                let mut closed = false;
                while i < chars.len() {
                    let d = chars[i];
                    if d == '\\' && i + 1 < chars.len() {
                        // `\'` is not a JSON escape; inside a now double-quoted
                        // string it is just a quote.
                        if chars[i + 1] == '\'' {
                            out.push('\'');
                        } else {
                            out.push(d);
                            out.push(chars[i + 1]);
                        }
                        i += 2;
                        continue;
                    }
                    if d == c {
                        closed = true;
                        i += 1;
                        break;
                    }
                    if d == '"' {
                        out.push_str("\\\"");
                    } else if d == '\n' {
                        out.push_str("\\n");
                    } else if d.is_control() {
                        // A raw tab or \r (Go source, a CRLF file) is as unescaped as a raw newline.
                        out.push_str(&format!("\\u{:04x}", d as u32));
                    } else {
                        out.push(d);
                    }
                    i += 1;
                }
                if !closed {
                    return None;
                }
                out.push('"');
                continue;
            }
            '{' | '[' => stack.push(if c == '{' { '}' } else { ']' }),
            '}' | ']' => {
                if stack.pop() != Some(c) {
                    return None;
                }
                // `{"a": 1,}` — drop the comma before a closer.
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.truncate(end - 1);
                    note("trailing comma", &mut notes);
                }
            }
            _ if c.is_alphabetic() => {
                let start = i;
                while i < chars.len() && chars[i].is_alphanumeric() {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                let mapped = match word.as_str() {
                    "True" => "true",
                    "False" => "false",
                    "None" => "null",
                    w => {
                        out.push_str(w);
                        continue;
                    }
                };
                note("Python literals", &mut notes);
                out.push_str(mapped);
                continue;
            }
            _ => {}
        }
        out.push(c);
        i += 1;
    }
    if !stack.is_empty() {
        let end = out.trim_end().len();
        out.truncate(end);
        if out.ends_with(',') {
            out.pop();
        }
        while let Some(closer) = stack.pop() {
            out.push(closer);
        }
        note("missing closing brackets", &mut notes);
    }
    Some((out, notes))
}

/// Rename near-miss keys, coerce scalars to the declared type, and fill a
/// missing required field from the schema's own `default`.
fn fit_to_schema(obj: &mut Map<String, Value>, schema: &Value, fixes: &mut Vec<String>) {
    let Some(props) = schema.get("properties").and_then(Value::as_object) else { return };

    // Keys: `filePath` / `Path` for `path`, only when the schema has no such key
    // and exactly one declared property squashes to the same letters.
    let stray: Vec<String> = obj.keys().filter(|k| !props.contains_key(*k)).cloned().collect();
    for k in stray {
        let matches: Vec<&String> = props.keys().filter(|p| squash(p) == squash(&k)).collect();
        if let [target] = matches.as_slice() {
            if !obj.contains_key(*target) {
                let v = obj.remove(&k).unwrap();
                fixes.push(format!("argument `{k}` → `{target}`"));
                obj.insert((*target).clone(), v);
            }
        }
    }

    // Other harnesses' argument names for ours (Claude Code's `file_path`,
    // Cline's `regex`, ...), under the same rule: only into a declared key
    // that was not sent, from one that is not declared.
    for (from, to) in [("file_path", "path"), ("filepath", "path"), ("file", "path"), ("pattern", "query"), ("regex", "query"), ("contents", "content"), ("source", "from"), ("destination", "to")] {
        if props.contains_key(to) && !props.contains_key(from) && !obj.contains_key(to) {
            if let Some(v) = obj.remove(from) {
                fixes.push(format!("argument `{from}` → `{to}`"));
                obj.insert(to.to_string(), v);
            }
        }
    }

    for (k, prop) in props {
        let Some(v) = obj.get_mut(k) else { continue };
        let Some(ty) = declared_type(prop) else { continue };
        let coerced = match (ty, &*v) {
            ("integer", Value::String(s)) => s.trim().parse::<i64>().ok().map(Value::from),
            ("number", Value::String(s)) => s
                .trim()
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number),
            ("integer", Value::Number(n)) if n.is_f64() => n
                .as_f64()
                .filter(|f| f.fract() == 0.0)
                .map(|f| Value::from(f as i64)),
            ("boolean", Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                _ => None,
            },
            ("string", Value::Number(n)) => Some(Value::String(n.to_string())),
            ("string", Value::Bool(b)) => Some(Value::String(b.to_string())),
            ("array", Value::String(s)) => match serde_json::from_str::<Value>(s) {
                Ok(a @ Value::Array(_)) => Some(a),
                // One item where a list was asked for: `"urls": "https://…"`.
                _ if prop.pointer("/items/type").and_then(Value::as_str) == Some("string") => {
                    Some(Value::Array(vec![v.clone()]))
                }
                _ => None,
            },
            ("object", Value::String(s)) => match serde_json::from_str::<Value>(s) {
                Ok(o @ Value::Object(_)) => Some(o),
                _ => None,
            },
            _ => None,
        };
        if let Some(c) = coerced {
            fixes.push(format!("`{k}` sent as {}, expected {ty}", kind_of(v)));
            *v = c;
        }
    }

    for k in required(schema) {
        if obj.contains_key(k) {
            continue;
        }
        if let Some(d) = props.get(k).and_then(|p| p.get("default")) {
            fixes.push(format!("missing `{k}` filled with its default {d}"));
            obj.insert(k.to_string(), d.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::types::ToolFunction;
    use serde_json::json;

    fn tool(name: &str, parameters: Value) -> Tool {
        Tool {
            tool_type: "function".into(),
            function: ToolFunction { name: name.into(), description: String::new(), parameters },
        }
    }

    fn tools() -> Vec<Tool> {
        vec![
            tool("read", json!({"type": "object", "properties": {
                "path": {"type": "string"}, "offset": {"type": "integer"}, "as_image": {"type": "boolean"}
            }, "required": ["path"]})),
            tool("edit", json!({"type": "object", "properties": {
                "path": {"type": "string"}, "old_string": {"type": "string"}, "new_string": {"type": "string"},
                "replace_all": {"type": "boolean", "default": false}
            }, "required": ["path", "old_string", "new_string"]})),
            tool("smart_fetch", json!({"type": "object", "properties": {
                "urls": {"type": "array", "items": {"type": "string"}}
            }, "required": ["urls"]})),
            tool("bash", json!({"type": "object", "properties": {
                "command": {"type": "string"}, "timeout": {"type": ["integer", "null"], "default": 60}
            }, "required": ["command", "timeout"]})),
            tool("get_current_datetime", json!({"type": "object", "properties": {}})),
            tool("write", json!({"type": "object", "properties": {
                "path": {"type": "string"}, "content": {"type": "string"}
            }, "required": ["path", "content"]})),
            tool("grep", json!({"type": "object", "properties": {
                "query": {"type": "string"}, "path": {"type": "string"}
            }, "required": ["query"]})),
            tool("copy_file", json!({"type": "object", "properties": {
                "from": {"type": "string"}, "to": {"type": "string"}, "overwrite": {"type": "boolean"}
            }, "required": ["from", "to"]})),
            tool("create_folder", json!({"type": "object", "properties": {
                "path": {"type": "string"}
            }, "required": ["path"]})),
        ]
    }

    fn fixed(name: &str, args: &str) -> (String, Value, Vec<String>) {
        match repair(name, args, &tools()) {
            Outcome::Repaired { name, arguments, fixes } => {
                (name, serde_json::from_str(&arguments).unwrap(), fixes)
            }
            other => panic!("expected a repair of {name} {args}, got {other:?}"),
        }
    }

    #[test]
    fn a_good_call_is_left_byte_for_byte() {
        assert_eq!(repair("read", r#"{"path": "a.txt"}"#, &tools()), Outcome::Unchanged);
        assert_eq!(repair("get_current_datetime", "", &tools()), Outcome::Unchanged);
    }

    #[test]
    fn broken_json_is_repaired() {
        let (_, v, f) = fixed("read", r#"{"path": "a.txt",}"#);
        assert_eq!(v, json!({"path": "a.txt"}));
        assert!(f[0].contains("trailing comma"), "{f:?}");

        let (_, v, _) = fixed("read", "{'path': 'it\\'s.txt', 'as_image': True}");
        assert_eq!(v, json!({"path": "it's.txt", "as_image": true}));

        let (_, v, _) = fixed("read", "```json\n{\"path\": \"a.txt\"}\n```");
        assert_eq!(v, json!({"path": "a.txt"}));

        let (_, v, f) = fixed("edit", r#"{"path": "a", "old_string": "x", "new_string": "y""#);
        assert_eq!(v["new_string"], "y");
        assert!(f[0].contains("missing closing brackets"), "{f:?}");
    }

    /// Real arguments Haiku sent to `edit` in w5's bench chats (1204h, 1204h2).
    #[test]
    fn a_garbled_edits_array_is_refused_with_the_flat_form_to_resend() {
        let edit = vec![tool("edit", json!({"type": "object", "properties": {
            "path": {"type": "string"}, "old_text": {"type": "string"}, "new_text": {"type": "string"},
            "edits": {"type": "array"}, "replace_all": {"type": "boolean"}
        }}))];
        let sent = [
            "{\"path\": \"sympy/stats/crv_types.py\", \"edits\": [{\"old_text\">    return rv(name, GammaDistribution, (k, 1/l)),,0}",
            "{\"path\": \"django/db/models/constraints.py\", \"edits\": [{\"old_text\">        opclasses=(),\n        violation_error_message=None,\n    ):\n        if not name:,,0}",
            r#"{"path": "django/db/models/deletion.py", "edits": [{"old_text">from collections import Counter\nfrom itertools import chain\nfrom operator import attrgetter\n\nfrom django.db import IntegrityError, connections, transaction\nfrom django.db.models import signals, sql}"#,
        ];
        for s in sent {
            let out = repair("edit", s, &edit);
            let Outcome::Invalid(msg) = out else { panic!("no new_text was sent, so nothing may be guessed: {out:?}") };
            assert!(msg.contains(r#"It broke at `"old_text">`"#), "{msg}");
            assert!(msg.contains(r#"Leave out `edits`"#) && msg.contains(r#"{"path": "pkg/mod.py", "old_text": "x = 1\n", "new_text": "x = 2\n"}"#), "{msg}");
        }
        // A cut-off string elsewhere gets neither hint.
        let out = repair("edit", r#"{"path": "a", "old_text": "x", "new_text": "half a fi"#, &edit);
        let Outcome::Invalid(msg) = out else { panic!("{out:?}") };
        assert!(!msg.contains("broke at") && !msg.contains("Leave out"), "{msg}");
    }

    #[test]
    fn a_cut_off_string_is_never_completed() {
        let out = repair("edit", r#"{"path": "a", "old_string": "x", "new_string": "half a fi"#, &tools());
        let Outcome::Invalid(msg) = out else { panic!("{out:?}") };
        assert!(msg.contains("not valid JSON") && msg.contains("`edit` expects"), "{msg}");
    }

    #[test]
    fn double_encoded_and_string_typed_values() {
        let (_, v, _) = fixed("read", r#""{\"path\": \"a.txt\", \"offset\": \"10\"}""#);
        assert_eq!(v, json!({"path": "a.txt", "offset": 10}));

        let (_, v, _) = fixed("read", r#"{"path": "a", "as_image": "false"}"#);
        assert_eq!(v["as_image"], false);

        let (_, v, _) = fixed("smart_fetch", r#"{"urls": "https://example.com"}"#);
        assert_eq!(v["urls"], json!(["https://example.com"]));
    }

    #[test]
    fn names_and_keys_near_misses() {
        assert_eq!(fixed("Read", r#"{"path": "a"}"#).0, "read");
        assert_eq!(fixed("read_file", r#"{"path": "a"}"#).0, "read");
        assert_eq!(fixed("Read_File", r#"{"path": "a"}"#).0, "read");
        // Other harnesses' names, and their argument names.
        let (n, v, _) = fixed("write_file", r#"{"file_path": "a.txt", "content": "x"}"#);
        assert_eq!((n.as_str(), v), ("write", json!({"path": "a.txt", "content": "x"})));
        let (n, v, _) = fixed("search_file_content", r#"{"pattern": "TODO"}"#);
        assert_eq!((n.as_str(), v), ("grep", json!({"query": "TODO"})));
        assert_eq!(fixed("run_shell_command", r#"{"command": "ls", "timeout": 5}"#).0, "bash");
        assert_eq!(fixed("replace_in_file", r#"{"path": "a", "old_string": "x", "new_string": "y"}"#).0, "edit");
        assert_eq!(fixed("EDIT_FILE", r#"{"path": "a", "old_string": "x", "new_string": "y"}"#).0, "edit");
        assert_eq!(fixed("smartFetch", r#"{"urls": ["u"]}"#).0, "smart_fetch");
        assert_eq!(fixed("smart_fetc", r#"{"urls": ["u"]}"#).0, "smart_fetch");
        // Too short to guess between read/edit/bash, and unknown names are the
        // loop's to answer.
        assert_eq!(repair("reed", r#"{"path": "a"}"#, &tools()), Outcome::Unchanged);
        assert_eq!(repair("publish", r#"{"path": "a"}"#, &tools()), Outcome::Unchanged);

        // The MCP filesystem server's names: `create_directory`, and `source`/`destination`.
        assert_eq!(fixed("create_directory", r#"{"path": "sub"}"#).0, "create_folder");
        let (_, v, _) = fixed("copy_file", r#"{"source": "a", "destination": "b"}"#);
        assert_eq!(v, json!({"from": "a", "to": "b"}));

        let (_, v, f) = fixed("read", r#"{"Path": "a"}"#);
        assert_eq!(v, json!({"path": "a"}));
        assert!(f[0].contains("`Path` → `path`"), "{f:?}");
    }

    #[test]
    fn a_multi_file_edit_needs_no_top_level_path() {
        // The edit tool says "put `path` on each block to change several files at once".
        let tools = crate::tools::filesystem::definitions(None, false);
        let args = r#"{"edits": [{"path": "a.txt", "old_text": "1", "new_text": "2"}, {"path": "b.txt", "old_text": "x", "new_text": "y"}]}"#;
        assert_eq!(repair("edit", args, &tools), Outcome::Unchanged);
    }

    #[test]
    fn missing_required_uses_a_default_or_says_what_is_missing() {
        let (_, v, _) = fixed("bash", r#"{"command": "ls"}"#);
        assert_eq!(v["timeout"], 60);

        let Outcome::Invalid(msg) = repair("edit", r#"{"path": "a"}"#, &tools()) else { panic!() };
        assert!(msg.contains("`old_string`, `new_string`"), "{msg}");
        assert!(msg.contains("replace_all?: boolean"), "{msg}");

        let Outcome::Invalid(msg) = repair("read", "[1, 2]", &tools()) else { panic!() };
        assert!(msg.contains("not an array"), "{msg}");
    }

    #[test]
    fn raw_tabs_and_carriage_returns_in_a_string_are_escaped_like_raw_newlines() {
        // Go source and Makefiles are indented with tabs, and a Windows file has \r\n.
        let (_, v, _) = fixed("edit", "{\"path\": \"a.go\", \"old_string\": \"x\", \"new_string\": \"func f() {\r\n\treturn\r\n}\"}");
        assert_eq!(v["new_string"], "func f() {\r\n\treturn\r\n}");
    }
}
