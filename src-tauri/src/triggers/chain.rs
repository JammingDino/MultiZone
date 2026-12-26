//! Chains (docs/TRIGGERS.md): a step's condition, the retry schedule and the
//! prompt for the model-judged condition. Pure, so the tests reach it.
//!
//! A step is `{type: run|approval|split, ..., if?: {type, text|question, step?}}`; how they follow each other is in `flow`.
//! Step numbers count the trigger's own run as 1, so `steps[0]` is step 2.

use serde_json::Value;

/// After the run; splits don't count (they cost at most one yes or no), and there may be as many of them again.
pub const MAX_STEPS: usize = 8;
pub const MAX_RETRIES: i64 = 5;

/// Seconds to wait before retry `n` (1 is the first): the base, then double, at most an hour.
pub fn retry_delay_secs(base: i64, retry: u32) -> i64 {
    base.clamp(1, 3600).saturating_mul(1i64 << retry.saturating_sub(1).min(12)).min(3600)
}

/// "Only if the answer contains / doesn't contain `needle`", ignoring case.
pub fn text_holds(kind: &str, needle: &str, answer: &str) -> bool {
    // Korean written in parts is the same words as typed whole.
    let as_typed = |s: &str| crate::util::names::hangul(&s.to_lowercase())[2].clone();
    let has = as_typed(answer).contains(&as_typed(needle.trim()));
    if kind == "notContains" { !has } else { has }
}

/// What the cheap model is asked for "only if the model says yes to: …".
pub fn model_prompt(question: &str, answer: &str) -> String {
    let text: String = answer.chars().take(8000).collect();
    format!("Answer with one word, yes or no.\n\nQuestion: {}\n\nText:\n{text}\n\n[trigger-condition]", question.trim())
}

/// Yes or no out of a model's reply; None when it says neither.
pub fn parse_yes(reply: &str) -> Option<bool> {
    let reply = crate::llm::thinking::strip_thinking_blocks(reply);
    let word: String = reply.trim().trim_start_matches(|c: char| !c.is_alphanumeric()).chars().take_while(|c| c.is_alphanumeric()).collect();
    match word.to_lowercase().as_str() {
        "yes" | "y" | "true" => Some(true),
        "no" | "n" | "false" => Some(false),
        _ => None,
    }
}

/// Check the `steps` of a trigger: kinds, conditions, retries, how they are joined. What is only missing (a prompt not
/// written yet) is `flow::missing`'s to say: it can be saved, not switched on.
pub fn check_steps(steps: &[Value]) -> Result<(), String> {
    let splits = steps.iter().filter(|s| s["type"] == "split").count();
    if steps.len() - splits > MAX_STEPS || splits > MAX_STEPS {
        return Err(format!("At most {MAX_STEPS} steps after the run."));
    }
    for (i, s) in steps.iter().enumerate() {
        if !matches!(s["type"].as_str(), Some("approval" | "run" | "split")) {
            return Err("A step's type is approval, run or split.".into());
        }
        if !s["ask"].is_null() && !(s["ask"].is_string() && s["type"] == "run") {
            return Err("A step's ask is the words it asks you with before it runs; only a run step has one.".into());
        }
        if !s["retries"].is_null() && !s["retries"].as_i64().is_some_and(|r| (0..=MAX_RETRIES).contains(&r)) {
            return Err(format!("A step's retries is 0 to {MAX_RETRIES}."));
        }
        let c = &s["if"];
        if c.is_null() {
            continue;
        }
        if !matches!(c["type"].as_str(), Some("contains" | "notContains" | "model")) {
            return Err("A condition's type is contains, notContains or model.".into());
        }
        // Only what came before has answered: step numbers start at 1 (the trigger's run), 0 is what set it off.
        if !c["step"].is_null() && !c["step"].as_u64().is_some_and(|n| (n as usize) <= i + 1) {
            return Err(format!("Step {}'s condition can look at steps 1 to {}, or 0 for what set it off.", i + 2, i + 1));
        }
    }
    super::flow::check_links(steps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn retries_back_off_by_doubling_to_an_hour() {
        let d: Vec<i64> = (1..=5).map(|n| retry_delay_secs(30, n)).collect();
        assert_eq!(d, [30, 60, 120, 240, 480]);
        assert_eq!(retry_delay_secs(0, 1), 1, "never zero");
        assert_eq!(retry_delay_secs(2000, 3), 3600, "capped at an hour");
        assert_eq!(retry_delay_secs(30, 99), 3600);
    }

    #[test]
    fn text_conditions_ignore_case() {
        assert!(text_holds("contains", " URGENT ", "This is urgent, call now"));
        assert!(!text_holds("contains", "urgent", "all quiet"));
        assert!(text_holds("notContains", "urgent", "all quiet"));
        assert!(!text_holds("notContains", "urgent", "Urgent!"));
    }

    #[test]
    fn a_models_yes_or_no_is_read_past_noise() {
        for (r, want) in [("Yes", Some(true)), ("  yes.", Some(true)), ("**No**", Some(false)), ("<think>hmm yes</think>\nNo, it is not", Some(false)), ("Maybe", None), ("", None)] {
            assert_eq!(parse_yes(r), want, "{r:?}");
        }
        assert!(model_prompt("is it urgent?", "x").contains("[trigger-condition]"));
    }

    #[test]
    fn steps_are_checked() {
        let ok = [json!({ "type": "run", "prompt": "p", "retries": 2, "if": { "type": "contains", "text": "x" } }), json!({ "type": "approval", "if": { "type": "model", "question": "q", "step": 2 } })];
        assert!(check_steps(&ok).is_ok());
        assert!(check_steps(&[json!({ "type": "run", "prompt": "p", "ask": 1 })]).is_err(), "asks in words");
        assert!(crate::triggers::flow::missing("p", &[json!({ "type": "run", "prompt": "p", "if": { "type": "contains" } })]).is_some(), "needs text");
        assert!(check_steps(&[json!({ "type": "run", "prompt": "p", "if": { "type": "sometimes", "text": "x" } })]).is_err());
        assert!(check_steps(&[json!({ "type": "run", "prompt": "p", "if": { "type": "contains", "text": "x", "step": 2 } })]).is_err(), "can't look ahead");
        assert!(check_steps(&[json!({ "type": "run", "prompt": "p", "retries": 9 })]).is_err());
        assert!(check_steps(&vec![json!({ "type": "approval" }); MAX_STEPS + 1]).is_err());
    }
}
