//! `consult_lead`: leader and worker mode, option A (docs/LEADER_WORKER.md).
//!
//! Off unless a zone names a lead in its tool config (`"lead": {providerId?,
//! model?, maxConsults?}`). The worker then gets this tool and calls it after
//! writing a plan and before its final answer; the turn also calls it by itself
//! when the loop guard warns. The lead gets a bounded packet (the task, the plan
//! or the current diff, the last test output, the loop-guard note) and answers
//! in a few lines. Its answer is advice only: the tool's result in the worker's
//! own turn, never a reset. What each consult cost rides in its result, so a
//! benchmark sums a turn's lead spend from the transcript.

use crate::db::models::Zone;
use crate::error::{AppError, AppResult};
use crate::llm::client::LlmClient;
use crate::llm::types::{ChatMessage, ChatRequest, ContentPart, MessageContent, Tool, ToolFunction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub const NAME: &str = "consult_lead";
pub const DEFAULT_MAX: u32 = 4;
/// Characters each part of the packet may take.
const PART: usize = 4000;

/// A zone's lead. No provider is the zone's own; no model is that provider's
/// default model (the zone's model when it has none).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LeadSetting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_consults: Option<u32>,
}

impl LeadSetting {
    pub fn max(&self) -> u32 {
        self.max_consults.unwrap_or(DEFAULT_MAX)
    }
}

/// The zone's lead, when its tool config names one.
pub fn setting(tool_config: &str) -> Option<LeadSetting> {
    let v: Value = serde_json::from_str(tool_config).ok()?;
    serde_json::from_value(v.get("lead")?.clone()).ok()
}

/// Refuse a zone's `lead` that is the wrong shape or names no provider.
pub async fn check(db: impl sqlx::SqliteExecutor<'_>, tool_config: &str) -> Result<(), String> {
    let Some(raw) = serde_json::from_str::<Value>(tool_config).ok().and_then(|v| v.get("lead").cloned()) else {
        return Ok(());
    };
    if raw.is_null() {
        return Ok(());
    }
    let s: LeadSetting = serde_json::from_value(raw).map_err(|e| {
        format!("toolConfig.lead: {e}. Shape: {{\"providerId\"?: id from GET /api/providers, \"model\"?: string, \"maxConsults\"?: number (default {DEFAULT_MAX})}}")
    })?;
    if let Some(pid) = s.provider_id.as_deref().filter(|p| !p.trim().is_empty()) {
        let found: Option<String> = sqlx::query_scalar("SELECT id FROM providers WHERE id = ?1")
            .bind(pid)
            .fetch_optional(db)
            .await
            .map_err(|e| e.to_string())?;
        if found.is_none() {
            return Err(format!("toolConfig.lead.providerId: no provider `{pid}` (GET /api/providers)"));
        }
    }
    Ok(())
}

/// What a consult cost from `modelPrices` (dollars per million tokens), when the
/// provider did not say and the model has a price.
pub(crate) fn priced(prices: &Value, model: &str, input: i64, cached: i64, (writes, writes_1h): (i64, i64), output: i64) -> Option<f64> {
    let p = &prices[model];
    let num = |k: &str| p[k].as_f64().filter(|n| *n >= 0.0);
    let (pi, po) = (num("input")?, num("output")?);
    let pc = num("cachedInput").unwrap_or(pi);
    // Cache writes cost more than input (as in usage_history): 1.25× for 5 minutes, 2× for an hour, unless priced.
    let (w5, w1h) = (num("cacheWrite").unwrap_or(pi * 1.25), num("cacheWrite1h").unwrap_or(pi * 2.0));
    let plain = (input - cached - writes).max(0) as f64;
    Some((plain * pi + cached as f64 * pc + (writes - writes_1h).max(0) as f64 * w5 + writes_1h as f64 * w1h + output as f64 * po) / 1e6)
}

/// The plain answer once a turn has used its consults.
pub fn refusal(done: u32, s: &LeadSetting) -> Option<String> {
    (done >= s.max()).then(|| json!({ "error": "lead budget for this turn used up; carry on" }).to_string())
}

/// The tool, for a zone with a lead.
pub fn offer(tool_config: &str) -> Option<Tool> {
    setting(tool_config)?;
    Some(Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: NAME.into(),
            description: "Check in with your lead, a stronger model, and get a few lines of advice \
                          (go on, fix X, or try Y). Call it once after you have written your plan, \
                          and once before your final answer. It sees the task, your plan or the \
                          current diff, and the last test output, not this conversation."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "point": { "type": "string", "enum": ["plan", "final", "stuck"], "description": "Where you are." },
                    "question": { "type": "string", "description": "What you want checked, in a sentence or two." },
                    "plan": { "type": "string", "description": "Your plan, or your answer so far." }
                },
                "required": ["point", "question"]
            }),
        },
    })
}

fn text_of(m: &ChatMessage) -> String {
    match &m.content {
        Some(MessageContent::Text(t)) => t.clone(),
        Some(MessageContent::Parts(p)) => p
            .iter()
            .filter_map(|p| match p {
                ContentPart::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        None => String::new(),
    }
}

/// The last thing a shell-like tool printed this conversation, clipped to its tail.
pub fn last_test_output(messages: &[ChatMessage]) -> Option<String> {
    let mut names = std::collections::HashMap::new();
    for m in messages {
        for tc in m.tool_calls.iter().flatten() {
            names.insert(tc.id.clone(), tc.function.name.clone());
        }
    }
    let out = messages.iter().rev().find(|m| {
        m.role == "tool"
            && m.tool_call_id.as_ref().and_then(|id| names.get(id)).is_some_and(|n| {
                matches!(n.as_str(), "bash" | "execute_code" | "wsl_exec" | "terminal_read")
            })
    })?;
    let t = text_of(out);
    let skip = t.chars().count().saturating_sub(PART);
    // The end is what matters; "[cut] …" is counted in, so that `clip` doesn't take it off again.
    Some(if skip == 0 { t } else { format!("[cut] …{}", t.chars().skip(skip + 7).collect::<String>()) })
}

fn clip(s: &str) -> String {
    crate::llm::repair::clip(s.trim(), PART)
}

/// What the lead reads: bounded, no transcript.
pub fn packet(task: &str, plan: Option<&str>, diff: Option<&str>, tests: Option<&str>, note: Option<&str>, question: &str) -> String {
    let mut p = format!("## Task\n{}\n", clip(task));
    for (head, body) in [("The worker's plan", plan), ("Current diff", diff), ("Last test output", tests), ("Loop guard", note)] {
        if let Some(b) = body.filter(|b| !b.trim().is_empty()) {
            p.push_str(&format!("\n## {head}\n{}\n", clip(b)));
        }
    }
    p.push_str(&format!("\n## The worker asks\n{}\n", clip(question)));
    p
}

const BRIEF: &str = "You are the lead for a worker model doing a coding task. Answer in at most five \
    lines: \"Go on.\", or what to fix, or what to try instead. Be specific. Do not write the code.";

pub(crate) async fn diff(dir: Option<&str>) -> Option<String> {
    let s = crate::compete::git(std::path::Path::new(dir?), &["diff", "HEAD"]).await.ok()?;
    (!s.trim().is_empty()).then_some(s)
}

async fn task(db: &SqlitePool, chat_id: &str) -> String {
    let raw: Option<String> = sqlx::query_scalar(
        "SELECT content FROM messages WHERE chat_id = ?1 AND role = 'user' ORDER BY created_at DESC LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    raw.map(|c| crate::commands::messages::assistant_text(&c)).unwrap_or_default()
}

/// One consult: ask the lead and return the tool result (JSON). Never fails the
/// turn: an error is the result.
#[allow(clippy::too_many_arguments)]
pub async fn consult(
    db: &SqlitePool,
    http: &reqwest::Client,
    chat_id: &str,
    zone: &Zone,
    project_dir: Option<&str>,
    messages: &[ChatMessage],
    args: &Value,
    note: Option<&str>,
) -> String {
    match ask(db, http, chat_id, zone, project_dir, messages, args, note).await {
        Ok(v) => v.to_string(),
        Err(e) => json!({ "error": format!("The lead did not answer: {e}") }).to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn ask(
    db: &SqlitePool,
    http: &reqwest::Client,
    chat_id: &str,
    zone: &Zone,
    project_dir: Option<&str>,
    messages: &[ChatMessage],
    args: &Value,
    note: Option<&str>,
) -> AppResult<Value> {
    let s = setting(&zone.tool_config).ok_or_else(|| AppError::Invalid("this zone has no lead".into()))?;
    let pid = s.provider_id.clone().or_else(|| zone.provider_id.clone()).ok_or_else(|| AppError::Invalid("no provider for the lead".into()))?;
    let provider = sqlx::query_as::<_, crate::db::models::Provider>(
        "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers WHERE id = ?1",
    )
    .bind(&pid)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("provider {pid}")))?;
    let model = s
        .model
        .clone()
        .or_else(|| s.provider_id.as_ref().and(provider.default_model.clone()))
        .filter(|m| !m.trim().is_empty())
        .unwrap_or_else(|| zone.model.clone());
    let point = args.get("point").and_then(Value::as_str).unwrap_or("check").to_string();
    let question = args.get("question").and_then(Value::as_str).unwrap_or("Am I on track?").to_string();
    let plan = args.get("plan").and_then(Value::as_str);
    let diff = diff(project_dir).await;
    let tests = last_test_output(messages);
    let body = packet(&task(db, chat_id).await, plan, diff.as_deref(), tests.as_deref(), note, &question);
    let msg = |role: &str, text: String| ChatMessage {
        role: role.into(),
        content: Some(MessageContent::Text(text)),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        reasoning_content: None,
    };
    let req = ChatRequest {
        model: model.clone(),
        messages: vec![msg("system", BRIEF.into()), msg("user", body.clone())],
        temperature: None,
        max_tokens: Some(400),
        top_p: None,
        tools: None,
        tool_choice: None,
        reasoning_effort: None,
        chat_template_kwargs: None,
        thinking_extra: Default::default(),
        thinking_ask: None,
        stream_options: None,
        stream: false,
    };
    let measure = {
        let cpt = crate::llm::tokens::chars_per_token(db, &model).await;
        crate::llm::tokens::measure_request(&req, cpt)
    };
    let client = LlmClient::new(http, &provider.base_url, provider.api_key.as_deref()).for_chat(chat_id);
    let resp = crate::commands::chats::request_quietly(&client, req).await?;
    // The lead's spend lands in the chat's usage and the usage history, on the lead's provider and model.
    crate::llm::tokens::record_request_on(db, chat_id, Some(&zone.id), &pid, &model, &measure, resp.usage.as_ref()).await;
    let answer = resp.choices.first().map(|c| text_of(&c.message)).unwrap_or_default();
    let answer = crate::llm::thinking::strip_thinking_of_reply(&answer).trim().to_string();
    let usage = resp.usage.unwrap_or_default();
    let prices = crate::limit_resume::app_setting(db, "modelPrices").await;
    let cost = usage.cost.or_else(|| priced(&prices, &model, usage.prompt_tokens, usage.cached_prompt_tokens(), usage.cache_write_tokens(), usage.completion_tokens));
    Ok(answered(
        &answer,
        json!({
            "lead": format!("{} · {model}", provider.name),
            "point": point,
            "question": question,
            "packetChars": body.chars().count(),
            "usage": { "promptTokens": usage.prompt_tokens, "completionTokens": usage.completion_tokens, "costUsd": cost },
        }),
    ))
}

/// The result with the lead's words, or as a failed consult when it sent none: silence is not a "Go on."
fn answered(answer: &str, mut result: Value) -> Value {
    if answer.is_empty() {
        result["error"] = "The lead did not answer: it sent back no text.".into();
    } else {
        result["answer"] = answer.into();
        result["advice"] = "Advice from your lead. Weigh it and carry on with your turn.".into();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_lead_is_a_failed_consult_not_a_go_on() {
        let none = answered("", json!({ "usage": {} }));
        assert!(none["error"].as_str().unwrap().starts_with("The lead did not answer"));
        assert!(none.get("answer").is_none() && none.get("advice").is_none() && none.get("usage").is_some());
        assert!(!none.to_string().contains("Go on"));
        let some = answered("Fix the test.", json!({}));
        assert!(some["answer"] == "Fix the test." && some.get("error").is_none());
    }

    #[test]
    fn setting_reads_the_zone_config() {
        assert_eq!(setting("{}"), None);
        let s = setting(r#"{"lead":{"model":"opus","maxConsults":2}}"#).unwrap();
        assert_eq!((s.model.as_deref(), s.max()), (Some("opus"), 2));
        assert_eq!(setting(r#"{"lead":{}}"#).unwrap().max(), DEFAULT_MAX);
        assert!(offer(r#"{"lead":{}}"#).is_some() && offer("{}").is_none());
    }

    #[test]
    fn the_cap_refuses_plainly() {
        let s = setting(r#"{"lead":{"maxConsults":2}}"#).unwrap();
        assert!(refusal(1, &s).is_none());
        assert!(refusal(2, &s).unwrap().contains("lead budget for this turn used up; carry on"));
        assert!(refusal(DEFAULT_MAX - 1, &LeadSetting::default()).is_none() && refusal(DEFAULT_MAX, &LeadSetting::default()).is_some());
    }

    #[test]
    fn a_consult_is_priced_when_unreported() {
        let p = json!({"m": {"input": 3.0, "cachedInput": 0.3, "output": 15.0}});
        let c = priced(&p, "m", 1_000_000, 500_000, (0, 0), 100_000).unwrap();
        assert!((c - (1.5 + 0.15 + 1.5)).abs() < 1e-9);
        assert!(priced(&p, "other", 1, 0, (0, 0), 1).is_none());
        // 200k written (50k of them for an hour): 150k at 1.25×, 50k at 2×, the other 300k plain.
        let w = priced(&p, "m", 1_000_000, 500_000, (200_000, 50_000), 0).unwrap();
        assert!((w - (0.15 + 0.9 + 150_000.0 * 3.75e-6 + 50_000.0 * 6e-6)).abs() < 1e-9, "{w}");
    }

    #[test]
    fn packet_is_bounded_and_skips_empty_parts() {
        let long = "x".repeat(PART * 3);
        let p = packet(&long, Some(""), Some(&long), None, Some("looping"), "ok?");
        assert!(p.chars().count() < PART * 2 + 200, "{}", p.len());
        assert!(!p.contains("worker's plan") && p.contains("Loop guard") && p.contains("ok?"));
    }

    #[test]
    fn last_test_output_finds_the_shell_result() {
        let call = |id: &str, name: &str| ChatMessage {
            role: "assistant".into(),
            content: None,
            tool_calls: Some(vec![crate::llm::types::ToolCall {
                id: id.into(),
                call_type: "function".into(),
                function: crate::llm::types::FunctionCall { name: name.into(), arguments: "{}".into() },
                replay: None,
            }]),
            tool_call_id: None,
            name: None,
            reasoning_content: None,
        };
        let res = |id: &str, t: &str| ChatMessage {
            role: "tool".into(),
            content: Some(MessageContent::Text(t.into())),
            tool_calls: None,
            tool_call_id: Some(id.into()),
            name: None,
            reasoning_content: None,
        };
        let m = vec![call("a", "bash"), res("a", "1 failed"), call("b", "read"), res("b", "file")];
        assert_eq!(last_test_output(&m).as_deref(), Some("1 failed"));
        assert_eq!(last_test_output(&m[2..]), None);
    }
}
