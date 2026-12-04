//! Saved parameterised runs (0.15.4) — the task, the way a zone is the worker.
//!
//! Schema and reasoning are in migration 043. This module is the part with
//! actual behaviour: what a parameter is, and what rendering a template means.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One declared parameter of a run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunParam {
    pub name: String,
    /// What to call it in the form. Falls back to `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default)]
    pub required: bool,
}

/// A saved run as stored. `params` is JSON in the database and a list here.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SavedRun {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub template: String,
    /// Raw JSON, kept as text so the row maps straight from SQL. Use
    /// [`SavedRun::params`] to read it.
    #[sqlx(rename = "params")]
    pub params_json: String,
    pub zone_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl SavedRun {
    /// The declared parameters, or an empty list if the column is unreadable.
    ///
    /// A run whose params JSON has been corrupted is still a runnable prompt —
    /// refusing to load it would lose the template too, which is the part that
    /// took the work.
    pub fn params(&self) -> Vec<RunParam> {
        serde_json::from_str(&self.params_json).unwrap_or_default()
    }
}

/// Parameters as a run keeps them: names trimmed, unnamed ones dropped, and one
/// per name. A second `a` (a hand-edited or hostile run file) would have the
/// prompt filled from the first and the form asking for the second.
pub fn clean_params(params: Vec<RunParam>) -> Vec<RunParam> {
    let mut seen = std::collections::HashSet::new();
    params
        .into_iter()
        .filter_map(|mut p| {
            p.name = p.name.trim().to_string();
            (!p.name.is_empty() && seen.insert(p.name.clone())).then_some(p)
        })
        .collect()
}

/// Every `{{name}}` in a template as (byte range, trimmed name), duplicates included.
fn spans(template: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(open) = template[i..].find("{{").map(|o| i + o) {
        let Some(close) = template[open + 2..].find("}}").map(|c| open + 2 + c) else { break };
        out.push((open..close + 2, template[open + 2..close].trim()));
        i = close + 2;
    }
    out
}

/// Every `{{name}}` placeholder in a template, in order, without duplicates.
///
/// Used to check a saved run against its own template: a parameter nobody
/// references is a form field that does nothing, and a placeholder with no
/// parameter is a prompt that will be sent with `{{like_this}}` still in it.
#[cfg(test)] // the window checks a run's parameters itself (runParams.ts); kept as the reference for `spans`
pub fn placeholders(template: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, name) in spans(template) {
        if !name.is_empty() && !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// The declared parameters plus one for every `{{blank}}` in the template that
/// has none, in template order after them. A blank added this way is required:
/// with no default, sending it empty leaves a hole in the prompt.
pub fn with_blanks(template: &str, params: Vec<RunParam>) -> Vec<RunParam> {
    let mut out = clean_params(params);
    for name in placeholders(template) {
        if !out.iter().any(|p| p.name == name) {
            out.push(RunParam { name, label: None, description: None, default: None, required: true });
        }
    }
    out
}

/// A supplied value as text. The API may send a number or a yes/no as itself.
fn supplied(values: &Value, name: &str) -> Option<String> {
    match values.get(name)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Substitutes `{{name}}` for the supplied values.
///
/// Deliberately dumb: no expressions, no conditionals, no escaping rules. The
/// output is a chat message, not code — there is nothing to inject *into*, and
/// a template language here would be a second thing to learn and a second thing
/// to get wrong. One pass over the template, so a value that itself contains
/// `{{other}}` is sent as typed rather than filled in again.
///
/// A placeholder with no value falls back to the parameter's default, and then
/// to empty. Empty rather than leaving `{{name}}` in place: a prompt that
/// reaches the model with its own scaffolding still in it is worse than one
/// with a gap, because the model will try to interpret the scaffolding.
pub fn render(template: &str, params: &[RunParam], values: &Value) -> String {
    let mut out = String::with_capacity(template.len());
    let mut at = 0;
    for (range, name) in spans(template) {
        out.push_str(&template[at..range.start]);
        at = range.end;
        if name.is_empty() {
            out.push_str(&template[range]);
            continue;
        }
        let fallback = params.iter().find(|p| p.name == name).and_then(|p| p.default.clone());
        out.push_str(&supplied(values, name).filter(|s| !s.is_empty()).or(fallback).unwrap_or_default());
    }
    out.push_str(&template[at..]);
    out
}

/// Required parameters with nothing to fill them, so the caller can ask rather
/// than sending a prompt with a hole in it.
pub fn missing_required(params: &[RunParam], values: &Value) -> Vec<String> {
    params
        .iter()
        .filter(|p| p.required)
        .filter(|p| {
            supplied(values, &p.name).unwrap_or_default().is_empty() && p.default.as_deref().unwrap_or("").is_empty()
        })
        .map(|p| p.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(name: &str, default: Option<&str>, required: bool) -> RunParam {
        RunParam {
            name: name.into(),
            label: None,
            description: None,
            default: default.map(str::to_string),
            required,
        }
    }

    #[test]
    fn every_blank_becomes_a_parameter_and_declared_ones_are_kept() {
        let declared = vec![p("tone", Some("brief"), false)];
        let got = with_blanks("Notes for {{version}} in a {{tone}} tone, {{version}} again", declared);
        assert_eq!(got, vec![p("tone", Some("brief"), false), p("version", None, true)]);
        assert_eq!(with_blanks("no blanks", vec![]), vec![]);
    }

    #[test]
    fn placeholders_are_found_once_each_in_order() {
        assert_eq!(
            placeholders("{{repo}} for {{audience}}, again for {{repo}}"),
            vec!["repo", "audience"]
        );
        assert_eq!(placeholders("no params here"), Vec::<String>::new());
        // An unclosed placeholder is text, not a parse error.
        assert_eq!(placeholders("{{oops"), Vec::<String>::new());
        assert_eq!(placeholders("{{ padded }}"), vec!["padded"]);
    }

    #[test]
    fn values_replace_every_occurrence() {
        let params = vec![p("repo", None, false)];
        let out = render("{{repo}} and {{repo}}", &params, &json!({ "repo": "multizone" }));
        assert_eq!(out, "multizone and multizone");
    }

    #[test]
    fn a_default_fills_what_was_left_blank() {
        let params = vec![p("audience", Some("the team"), false)];
        assert_eq!(render("for {{audience}}", &params, &json!({})), "for the team");
        // An explicitly empty value is not a value — fall back rather than
        // sending a prompt with a hole where a default was offered.
        assert_eq!(
            render("for {{audience}}", &params, &json!({ "audience": "" })),
            "for the team"
        );
        assert_eq!(
            render("for {{audience}}", &params, &json!({ "audience": "the board" })),
            "for the board"
        );
    }

    /// A prompt that reaches the model with `{{repo}}` still in it is worse
    /// than one with a gap: the model tries to interpret the scaffolding.
    #[test]
    fn an_unfilled_placeholder_leaves_a_gap_not_scaffolding() {
        let out = render("summarise {{repo}} now", &[], &json!({}));
        assert_eq!(out, "summarise  now");
        assert!(!out.contains("{{"));
    }

    #[test]
    fn padding_inside_the_braces_still_substitutes() {
        let out = render("{{ repo }}", &[], &json!({ "repo": "x" }));
        assert_eq!(out, "x");
        // Any padding `placeholders` reports as the name is replaced as the name.
        assert_eq!(render("{{  repo}}|{{repo   }}", &[], &json!({ "repo": "x" })), "x|x");
    }

    /// A value is sent as typed: one that looks like a placeholder isn't filled
    /// in again, and the API's numbers and yes/no count as values.
    #[test]
    fn values_are_taken_as_typed_and_numbers_count() {
        let params = vec![p("a", None, false), p("b", None, false), p("n", None, true)];
        let values = json!({ "a": "{{b}}", "b": "X", "n": 5 });
        assert_eq!(render("{{a}} {{b}} {{n}} {{}} é{{x", &params, &values), "{{b}} X 5 {{}} é{{x");
        assert!(missing_required(&params, &values).is_empty());
        assert_eq!(render("{{t}}", &[], &json!({ "t": true })), "true");
    }

    #[test]
    fn required_params_are_reported_when_there_is_nothing_to_fill_them() {
        let params = vec![p("repo", None, true), p("who", Some("us"), true), p("opt", None, false)];
        assert_eq!(missing_required(&params, &json!({})), vec!["repo"]);
        assert!(missing_required(&params, &json!({ "repo": "multizone" })).is_empty());
        assert_eq!(missing_required(&params, &json!({ "repo": "" })), vec!["repo"]);
    }

    #[test]
    fn params_are_kept_one_per_name() {
        let kept = clean_params(vec![p("a", Some("1"), false), p(" a ", None, true), p("  ", None, false), p(" b", None, false)]);
        assert_eq!(kept.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
        assert!(missing_required(&kept, &json!({})).is_empty());
    }

    /// A corrupted params column must not take the template down with it.
    #[test]
    fn a_run_with_unreadable_params_still_has_its_prompt() {
        let run = SavedRun {
            id: "r1".into(),
            name: "Weekly".into(),
            description: None,
            template: "do the thing".into(),
            params_json: "not json".into(),
            zone_id: None,
            created_at: 0,
            updated_at: 0,
        };
        assert!(run.params().is_empty());
        assert_eq!(run.template, "do the thing");
    }
}
