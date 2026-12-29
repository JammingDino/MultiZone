//! Thinking, per model (0.17.9).
//!
//! Two things live here. The first is the older one: helpers for the inline
//! `<think>` / `<thinking>` / `<reasoning>` tags that some models (Gemma, Qwen
//! QwQ, DeepSeek distills) emit inside the regular `content` stream. Providers
//! that split thinking into a separate `reasoning_content` field handle this at
//! the protocol layer and don't go through those helpers.
//!
//! The second is [`profile`]: how to *ask* a given model to think, or not.
//! There is no portable switch. OpenAI's reasoning models and most hosted
//! gateways read `reasoning_effort`; local servers (vLLM, SGLang, llama.cpp,
//! LM Studio) hand `chat_template_kwargs: {enable_thinking}` to the chat
//! template, which is how Qwen3 and the DeepSeek distills are turned on and
//! off; Gemma thinks inline and takes no parameter at all; QwQ and R1 think
//! whether asked or not; and gpt-4o has nothing to turn on — OpenAI answers
//! `reasoning_effort` on it with a 400. Until now every zone with thinking on
//! sent `reasoning_effort: "medium"` to whatever model it named, which was
//! right for one of those families and wrong, sometimes fatally, for the rest.
//!
//! The profile is a best first guess, not a promise: model names are free text
//! and providers change. So the client treats a rejected request that carried
//! thinking fields as evidence, retries without them, and remembers (see
//! `LlmClient::chat_stream_once`). The guess only has to be right often enough
//! that the retry is rare.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// The knob a model exposes for its reasoning, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    /// `reasoning_effort` with a level. OpenAI o-series/gpt-5/gpt-oss, Claude
    /// and Gemini through OpenAI-compatible gateways, Grok's mini models.
    Effort,
    /// `reasoning: {"effort": level}` — OpenRouter's shape, and the one several
    /// routers copied (0.18.1).
    ReasoningObject,
    /// `thinking: {"type": "enabled" | "disabled"}` — GLM on Z.ai, DeepSeek and
    /// Kimi on the hosts that expose a switch (0.18.1).
    ThinkingObject,
    /// A top-level `enable_thinking: bool` — DashScope and SiliconFlow's Qwen
    /// (0.18.1).
    EnableThinking,
    /// `chat_template_kwargs: {"enable_thinking": bool}` — a local server's
    /// chat template decides. Qwen3, DeepSeek distills, GLM, Nemotron.
    Toggle,
    /// Thinks inline in `<think>` tags with no parameter to speak of. Gemma.
    Inline,
    /// Reasons whether or not it is asked (QwQ, R1, Magistral): nothing is
    /// sent, and the switch only decides whether the thinking is shown.
    Always,
    /// Has no reasoning mode at all. Nothing is sent, the switch is inert.
    None,
    /// `thinking: {"type": "enabled", "budget_tokens": n}` — Anthropic's
    /// OpenAI-compatible endpoint, which ignores `reasoning_effort`. The level
    /// picks the budget (0.24).
    Budget,
}

/// Every effort name a profile may offer, lowest first (0.24). Detected levels
/// are mapped onto these, so a level is always one of a known set.
pub const LADDER: &[&str] = &["none", "minimal", "low", "medium", "high", "xhigh", "max"];

fn ladder_name(s: &str) -> Option<&'static str> {
    LADDER.iter().copied().find(|l| l.eq_ignore_ascii_case(s.trim()))
}

/// The thinking budget a level asks Anthropic for.
fn budget_for(level: &str) -> i64 {
    match level {
        "none" | "minimal" | "low" => 2048,
        "medium" => 8192,
        _ => 16384,
    }
}

/// How to talk to one model about thinking, as the zone editor shows it and
/// the request builder applies it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// Human name of the family the model was matched to, for the editor.
    pub family: &'static str,
    pub control: Control,
    /// Effort levels the model accepts, in ascending order; empty unless
    /// `control` is `Effort`.
    pub levels: Vec<&'static str>,
    /// Whether "off" can actually be expressed to this model.
    pub can_disable: bool,
    /// One line for the editor: what the switch will do for this model.
    pub note: String,
}

/// The request fields that carry a decision, ready to drop into `ChatRequest`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Controls {
    pub reasoning_effort: Option<String>,
    pub chat_template_kwargs: Option<Value>,
    /// Other top-level fields: `reasoning`, `thinking`, `enable_thinking`.
    pub extra: Map<String, Value>,
    /// Watch the content stream for inline `<think>` tags and split them out.
    pub parse_inline: bool,
    /// The model thinks for this request, being asked to or because it always does.
    pub thinks: bool,
    /// Set when the shape was a guess the client may swap for the next one in
    /// [`FALLBACK_CHAIN`], or leave out, if the provider refuses it.
    pub ask: Option<Ask>,
    /// A thinking budget must sit below `max_tokens`; the request raises
    /// `max_tokens` to at least this when one is sent.
    pub max_tokens_floor: Option<i64>,
}

/// What a zone asked for, kept so a refused shape can be re-expressed.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub enabled: bool,
    pub level: String,
    pub style: Control,
    /// The effort that says "off" to this model; none: nothing is sent.
    pub off: Option<&'static str>,
}

/// The hosted shapes, in the order a refusal walks them (0.18.1). Every one
/// is some gateway's native dialect, and a gateway that does not understand a
/// field usually says so with a 400 — which is what lets the client move on
/// instead of giving up on thinking altogether.
pub const FALLBACK_CHAIN: &[Control] =
    &[Control::Effort, Control::ReasoningObject, Control::ThinkingObject, Control::EnableThinking];

/// Evidence beyond the name: the user's per-model choice, what the provider
/// itself reports, and whether the models.dev catalogue lists the model as a
/// reasoning model.
#[derive(Debug, Clone, Default)]
pub struct Hint {
    pub control: Option<Control>,
    pub detected: Option<Detected>,
    pub catalog_reasoning: Option<bool>,
}

/// What the provider (or the CLI) said about one model's reasoning (0.24).
/// `None` fields keep what the name guess had.
#[derive(Debug, Clone, PartialEq)]
pub struct Detected {
    pub family: &'static str,
    pub control: Option<Control>,
    pub levels: Option<Vec<&'static str>>,
    pub can_disable: Option<bool>,
    pub note: String,
}

/// Is this base URL a server on this machine or LAN, rather than a hosted API?
/// Local servers are the ones that read `chat_template_kwargs`.
pub fn is_local_server(base_url: &str) -> bool {
    crate::llm::context_window::is_private_host(base_url)
}

/// Work out the family and its knob from a model name and where it is served,
/// corrected by what the user chose and what the catalogue says.
pub fn profile_with(model: &str, base_url: &str, hint: &Hint) -> Profile {
    let mut p = guess(model, base_url);
    if let Some(control) = hint.control {
        p.control = control;
        p.levels = match control {
            Control::Effort | Control::ReasoningObject | Control::Budget if p.levels.is_empty() => {
                vec!["low", "medium", "high"]
            }
            Control::Effort | Control::ReasoningObject | Control::Budget => p.levels,
            _ => vec![],
        };
        p.can_disable = !matches!(control, Control::Always | Control::None | Control::Inline);
        p.note = format!("Set by you: {}.", describe(control));
        return p;
    }
    // What the provider reports beats what the name suggests.
    if let Some(d) = &hint.detected {
        p.family = d.family;
        if let Some(c) = d.control {
            p.control = c;
        }
        if let Some(l) = &d.levels {
            p.levels = l.clone();
        }
        if let Some(cd) = d.can_disable {
            p.can_disable = cd;
        }
        if !matches!(p.control, Control::Effort | Control::ReasoningObject | Control::Budget) {
            p.levels.clear();
        }
        p.note = d.note.clone();
        return p;
    }
    // An unrecognised model is the case the catalogue can settle: it knows
    // most gateway models by id, and whether they reason.
    if p.family == "hosted model" {
        match hint.catalog_reasoning {
            Some(false) => {
                p.control = Control::None;
                p.levels = vec![];
                p.note = "The models.dev catalogue lists this model as not reasoning; nothing is sent.".into();
            }
            Some(true) => {
                p.family = "reasoning model";
                p.note = "The models.dev catalogue lists this as a reasoning model. Asked as reasoning_effort first; a gateway that refuses it is tried with the other common shapes.".into();
            }
            None => {}
        }
    }
    p
}

/// The version in an OpenAI GPT name ("gpt-5.4-mini" is 5.4), lowercase and without a vendor; 0.0 for any other name.
pub fn gpt_version(name: &str) -> (u32, u32) {
    let version = name.strip_prefix("gpt-").and_then(|v| v.split(['-', '_', ':', '@']).next()).unwrap_or("");
    let mut parts = version.split('.').map(|n| n.parse().ok());
    match (parts.next().flatten(), parts.next()) {
        (Some(35), None) => (3, 5), // Azure's name for 3.5
        (Some(major), None) => (major, 0),
        (Some(major), Some(Some(minor))) => (major, minor),
        _ => (0, 0),
    }
}

/// The efforts a GPT-5 or later takes, and the one that says "off": `none`, or the least it has. From each model's page
/// under https://developers.openai.com/api/docs/models and https://developers.openai.com/api/docs/guides/reasoning.
fn gpt_efforts(name: &str) -> (Vec<&'static str>, &'static str) {
    let v = name.rfind("gpt-").map_or((0, 0), |at| gpt_version(&name[at..]));
    let word = |w: &str| name.split(['-', '_', '/', ':']).any(|x| x == w);
    if word("pro") {
        return if v < (5, 2) { (vec!["high"], "high") } else { (vec!["medium", "high", "xhigh"], "medium") };
    }
    if v < (5, 1) && !word("codex") {
        return (vec!["minimal", "low", "medium", "high"], "minimal");
    }
    let mut levels = vec!["low", "medium", "high"];
    if v >= (5, 2) {
        levels.push("xhigh");
    }
    if v >= (5, 6) && !word("codex") {
        levels.push("max");
    }
    let always = word("codex") || word("astra") || word("sol") && v >= (6, 1);
    (levels, if always { "low" } else { "none" })
}

/// What a shape sends, for the editor's note.
fn describe(control: Control) -> &'static str {
    match control {
        Control::Effort => "sent as reasoning_effort",
        Control::ReasoningObject => "sent as reasoning: {effort}",
        Control::ThinkingObject => "sent as thinking: {type: enabled/disabled}",
        Control::EnableThinking => "sent as enable_thinking",
        Control::Toggle => "sent as chat_template_kwargs.enable_thinking",
        Control::Inline => "read from inline <think> tags, nothing sent",
        Control::Always => "the model always reasons, nothing sent",
        Control::None => "nothing is sent",
        Control::Budget => "sent as thinking: {type: enabled, budget_tokens}",
    }
}

fn guess(model: &str, base_url: &str) -> Profile {
    let m = model.to_lowercase();
    // Gateways prefix a vendor ("openai/gpt-5", "anthropic/claude-…"); the
    // last path segment is the model that decides.
    let leaf = m.rsplit('/').next().unwrap_or(&m).to_string();
    let local = is_local_server(base_url);
    let has = |needle: &str| m.contains(needle);
    let levels3 = vec!["low", "medium", "high"];
    let gpt5 = m.rfind("gpt-").is_some_and(|at| gpt_version(&m[at..]) >= (5, 0));

    let p = |family: &'static str, control: Control, levels: Vec<&'static str>, can_disable: bool, note: String| Profile {
        family,
        control,
        levels,
        can_disable,
        note,
    };

    // Its model names (opus, sonnet, haiku) say nothing; the provider does.
    let cli = base_url.trim().trim_end_matches('/').to_lowercase();
    if cli == "cli://claude" {
        return p("Claude Code", Control::Effort, vec!["low", "medium", "high", "xhigh", "max"], true,
            "Sent to Claude Code as --effort. Off sends nothing, and Claude Code uses its own default.".into());
    }
    if cli == "cli://codex" {
        return p("Codex", Control::Effort, vec!["minimal", "low", "medium", "high", "xhigh"], true,
            "Sent to Codex as model_reasoning_effort. Off sends nothing, and Codex uses its own default.".into());
    }
    if has("claude") && crate::llm::context_window::host_of(base_url) == "api.anthropic.com" {
        return anthropic_by_name(&m);
    }
    if has("gemma") {
        return p("Gemma", Control::Inline, vec![], false,
            "Gemma thinks inline in <think> tags and takes no parameter; the switch decides whether that is shown as a step.".into());
    }
    if has("gpt-oss") {
        return p("gpt-oss", Control::Effort, levels3, false,
            "gpt-oss always reasons; the level sets how much (sent as reasoning_effort). Off sends 'low'.".into());
    }
    if has("gpt-4") || has("gpt-3.5") || has("chatgpt") || gpt5 && leaf.contains("-chat") {
        return p("GPT-4 class", Control::None, vec![], true,
            "This model has no reasoning mode; nothing is sent and the switch is ignored.".into());
    }
    if gpt5 || has("codex") {
        let (levels, off) = gpt_efforts(&m);
        let least = if off == "none" { "" } else { ", the least this model can do" };
        return p("GPT", Control::Effort, levels, true, format!("Sent as reasoning_effort. Off sends '{off}'{least}."));
    }
    if leaf.starts_with("o1") || leaf.starts_with("o3") || leaf.starts_with("o4") {
        return p("OpenAI o-series", Control::Effort, levels3, false,
            "Always reasons; the level is sent as reasoning_effort. Off sends nothing and the model uses its default.".into());
    }
    if has("claude") {
        return p("Claude", Control::Effort, levels3, true,
            "Extended thinking, asked for as reasoning_effort (Anthropic's and OpenRouter's OpenAI-compatible endpoints both read it). Off sends nothing: Claude does not think unless asked.".into());
    }
    if has("gemini") {
        // Gemini 2.5 Pro and Gemini 3 cannot disable thinking (https://ai.google.dev/gemini-api/docs/openai).
        if has("gemini-2.5-pro") || has("gemini-3") {
            return p("Gemini (always-thinking)", Control::Effort, levels3, false,
                "Sent as reasoning_effort; this model cannot turn thinking off, so off sends nothing.".into());
        }
        return p("Gemini", Control::Effort, levels3, true,
            "Sent as reasoning_effort; off sends 'none' (2.5 Flash honours it).".into());
    }
    if has("grok") {
        return p("Grok", Control::Effort, vec!["low", "high"], false,
            "Grok's mini models take reasoning_effort low or high (medium is sent as high); the larger ones reason regardless and the field is dropped if refused.".into());
    }
    if has("qwq") || has("r1") || has("magistral") || has("-thinking") || has("reasoner") {
        return p("always-reasoning", Control::Always, vec![], false,
            "This model reasons whether or not it is asked; nothing is sent, and the switch decides whether the thinking is shown.".into());
    }
    if has("qwen") || has("deepseek") || has("glm") || has("nemotron") || has("smollm") || has("exaone") {
        return if local {
            p("Qwen/DeepSeek class (local)", Control::Toggle, vec![], true,
                "Switched with enable_thinking in chat_template_kwargs, which vLLM, SGLang, llama.cpp and LM Studio hand to the chat template.".into())
        } else {
            p("Qwen/DeepSeek class (hosted)", Control::Effort, levels3, true,
                "Hosted, so asked for as reasoning_effort; providers that reject it get the request again without it.".into())
        };
    }
    if local {
        p("local model", Control::Toggle, vec![], true,
            "Unrecognised model on a local server: switched with enable_thinking in chat_template_kwargs, which a template that does not read it ignores.".into())
    } else {
        p("hosted model", Control::Effort, levels3, true,
            "Unrecognised hosted model: asked as reasoning_effort first; a gateway that refuses it is tried with reasoning, thinking and enable_thinking in turn. If none works, set the parameter by hand.".into())
    }
}

/// Claude on Anthropic's own OpenAI-compatible endpoint, by name, for when its
/// model list does not answer. That endpoint ignores `reasoning_effort` and
/// takes only `thinking: {type: enabled, budget_tokens}`, which the newest
/// models refuse: the Claude 5 family thinks by default, and Opus 4.7/4.8 can
/// only think adaptively, which the endpoint does not accept.
fn anthropic_by_name(m: &str) -> Profile {
    let five = ["opus-5", "sonnet-5", "haiku-5", "fable", "mythos"].iter().any(|n| m.contains(n));
    if five {
        return Profile { family: "Claude (Anthropic)", control: Control::Always, levels: vec![], can_disable: false,
            note: "Thinks by default; Anthropic's OpenAI-compatible endpoint has no switch for it.".into() };
    }
    if m.contains("opus-4-7") || m.contains("opus-4-8") {
        return Profile { family: "Claude (Anthropic)", control: Control::None, levels: vec![], can_disable: true,
            note: "Thinking can't be turned on through Anthropic's OpenAI-compatible endpoint for this model.".into() };
    }
    Profile { family: "Claude (Anthropic)", control: Control::Budget, levels: vec!["low", "medium", "high"], can_disable: true,
        note: "Sent as a thinking budget (Anthropic's OpenAI-compatible endpoint ignores reasoning_effort).".into() }
}

/// [`controls_with`] with no hint: the tests' shorthand.
#[cfg(test)]
pub fn controls(model: &str, base_url: &str, enabled: bool, effort: &str) -> Controls {
    controls_with(model, base_url, enabled, effort, &Hint::default())
}

/// Turn a zone's switch and level into request fields for this model, with
/// the user's choice and the catalogue taken into account.
///
/// `effort` is the zone's level (`low`/`medium`/`high`); a level the model does
/// not offer is snapped to the nearest one it does. Only a guess carries an
/// [`Ask`]: a shape the user picked is theirs. A local server's switch has no
/// next shape: it mostly ignores what it does not read, and one that refuses it
/// is not sent it again.
pub fn controls_with(model: &str, base_url: &str, enabled: bool, effort: &str, hint: &Hint) -> Controls {
    let prof = profile_with(model, base_url, hint);
    let level = snap_level(&effort.trim().to_lowercase(), &prof.levels);
    let off = match prof.family {
        "gpt-oss" => Some("low"),
        "GPT" => Some(gpt_efforts(&model.to_lowercase()).1),
        "Gemini" | "Ollama" => Some("none"),
        _ => None,
    };
    let mut c = fields_for(prof.control, enabled, &level, off);
    let always = prof.control == Control::Always || !prof.can_disable && prof.control != Control::Inline;
    c.thinks = prof.control != Control::None && (enabled || always);
    let sends_something =
        c.reasoning_effort.is_some() || c.chat_template_kwargs.is_some() || !c.extra.is_empty();
    let guessed = match prof.control {
        // How to say it is a guess even where the server says that the model thinks.
        Control::Toggle => hint.control.is_none(),
        shape => hint.control.is_none() && hint.detected.is_none() && FALLBACK_CHAIN.contains(&shape),
    };
    if guessed && sends_something {
        c.ask = Some(Ask { enabled, level, style: prof.control, off });
    }
    c
}

/// The request fields one shape uses to say "think at this level" or "don't"; `off` as in [`Ask`].
pub fn fields_for(style: Control, enabled: bool, level: &str, off: Option<&'static str>) -> Controls {
    let mut c = Controls::default();
    match style {
        Control::Inline => c.parse_inline = enabled,
        Control::None | Control::Always => {}
        Control::Toggle => c.chat_template_kwargs = Some(json!({ "enable_thinking": enabled })),
        Control::Effort => {
            c.reasoning_effort = if enabled { Some(level) } else { off }.map(str::to_string);
        }
        Control::Budget => {
            if enabled {
                let budget = budget_for(level);
                c.extra.insert("thinking".into(), json!({ "type": "enabled", "budget_tokens": budget }));
                c.max_tokens_floor = Some(budget * 2);
            }
        }
        Control::ReasoningObject => {
            let v = if enabled { json!({ "effort": level }) } else { json!({ "enabled": false }) };
            c.extra.insert("reasoning".into(), v);
        }
        Control::ThinkingObject => {
            let t = if enabled { "enabled" } else { "disabled" };
            c.extra.insert("thinking".into(), json!({ "type": t }));
        }
        Control::EnableThinking => {
            c.extra.insert("enable_thinking".into(), json!(enabled));
        }
    }
    c
}

/// The shape to try after `style` was refused, if any is left.
pub fn next_style(style: Control) -> Option<Control> {
    let i = FALLBACK_CHAIN.iter().position(|c| *c == style)?;
    FALLBACK_CHAIN.get(i + 1).copied()
}

/// The nearest level a model offers to the one asked for, by rung on
/// [`LADDER`]; a tie goes up, and an unknown name counts as medium.
fn snap_level(asked: &str, levels: &[&str]) -> String {
    if levels.is_empty() {
        return "medium".into();
    }
    if levels.contains(&asked) {
        return asked.to_string();
    }
    let rank = |l: &str| LADDER.iter().position(|x| *x == l).unwrap_or(3) as i32;
    let a = rank(asked);
    levels
        .iter()
        .min_by_key(|l| ((rank(l) - a).abs(), -rank(l)))
        .map_or_else(|| "medium".into(), |l| l.to_string())
}

/// Does a provider's rejection name one of the thinking fields? Used to blame
/// the right field when a request carries several optional ones.
pub fn rejection_names_thinking(body: &str) -> bool {
    let b = body.to_lowercase();
    b.contains("reasoning_effort")
        || b.contains("reasoning.effort")
        || b.contains("chat_template_kwargs")
        || b.contains("enable_thinking")
        || b.contains("reasoning")
        || b.contains("thinking")
}

/// DeepSeek's thinking mode requires `reasoning_content` echoed back on tool-call
/// steps within the same turn (https://api-docs.deepseek.com/guides/thinking_mode).
pub fn needs_reasoning_replay(model: &str, base_url: &str) -> bool {
    let host = crate::llm::context_window::host_of(base_url);
    host == "api.deepseek.com"
        || host.ends_with(".deepseek.com")
        || model.to_lowercase().contains("deepseek")
}

// ── Detection (0.24) ─────────────────────────────────────────────────────────
//
// The name table above is a guess. Most servers can say for themselves whether
// a model reasons and how: OpenRouter's model list carries
// `supported_parameters`, Anthropic's carries `capabilities`, Ollama's
// `/api/show` lists `thinking`, LM Studio's `/api/v1/models` gives the
// reasoning options, and `claude --help` names its effort levels. Each answer
// is cached for an hour, misses included; nothing here is an error.

const DETECT_TTL: std::time::Duration = std::time::Duration::from_secs(60 * 60);
/// For a server of one's own that said nothing: it may have been starting.
const DETECT_AGAIN: std::time::Duration = std::time::Duration::from_secs(60);
const DETECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4);

fn detect_cache(
) -> &'static std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Option<Detected>)>> {
    static C: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Option<Detected>)>>,
    > = std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

fn probe_http() -> &'static reqwest::Client {
    static H: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    H.get_or_init(|| reqwest::Client::builder().timeout(DETECT_TIMEOUT).build().unwrap_or_default())
}

/// What the server behind `base_url` reports about `model`'s reasoning, if it
/// says anything.
pub async fn detect(base_url: &str, api_key: Option<&str>, model: &str) -> Option<Detected> {
    let key = format!("{}\u{0}{model}", base_url.trim_end_matches('/'));
    let own = is_local_server(base_url);
    if let Some(hit) = detect_cache()
        .lock()
        .ok()
        .and_then(|c| c.get(&key).filter(|(at, d)| at.elapsed() < if own && d.is_none() { DETECT_AGAIN } else { DETECT_TTL }).map(|(_, d)| d.clone()))
    {
        return hit;
    }
    let (base, api_key, model) = (base_url.trim_end_matches('/').to_string(), api_key.map(String::from), model.to_string());
    let ask = async move {
        let found = resolve_detect(&base, api_key.as_deref(), &model).await;
        if let Ok(mut c) = detect_cache().lock() {
            c.insert(key, (std::time::Instant::now(), found.clone()));
        }
        found
    };
    if own { crate::llm::context_window::soon(base_url, ask).await.flatten() } else { ask.await }
}

async fn resolve_detect(base: &str, api_key: Option<&str>, model: &str) -> Option<Detected> {
    use crate::llm::context_window as cw;
    if model.trim().is_empty() {
        return None;
    }
    match crate::llm::cli::Cli::from_base_url(base) {
        Some(crate::llm::cli::Cli::Claude) => {
            let out = crate::llm::cli::command(crate::llm::cli::Cli::Claude).arg("--help").output();
            let out = tokio::time::timeout(DETECT_TIMEOUT, out).await.ok()?.ok()?;
            return parse_cli_efforts(&String::from_utf8_lossy(&out.stdout)).map(|levels| Detected {
                family: "Claude Code",
                control: Some(Control::Effort),
                levels: Some(levels),
                can_disable: Some(true),
                note: "Levels read from claude --help, sent as --effort. Off leaves Claude Code on its default.".into(),
            });
        }
        Some(_) => return None,
        None => {}
    }
    let http = probe_http();
    let host = cw::host_of(base);
    let key = api_key.filter(|k| !k.is_empty());
    if host == "api.anthropic.com" {
        let mut req = http.get(format!("{base}/models/{model}")).header("anthropic-version", "2023-06-01");
        if let Some(k) = key {
            req = req.header("x-api-key", k).bearer_auth(k);
        }
        let body: Value = req.send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
        return from_anthropic_model(&body, model);
    }
    if let Some(entry) = cw::models_entry(http, base, key, model).await {
        if let Some(d) = from_supported_parameters(&entry, host == "openrouter.ai") {
            return Some(d);
        }
    }
    if cw::is_private_host(base) {
        let origin = cw::origin_of(base);
        let show = cw::with_key(http.post(format!("{origin}/api/show")), key).json(&json!({ "model": model })).send().await;
        if let Some(body) = match show {
            Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
            _ => None,
        } {
            if let Some(d) = from_ollama_show(&body, model) {
                return Some(d);
            }
        }
        let list = cw::with_key(http.get(format!("{origin}/api/v1/models")), key).send().await;
        if let Some(body) = match list {
            Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
            _ => None,
        } {
            return from_lmstudio(&body, model);
        }
    }
    None
}

/// The effort levels in `claude --help`: `--effort <level> … (low, medium, …)`.
pub fn parse_cli_efforts(help: &str) -> Option<Vec<&'static str>> {
    let at = help.find("--effort")?;
    let rest: String = help[at..].chars().take(400).collect();
    let open = rest.find('(')?;
    let close = open + rest[open..].find(')')?;
    let levels: Vec<&'static str> = rest[open + 1..close].split(',').filter_map(ladder_name).collect();
    (!levels.is_empty()).then_some(levels)
}

/// A `/models` entry with `supported_parameters` (OpenRouter, and gateways
/// that copy its list format).
pub fn from_supported_parameters(entry: &Value, openrouter: bool) -> Option<Detected> {
    let params: Vec<&str> = entry.get("supported_parameters")?.as_array()?.iter().filter_map(Value::as_str).collect();
    let family = if openrouter { "OpenRouter" } else { "Model list" };
    let d = |control, levels: Vec<&'static str>, note: &str| Detected {
        family,
        control: Some(control),
        levels: Some(levels),
        can_disable: Some(true),
        note: note.into(),
    };
    Some(if params.contains(&"reasoning") || params.contains(&"include_reasoning") {
        d(Control::ReasoningObject, vec!["low", "medium", "high"],
            "The provider's model list says it reasons; sent as reasoning: {effort}.")
    } else if params.contains(&"reasoning_effort") {
        d(Control::Effort, vec!["low", "medium", "high"],
            "The provider's model list says it takes reasoning_effort.")
    } else {
        d(Control::None, vec![], "The provider's model list says it has no reasoning mode; nothing is sent.")
    })
}

/// Anthropic's `GET /v1/models/{id}`: `capabilities.thinking`.
pub fn from_anthropic_model(body: &Value, model: &str) -> Option<Detected> {
    let thinking = body.get("capabilities")?.get("thinking")?;
    let supported = thinking.get("supported")?.as_bool()?;
    let budget = thinking.pointer("/types/enabled/supported").and_then(Value::as_bool) == Some(true);
    let p = if !supported {
        Profile { family: "Claude (Anthropic)", control: Control::None, levels: vec![], can_disable: true,
            note: "Anthropic's model list says it has no thinking mode.".into() }
    } else if budget {
        Profile { family: "Claude (Anthropic)", control: Control::Budget, levels: vec!["low", "medium", "high"],
            can_disable: true,
            note: "Anthropic's model list says it takes a thinking budget; sent as thinking.budget_tokens.".into() }
    } else {
        anthropic_by_name(&model.to_lowercase())
    };
    Some(Detected { family: p.family, control: Some(p.control), levels: Some(p.levels), can_disable: Some(p.can_disable), note: p.note })
}

/// Ollama's `POST /api/show`: `capabilities` lists `thinking` for a model that
/// can. Its OpenAI endpoint reads `reasoning_effort`; `none` turns thinking off
/// on a model that can stop, and gpt-oss takes levels but always reasons.
pub fn from_ollama_show(body: &Value, model: &str) -> Option<Detected> {
    let caps: Vec<&str> = body.get("capabilities")?.as_array()?.iter().filter_map(Value::as_str).collect();
    let (control, levels, can_disable, note) = if !caps.contains(&"thinking") {
        (Control::None, vec![], true, "Ollama says this model has no thinking mode; nothing is sent.")
    } else if model.to_lowercase().contains("gpt-oss") {
        (Control::Effort, vec!["low", "medium", "high"], false, "Ollama says it thinks; the level is sent as reasoning_effort.")
    } else {
        (Control::Effort, vec![], true, "Ollama says it thinks; switched with reasoning_effort (off sends none).")
    };
    Some(Detected { family: "Ollama", control: Some(control), levels: Some(levels), can_disable: Some(can_disable), note: note.into() })
}

/// LM Studio's `GET /api/v1/models`: `capabilities.reasoning.allowed_options`
/// (`off`, `on`, `low`, `medium`, `high`), absent when the model does not reason.
pub fn from_lmstudio(body: &Value, model: &str) -> Option<Detected> {
    let list = body.get("models").or_else(|| body.get("data"))?.as_array()?;
    let entry = list.iter().find(|e| {
        ["key", "id", "model_key"].iter().any(|k| e.get(*k).and_then(Value::as_str) == Some(model))
    })?;
    let caps = entry.get("capabilities")?.as_object()?;
    let Some(r) = caps.get("reasoning") else {
        return Some(Detected { family: "LM Studio", control: Some(Control::None), levels: Some(vec![]),
            can_disable: Some(true), note: "LM Studio says this model has no reasoning mode; nothing is sent.".into() });
    };
    let opts: Vec<&str> = r.get("allowed_options").and_then(Value::as_array).map_or(vec![], |a| a.iter().filter_map(Value::as_str).collect());
    let levels: Vec<&'static str> = opts.iter().filter_map(|o| ladder_name(o)).collect();
    let can_disable = opts.is_empty() || opts.contains(&"off");
    Some(if levels.is_empty() {
        // On/off only: keep the local server's switch.
        Detected { family: "LM Studio", control: None, levels: None, can_disable: Some(can_disable),
            note: "LM Studio says it reasons; switched with enable_thinking.".into() }
    } else {
        Detected { family: "LM Studio", control: Some(Control::Effort), levels: Some(levels), can_disable: Some(can_disable),
            note: "LM Studio's model list gives its reasoning levels; sent as reasoning_effort.".into() }
    })
}

// ── Inline tags ──────────────────────────────────────────────────────────────

const TAG_PAIRS: &[(&str, &str)] = &[
    ("<think>", "</think>"),
    ("<thinking>", "</thinking>"),
    ("<reasoning>", "</reasoning>"),
];

/// What of a reply's text is looked at for thinking a model wrote into it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InText {
    Nothing,
    Tags,
    /// Also a block of which only the end came, see [`split_unopened`]. From a model that isn't thinking, it is the answer.
    TagsAndUnopened,
}

/// [`strip_thinking_blocks`] for a reply straight from the model, with [`split_unopened`]: in one that was split as it came
/// and saved, a lone end is one the answer talks about.
pub fn strip_thinking_of_reply(reply: &str) -> String {
    strip_thinking_blocks(split_unopened(reply).map_or(reply, |(_, answer)| answer))
}

/// Removes every inline thinking block from `input`. Handles unterminated
/// blocks too — if the closing tag is missing (the response was truncated
/// mid-thought), everything from the opening tag onward is dropped. A tag in
/// quotes or backticks is one the answer talks about, and stays.
pub fn strip_thinking_blocks(input: &str) -> String {
    let mut working = input.to_string();
    for (open, close) in TAG_PAIRS {
        working = strip_pair(&working, open, close);
    }
    working
}

/// The same for an answer still arriving: an ending that may yet turn out to open such a block is left off too.
pub fn strip_thinking_so_far(input: &str) -> String {
    let mut out = strip_thinking_blocks(input);
    if let Some(at) = out.rfind('<').filter(|&at| TAG_PAIRS.iter().any(|(open, _)| open.starts_with(&out[at..]))) {
        out.truncate(at);
    }
    out
}

/// Thinking and answer, of a text whose chat template opened the `<think>` block itself, so that only its end came. The tag
/// has a line of its own there, outside a code block; anywhere else it is one the answer talks about.
pub fn split_unopened(text: &str) -> Option<(&str, &str)> {
    let at = text.find("\n</think>")?;
    let (thought, answer) = (&text[..at], &text[at + "\n</think>".len()..]);
    let alone = answer.is_empty() || answer.starts_with(['\n', '\r']);
    let in_code = ["```", "~~~"].iter().any(|fence| thought.matches(fence).count() % 2 == 1);
    (alone && !thought.contains("<think>") && !in_code).then_some((thought, answer))
}

fn strip_pair(input: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    loop {
        match rest.match_indices(open).map(|(at, _)| at).find(|&at| !rest[..at].ends_with(['`', '"', '\''])) {
            Some(start) => {
                out.push_str(&rest[..start]);
                let after_open = &rest[start + open.len()..];
                match after_open.find(close) {
                    Some(end_rel) => {
                        rest = &after_open[end_rel + close.len()..];
                    }
                    None => {
                        // Unterminated — everything from the open tag is reasoning.
                        return out;
                    }
                }
            }
            None => {
                out.push_str(rest);
                return out;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A template that opens the block itself leaves only its end in the text.
    #[test]
    fn a_block_whose_start_never_came_is_stripped_too() {
        assert_eq!(strip_thinking_of_reply("They want a colour.\n</think>\n\nGreen."), "\n\nGreen.");
        assert_eq!(strip_thinking_of_reply("They want a colour.\n</think>\n\n<think>hm</think>Green."), "\n\nGreen.");
        for talk in ["End it with `</think>` first.", "Like so:\n```\nhm\n</think>\n```\nThat ends it.", "Like so:\n~~~\nhm\n</think>\n~~~\nThat ends it.", "a </think> b"] {
            assert_eq!(strip_thinking_of_reply(talk), talk);
        }
        // T467: once saved, it is part of the answer.
        let kept = "A line of its own ends it:\n</think>\nThat is all.";
        assert_eq!(strip_thinking_blocks(kept), kept);
    }

    /// T467: with thinking off, only a model known to think all the same has a thought in front of a lone `</think>`.
    #[test]
    fn a_model_thinks_when_it_is_asked_to_or_always() {
        let own = "http://localhost:8080/v1";
        let thinks = |model: &str, on: bool| controls(model, own, on, "medium").thinks;
        for model in ["qwen3-8b", "gemma-3-12b", "some-finetune"] {
            assert_eq!((thinks(model, true), thinks(model, false)), (true, false), "{model}");
        }
        for model in ["deepseek-r1-distill-8b", "qwq-32b", "magistral-small", "qwen3-30b-thinking", "deepseek-reasoner", "gpt-oss-20b"] {
            assert!(thinks(model, false), "{model}");
        }
        let plain = Detected { family: "Ollama", control: Some(Control::None), levels: None, can_disable: None, note: String::new() };
        assert!(!controls_with("llama3", own, true, "high", &Hint { detected: Some(plain), ..Default::default() }).thinks);
    }

    #[test]
    fn a_cli_help_text_in_any_language_is_read_without_a_panic() {
        for pad in 0..4 {
            let help = format!("--effort <level> (low, medium, high) {}{}", "x".repeat(pad), "é—日".repeat(200));
            assert_eq!(parse_cli_efforts(&help).unwrap(), ["low", "medium", "high"]);
        }
    }

    #[test]
    fn local_servers_are_recognised_by_host() {
        assert_eq!(guess("Qwen3-32B", "http://100.101.2.3:8000/v1").control, Control::Toggle, "your own server over Tailscale");
        assert!(is_local_server("http://localhost:1234/v1"));
        assert!(is_local_server("http://127.0.0.1:11434/v1"));
        assert!(is_local_server("http://192.168.1.20:8080/v1"));
        assert!(is_local_server("http://172.20.0.5:8000/v1"));
        assert!(is_local_server("http://[::1]:8000/v1"));
        assert!(is_local_server("http://box.local:8000"));
        assert!(!is_local_server("https://api.openai.com/v1"));
        assert!(!is_local_server("https://172.5.5.5/v1"));
    }

    #[test]
    fn a_refused_guess_walks_the_other_shapes() {
        let c = controls("mystery-9000", "https://gateway.example.com/v1", true, "high");
        let ask = c.ask.expect("a hosted guess can be re-expressed");
        assert_eq!(ask.style, Control::Effort);
        assert_eq!(next_style(Control::Effort), Some(Control::ReasoningObject));
        assert_eq!(next_style(Control::EnableThinking), None);
        let r = fields_for(Control::ReasoningObject, true, "high", ask.off);
        assert_eq!(r.extra.get("reasoning"), Some(&json!({ "effort": "high" })));
        let t = fields_for(Control::ThinkingObject, false, "high", ask.off);
        assert_eq!(t.extra.get("thinking"), Some(&json!({ "type": "disabled" })));
    }

    #[test]
    fn a_users_choice_is_sent_as_chosen_and_never_swapped() {
        let hint = Hint { control: Some(Control::ThinkingObject), ..Default::default() };
        let c = controls_with("glm-4.6", "https://opencode.ai/zen/go/v1", true, "medium", &hint);
        assert_eq!(c.extra.get("thinking"), Some(&json!({ "type": "enabled" })));
        assert_eq!(c.reasoning_effort, None);
        assert!(c.ask.is_none());
    }

    #[test]
    fn the_catalogue_settles_an_unrecognised_model() {
        let no = Hint { catalog_reasoning: Some(false), ..Default::default() };
        assert_eq!(profile_with("mystery-9000", "https://x.example/v1", &no).control, Control::None);
        let yes = Hint { catalog_reasoning: Some(true), ..Default::default() };
        assert_eq!(profile_with("mystery-9000", "https://x.example/v1", &yes).family, "reasoning model");
    }

    #[test]
    fn gpt4o_never_gets_a_reasoning_field() {
        let c = controls("gpt-4o", "https://api.openai.com/v1", true, "high");
        assert_eq!(c, Controls::default());
    }

    #[test]
    fn o_series_takes_effort_and_cannot_be_turned_off() {
        let on = controls("openai/o3-mini", "https://openrouter.ai/api/v1", true, "high");
        assert_eq!(on.reasoning_effort.as_deref(), Some("high"));
        let off = controls("o3-mini", "https://api.openai.com/v1", false, "high");
        assert_eq!(off.reasoning_effort, None);
    }

    #[test]
    fn gpt5_off_is_minimal() {
        // The chat version of GPT-5 cannot think: asking gets the first request refused.
        assert_eq!(controls("openai/gpt-5-chat-latest", "https://api.openai.com/v1", true, "high").reasoning_effort, None);
        let off = controls("gpt-5", "https://api.openai.com/v1", false, "medium");
        assert_eq!(off.reasoning_effort.as_deref(), Some("minimal"));
        assert!(off.ask.is_some(), "a hosted off-guess can be remembered if refused");
    }

    #[test]
    fn each_gpt_gets_only_the_efforts_its_page_lists() {
        const LOW_TO_XHIGH: &[&str] = &["low", "medium", "high", "xhigh"];
        const LOW_TO_MAX: &[&str] = &["low", "medium", "high", "xhigh", "max"];
        let base = "https://api.openai.com/v1";
        for (model, levels, off) in [
            ("gpt-5", &["minimal", "low", "medium", "high"][..], "minimal"),
            ("gpt-5-mini-2025-08-07", &["minimal", "low", "medium", "high"], "minimal"),
            ("gpt-5-pro", &["high"], "high"),
            ("gpt-5.1", &["low", "medium", "high"], "none"),
            ("gpt-5.2", LOW_TO_XHIGH, "none"),
            ("gpt-5.2-pro", &["medium", "high", "xhigh"], "medium"),
            ("gpt-5.3-codex", LOW_TO_XHIGH, "low"),
            ("codex-mini-latest", &["low", "medium", "high"], "low"),
            ("openai/gpt-5.4-mini", LOW_TO_XHIGH, "none"),
            ("gpt-5.5", LOW_TO_XHIGH, "none"),
            ("gpt-5.6-sol", LOW_TO_MAX, "none"),
            ("gpt-6-sol", LOW_TO_MAX, "none"),
            ("gpt-6-astra", LOW_TO_MAX, "low"),
            ("gpt-6.1-terra", LOW_TO_MAX, "none"),
            ("gpt-6.2-sol", LOW_TO_MAX, "low"),
            ("gpt-7", LOW_TO_MAX, "none"),
        ] {
            assert_eq!(profile_with(model, base, &Hint::default()).levels, levels, "{model}");
            assert_eq!(controls(model, base, false, "high").reasoning_effort.as_deref(), Some(off), "{model} off");
            for asked in LADDER {
                let sent = controls(model, base, true, asked).reasoning_effort.unwrap();
                assert!(levels.contains(&sent.as_str()), "{model}: {asked} went as {sent}");
            }
        }
        assert_eq!(controls("gpt-5.4", base, true, "minimal").reasoning_effort.as_deref(), Some("low"));
        assert_eq!(controls("gpt-5.4", base, true, "max").reasoning_effort.as_deref(), Some("xhigh"));
        assert_eq!(profile_with("gpt-5.3-chat-latest", base, &Hint::default()).control, Control::None);
    }

    #[test]
    fn a_gpt_name_gives_its_version() {
        for (name, v) in [("gpt-5", (5, 0)), ("gpt-5.4-mini", (5, 4)), ("gpt-5-2025-08-07", (5, 0)), ("gpt-10.1", (10, 1)), ("gpt-35-turbo", (3, 5)), ("gpt-4o", (0, 0)), ("gpt-oss-120b", (0, 0)), ("gpt-13b", (0, 0)), ("ft:gpt-5:x", (0, 0))] {
            assert_eq!(gpt_version(name), v, "{name}");
        }
    }

    #[test]
    fn gemini_pro_and_3_do_not_send_none_when_off() {
        let base = "https://generativelanguage.googleapis.com/v1beta/openai";
        for model in ["gemini-2.5-pro", "google/gemini-2.5-pro", "gemini-3-pro-preview", "gemini-3-flash"] {
            let p = profile_with(model, base, &Hint::default());
            assert!(!p.can_disable, "{model}");
            let off = controls(model, base, false, "medium");
            assert_eq!(off.reasoning_effort, None, "{model} must not send reasoning_effort: none");
            let on = controls(model, base, true, "high");
            assert_eq!(on.reasoning_effort.as_deref(), Some("high"), "{model}");
        }
        let flash_off = controls("gemini-2.5-flash", base, false, "medium");
        assert_eq!(flash_off.reasoning_effort.as_deref(), Some("none"));
        assert!(flash_off.ask.is_some());
    }

    #[test]
    fn local_qwen_is_toggled_through_the_template() {
        let on = controls("qwen3-30b-a3b", "http://localhost:1234/v1", true, "medium");
        assert_eq!(on.chat_template_kwargs, Some(json!({ "enable_thinking": true })));
        assert_eq!(on.reasoning_effort, None);
        let off = controls("qwen3-30b-a3b", "http://localhost:1234/v1", false, "medium");
        assert_eq!(off.chat_template_kwargs, Some(json!({ "enable_thinking": false })));
    }

    #[test]
    fn hosted_qwen_uses_effort() {
        let on = controls("qwen/qwen3-235b", "https://openrouter.ai/api/v1", true, "low");
        assert_eq!(on.reasoning_effort.as_deref(), Some("low"));
        assert_eq!(on.chat_template_kwargs, None);
    }

    #[test]
    fn gemma_is_inline_only() {
        let on = controls("gemma-3-27b-it", "http://localhost:11434/v1", true, "high");
        assert!(on.parse_inline);
        assert_eq!(on.reasoning_effort, None);
        assert_eq!(on.chat_template_kwargs, None);
        assert!(!controls("gemma-3-27b-it", "http://localhost:11434/v1", false, "high").parse_inline);
    }

    #[test]
    fn always_reasoning_models_are_left_alone() {
        let nothing_sent = Controls { thinks: true, ..Default::default() };
        assert_eq!(controls("deepseek-r1:14b", "http://localhost:11434/v1", true, "high"), nothing_sent);
        assert_eq!(controls("qwq-32b", "http://localhost:1234/v1", false, "high"), nothing_sent);
    }

    #[test]
    fn grok_snaps_medium_to_high() {
        let c = controls("grok-3-mini", "https://api.x.ai/v1", true, "medium");
        assert_eq!(c.reasoning_effort.as_deref(), Some("high"));
    }

    #[test]
    fn unknown_hosted_model_sends_nothing_when_off() {
        let off = controls("mystery-9000", "https://api.example.com/v1", false, "medium");
        assert_eq!(off, Controls::default());
        let on = controls("mystery-9000", "https://api.example.com/v1", true, "medium");
        assert_eq!(on.reasoning_effort.as_deref(), Some("medium"));
    }

    #[test]
    fn rejections_are_attributed() {
        assert!(rejection_names_thinking(r#"{"error":{"message":"Unsupported parameter: 'reasoning_effort'"}}"#));
        assert!(!rejection_names_thinking(r#"{"error":{"message":"Unrecognized request argument supplied: stream_options"}}"#));
    }

    // ── Detection, per provider kind (0.24) ──

    fn with(d: Option<Detected>) -> Hint {
        Hint { detected: d, ..Default::default() }
    }

    #[test]
    fn claude_code_levels_come_from_its_help() {
        let help = "  --effort <level>                      Effort level for the current session\n                                        (low, medium, high, xhigh, max)\n  --environment <id>  x (a, b)";
        assert_eq!(parse_cli_efforts(help), Some(vec!["low", "medium", "high", "xhigh", "max"]));
        assert_eq!(parse_cli_efforts("no such flag"), None);
        // Without detection the fallback table offers the same five, and max reaches --effort.
        let p = profile_with("opus", "cli://claude", &Hint::default());
        assert_eq!(p.levels, vec!["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(controls("opus", "cli://claude", true, "max").reasoning_effort.as_deref(), Some("max"));
        assert_eq!(controls("opus", "cli://claude", false, "max").reasoning_effort, None);

        // Codex exposes minimal through xhigh (https://developers.openai.com/codex/config-reference).
        let cp = profile_with("default", "cli://codex", &Hint::default());
        assert_eq!(cp.levels, vec!["minimal", "low", "medium", "high", "xhigh"]);
        for lvl in ["minimal", "low", "medium", "high", "xhigh"] {
            assert_eq!(controls("default", "cli://codex", true, lvl).reasoning_effort.as_deref(), Some(lvl));
        }
        assert_eq!(controls("default", "cli://codex", true, "max").reasoning_effort.as_deref(), Some("xhigh"));
        assert_eq!(controls("default", "cli://codex", false, "high").reasoning_effort, None);
    }

    #[test]
    fn openrouter_supported_parameters_decide() {
        let yes = json!({ "id": "x/y", "supported_parameters": ["tools", "reasoning", "include_reasoning"] });
        let d = from_supported_parameters(&yes, true);
        let c = controls_with("x/y", "https://openrouter.ai/api/v1", true, "high", &with(d.clone()));
        assert_eq!(c.extra.get("reasoning"), Some(&json!({ "effort": "high" })));
        assert_eq!(c.reasoning_effort, None);
        assert!(c.ask.is_none(), "a detected shape is not walked");
        let off = controls_with("x/y", "https://openrouter.ai/api/v1", false, "high", &with(d));
        assert_eq!(off.extra.get("reasoning"), Some(&json!({ "enabled": false })));
        // An o-series name would guess effort; the list saying "no reasoning" wins.
        let no = from_supported_parameters(&json!({ "supported_parameters": ["tools"] }), true);
        let p = profile_with("openai/o3-mini", "https://openrouter.ai/api/v1", &with(no));
        assert_eq!(p.control, Control::None);
        assert!(p.levels.is_empty());
        assert_eq!(from_supported_parameters(&json!({ "id": "plain" }), false), None);
    }

    #[test]
    fn anthropic_capabilities_pick_budget_or_nothing() {
        let budget = json!({ "capabilities": { "thinking": { "supported": true,
            "types": { "enabled": { "supported": true }, "adaptive": { "supported": true } } } } });
        let d = from_anthropic_model(&budget, "claude-sonnet-4-6");
        let c = controls_with("claude-sonnet-4-6", "https://api.anthropic.com/v1", true, "medium", &with(d.clone()));
        assert_eq!(c.extra.get("thinking"), Some(&json!({ "type": "enabled", "budget_tokens": 8192 })));
        assert_eq!(c.reasoning_effort, None, "Anthropic's compat endpoint ignores reasoning_effort");
        assert_eq!(c.max_tokens_floor, Some(16384));
        assert_eq!(controls_with("claude-sonnet-4-6", "https://api.anthropic.com/v1", false, "high", &with(d)), Controls::default());
        let none = json!({ "capabilities": { "thinking": { "supported": false } } });
        assert_eq!(from_anthropic_model(&none, "claude-3-haiku").unwrap().control, Some(Control::None));
        let adaptive = json!({ "capabilities": { "thinking": { "supported": true,
            "types": { "enabled": { "supported": false }, "adaptive": { "supported": true } } } } });
        assert_eq!(from_anthropic_model(&adaptive, "claude-opus-5-5").unwrap().control, Some(Control::Always));
        assert_eq!(from_anthropic_model(&adaptive, "claude-opus-4-8").unwrap().control, Some(Control::None));
        // With no model list, the name decides the same way.
        assert_eq!(profile_with("claude-sonnet-4-5", "https://api.anthropic.com/v1", &Hint::default()).control, Control::Budget);
        assert_eq!(profile_with("claude-opus-5-5", "https://api.anthropic.com/v1", &Hint::default()).control, Control::Always);
    }

    #[test]
    fn ollama_capabilities_switch_with_reasoning_effort() {
        let thinks = json!({ "capabilities": ["completion", "tools", "thinking"] });
        let d = from_ollama_show(&thinks, "qwen3:8b");
        let base = "http://localhost:11434/v1";
        let on = controls_with("qwen3:8b", base, true, "medium", &with(d.clone()));
        assert_eq!(on.reasoning_effort.as_deref(), Some("medium"));
        assert_eq!(on.chat_template_kwargs, None, "Ollama ignores chat_template_kwargs");
        let off = controls_with("qwen3:8b", base, false, "medium", &with(d));
        assert_eq!(off.reasoning_effort.as_deref(), Some("none"));
        let p = profile_with("qwen3:8b", base, &with(from_ollama_show(&thinks, "qwen3:8b")));
        assert!(p.levels.is_empty() && p.can_disable, "on/off only");
        let oss = profile_with("gpt-oss:20b", base, &with(from_ollama_show(&thinks, "gpt-oss:20b")));
        assert_eq!((oss.levels.clone(), oss.can_disable), (vec!["low", "medium", "high"], false));
        let plain = from_ollama_show(&json!({ "capabilities": ["completion"] }), "llama3");
        assert_eq!(controls_with("llama3", base, true, "high", &with(plain)), Controls::default());
        assert_eq!(from_ollama_show(&json!({ "modelfile": "" }), "old"), None, "an old Ollama says nothing");
    }

    #[test]
    fn lmstudio_reasoning_options() {
        let body = json!({ "models": [
            { "key": "qwen3-8b", "capabilities": { "reasoning": { "allowed_options": ["off", "on"], "default": "on" } } },
            { "key": "gpt-oss-20b", "capabilities": { "reasoning": { "allowed_options": ["low", "medium", "high"] } } },
            { "key": "llama-3", "capabilities": { "vision": false } }
        ] });
        let base = "http://localhost:1234/v1";
        let q = profile_with("qwen3-8b", base, &with(from_lmstudio(&body, "qwen3-8b")));
        assert_eq!((q.control, q.can_disable, q.levels.is_empty()), (Control::Toggle, true, true));
        let o = profile_with("gpt-oss-20b", base, &with(from_lmstudio(&body, "gpt-oss-20b")));
        assert_eq!((o.control, o.can_disable), (Control::Effort, false));
        assert_eq!(o.levels, vec!["low", "medium", "high"]);
        assert_eq!(profile_with("llama-3", base, &with(from_lmstudio(&body, "llama-3"))).control, Control::None);
        assert_eq!(from_lmstudio(&body, "missing"), None);
    }

    /// The body each dialect puts on the wire for a set of controls.
    fn bodies(c: Controls, max_tokens: Option<i64>) -> (Value, Value) {
        let req = crate::llm::types::ChatRequest {
            model: "m".into(),
            messages: vec![],
            temperature: None,
            max_tokens: c.max_tokens_floor.or(max_tokens),
            top_p: None,
            tools: None,
            tool_choice: None,
            reasoning_effort: c.reasoning_effort,
            chat_template_kwargs: c.chat_template_kwargs,
            thinking_extra: c.extra,
            thinking_ask: None,
            stream_options: None,
            stream: true,
        };
        (serde_json::to_value(&req).unwrap(), crate::llm::responses::request(&req, |_| None))
    }

    #[test]
    fn each_shape_reaches_the_request_body() {
        let (chat, responses) = bodies(controls("gpt-5", "https://api.openai.com/v1", true, "high"), None);
        assert_eq!(chat["reasoning_effort"], "high");
        assert_eq!(responses["reasoning"]["effort"], "high");
        let d = from_supported_parameters(&json!({ "supported_parameters": ["reasoning"] }), true);
        let (chat, _) = bodies(controls_with("a/b", "https://openrouter.ai/api/v1", true, "low", &with(d)), None);
        assert_eq!(chat["reasoning"], json!({ "effort": "low" }));
        assert!(chat.get("reasoning_effort").is_none());
        let (chat, _) = bodies(controls("claude-sonnet-4-5", "https://api.anthropic.com/v1", true, "high"), None);
        assert_eq!(chat["thinking"], json!({ "type": "enabled", "budget_tokens": 16384 }));
        assert!(chat["max_tokens"].as_i64().unwrap() > 16384, "the budget fits under max_tokens");
        let (chat, _) = bodies(controls("qwen3-8b", "http://localhost:1234/v1", false, "high"), None);
        assert_eq!(chat["chat_template_kwargs"], json!({ "enable_thinking": false }));
    }

    #[test]
    fn levels_snap_by_rung() {
        assert_eq!(snap_level("max", &["low", "medium", "high"]), "high");
        assert_eq!(snap_level("xhigh", &["minimal", "low", "medium", "high"]), "high");
        assert_eq!(snap_level("minimal", &["low", "medium", "high", "xhigh", "max"]), "low");
        assert_eq!(snap_level("medium", &["low", "high"]), "high");
        assert_eq!(snap_level("whatever", &["low", "medium", "high"]), "medium");
    }

    #[test]
    fn strips_terminated_blocks() {
        assert_eq!(
            strip_thinking_blocks("hello <think>internal</think> world"),
            "hello  world"
        );
    }

    #[test]
    fn strips_unterminated_blocks() {
        assert_eq!(
            strip_thinking_blocks("answer here <think>still pondering"),
            "answer here "
        );
    }

    #[test]
    fn a_tag_the_answer_talks_about_stays() {
        let prose = "Some models write `<think>` first; close it with \"</think>\".";
        assert_eq!(strip_thinking_blocks(prose), prose);
        assert_eq!(strip_thinking_blocks(&format!("<think>hm, `<think>`?</think>{prose}<think>more")), prose);
    }

    #[test]
    fn strips_multiple_variants() {
        let src = "<thinking>a</thinking>X<reasoning>b</reasoning>Y";
        assert_eq!(strip_thinking_blocks(src), "XY");
    }

    #[test]
    fn passes_through_plain_text() {
        assert_eq!(strip_thinking_blocks("just an answer"), "just an answer");
    }
}
