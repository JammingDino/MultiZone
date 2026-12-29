use crate::error::{no_web_page, AppError, AppResult};
use crate::llm::responses::{self, Dialect};
use crate::llm::types::*;
use reqwest::Client;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenLimitField {
    MaxTokens,
    MaxCompletionTokens,
}

/// OpenAI reasoning models (o1, o3, o4, gpt-5 and later — excluding non-reasoning
/// `*-chat*` variants like `gpt-5-chat-latest`) require `max_completion_tokens`
/// and reject custom `temperature` on Chat Completions
/// (https://developers.openai.com/api/docs/guides/reasoning,
/// https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create).
fn is_openai_reasoning_model(model: &str) -> bool {
    let m = model.to_lowercase();
    let leaf = m.rsplit('/').next().unwrap_or(&m);
    if leaf.contains("-chat") {
        return false;
    }
    let matches_family = |p: &str| {
        leaf == p
            || leaf.starts_with(&format!("{p}-"))
            || leaf.starts_with(&format!("{p}."))
    };
    matches_family("o1") || matches_family("o3") || matches_family("o4") || crate::llm::thinking::gpt_version(leaf) >= (5, 0)
}

fn default_token_field(model: &str) -> TokenLimitField {
    if is_openai_reasoning_model(model) {
        TokenLimitField::MaxCompletionTokens
    } else {
        TokenLimitField::MaxTokens
    }
}

/// The (base URL, model, tools offered) whose provider said chat/completions doesn't serve that, and `/responses` then did.
fn only_responses() -> &'static Mutex<HashSet<(String, String, bool)>> {
    static SET: OnceLock<Mutex<HashSet<(String, String, bool)>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

fn offers_tools(req: &ChatRequest) -> bool {
    req.tools.as_ref().is_some_and(|t| !t.is_empty())
}

/// What each (base URL, model, enabled) triple was found to accept for thinking. The
/// profile in `llm::thinking` is a guess from the model's name; a refusal is
/// believed, once. `Some(shape)` is the shape to try after the guess was
/// refused (0.18.1); `None` means every shape was refused and nothing is sent
/// again. A shape the user chose is never recorded here.
fn thinking_learned() -> &'static Mutex<HashMap<(String, String, bool), Option<crate::llm::thinking::Control>>> {
    static MAP: OnceLock<Mutex<HashMap<(String, String, bool), Option<crate::llm::thinking::Control>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The (base URL, model, [`thinking_in`], setting) a provider said it does not take at all (Claude 4.7 on, asked directly,
/// refuses `temperature` and `top_p`): left out from then on.
fn refused_sampling() -> &'static Mutex<HashSet<(String, String, Option<bool>, &'static str)>> {
    static SET: OnceLock<Mutex<HashSet<(String, String, Option<bool>, &'static str)>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Whether the request asks for thinking, or for none, by any of the fields that can say so. `None`: it leaves that to the model.
fn thinking_in(req: &ChatRequest) -> Option<bool> {
    let extra = |k: &str| req.thinking_extra.get(k);
    let said = [
        req.reasoning_effort.as_ref().map(|e| e != "none"),
        extra("thinking").map(|t| t["type"] != "disabled"),
        extra("reasoning").map(|r| r["enabled"] != false),
        extra("enable_thinking").or_else(|| req.chat_template_kwargs.as_ref()?.get("enable_thinking")).and_then(|v| v.as_bool()),
    ];
    said.into_iter().flatten().reduce(|a, b| a && b)
}

/// Both switches against thinking at once, as only `request_quietly` sends them (titles and the like). That they are
/// refused is remembered apart (`refused_sampling`, "quiet"): a chat sends one of them, which may be fine.
fn quiet(req: &ChatRequest) -> bool {
    req.reasoning_effort.as_deref() == Some("none") && req.chat_template_kwargs.is_some()
}

/// Is it the setting itself that is refused? A value out of range, or two that can't go together, is this request's
/// fault only: the next may be fine.
fn says_unsupported(lower: &str) -> bool {
    ["deprecated", "not supported", "unsupported", "does not support", "not permitted"].iter().any(|w| lower.contains(w))
}

/// Swap a request's thinking fields for another shape, or strip them.
fn set_thinking(req: &mut ChatRequest, shape: Option<crate::llm::thinking::Control>) {
    req.reasoning_effort = None;
    req.chat_template_kwargs = None;
    req.thinking_extra.clear();
    let (Some(shape), Some(ask)) = (shape, req.thinking_ask.as_mut()) else { return };
    let c = crate::llm::thinking::fields_for(shape, ask.enabled, &ask.level, ask.off);
    req.reasoning_effort = c.reasoning_effort;
    req.chat_template_kwargs = c.chat_template_kwargs;
    req.thinking_extra = c.extra;
    ask.style = shape;
}

/// Tries after the first when a busy server is asked for embeddings.
pub const EMBED_RETRIES: u32 = 4;
/// An answer that is not streamed says nothing while it is made: only one that will surely never come is given up.
const LONGEST: Duration = Duration::from_secs(3600);
/// How long a list of models may take.
const LIST_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
/// How long a batch of embeddings may take: 64 passages on a slow computer are minutes at most.
const EMBED_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 300 });

/// Base URLs that rejected `stream_options`. Asking for token counts is not
/// worth a failed turn, but neither is paying a wasted round trip on every
/// single request to a provider that has already said no once.
fn no_stream_options() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

// ---------------------------------------------------------------------------
// Backoff and retry (0.14.1, revised 0.18)
// ---------------------------------------------------------------------------
//
// Until 0.14.1 there was no 429 path at all: a rate limit came back as a
// provider error and ended the turn. One chat rarely meets a rate limit; a
// seven-member panel meets it constantly, and every member hitting the same
// provider in the same second is exactly the pattern that triggers one.
// Retrying immediately — all seven at once — is how a brief limit becomes a
// sustained one. So: exponential backoff with full jitter.
//
// There used to be a per-provider cooldown on top of that, which refused to
// even send after three failures in a minute. Wrong shape: a user watching a
// transient blip was locked out of their own app for thirty seconds by a
// message about backing off. Retrying is the app's job; giving up is the
// user's call. So the cooldown is gone, the retry budget is generous, and
// every wait is reported to the UI with a stop button already attached.

/// Attempts after the first, for one request.
const MAX_RETRIES: u32 = 10;
/// Attempts after the first when the host can't be connected to at all.
const MAX_UNREACHABLE_RETRIES: u32 = 2;
/// How long a server may say it is still loading the model.
const LONGEST_LOAD: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 * 60 });
const STILL_LOADING: &str = "The server is still loading the model after ten minutes. It may not have enough memory for it: look at what it says there, then try again.";

/// Is this llama.cpp saying that it loads, or [`STILL_LOADING`]?
pub fn is_loading(error: &str) -> bool {
    error.contains("Loading model") || error.contains(STILL_LOADING)
}

/// First backoff. Doubles each attempt, before jitter.
const BASE_BACKOFF_MS: u64 = 500;
/// Ceiling for a single wait. Long enough to let a busy provider recover,
/// short enough that the countdown on screen keeps moving.
const MAX_BACKOFF_MS: u64 = 8_000;
/// The provider's own `Retry-After` is honoured up to here. Beyond it, waiting
/// is worse than failing with a message the user can act on.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(20);

/// Called once a second while a retry waits: attempt, budget, seconds left.
/// Returning `false` abandons the retry — this is the turn's stop button
/// reaching in here.
pub type RetryHook<'h> = &'h (dyn Fn(u32, u32, u64) -> bool + Send + Sync);

/// Wait before attempt `attempt` (1-based), given a jitter factor in `[0, 1)`.
///
/// Full jitter, not "exponential ± a bit": the point is to *spread* a panel's
/// retries, and seven agents that all wait 1s ± 10% arrive together again. The
/// jitter is a parameter so the arithmetic can be tested without a clock or a
/// random source.
fn backoff_delay(attempt: u32, jitter: f64) -> Duration {
    let exp = BASE_BACKOFF_MS.saturating_mul(1u64 << attempt.min(16).saturating_sub(1));
    let capped = exp.min(MAX_BACKOFF_MS);
    // Never zero — a "retry" that waits no time at all is just a second
    // simultaneous request.
    let ms = (capped as f64 * (0.25 + 0.75 * jitter.clamp(0.0, 1.0))) as u64;
    Duration::from_millis(ms.max(50))
}

/// A cheap jitter source. No `rand` in the tree, and spreading retries needs
/// unpredictability of milliseconds, not cryptographic quality.
fn jitter() -> f64 {
    let micros = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_micros()) // not nanos: macOS counts whole microseconds, so their last three digits are always 0
        .unwrap_or(0);
    (micros % 1_000) as f64 / 1_000.0
}

/// Is this worth trying again? A 429 or a 5xx is the provider saying "not now";
/// a transport failure (`None`) is a socket that never got an answer. Everything
/// else — a bad key, an unknown model, a malformed request — will fail
/// identically the second time and retrying only delays the message that says so.
fn is_transient(status: Option<reqwest::StatusCode>) -> bool {
    match status {
        None => true,
        // 511 is the network asking for a sign-in: asking again changes nothing.
        Some(s) => s.as_u16() == 429 || s.is_server_error() && s != reqwest::StatusCode::NETWORK_AUTHENTICATION_REQUIRED,
    }
}

/// `Retry-After`, in seconds, clamped. Providers that answer a 429 with one are
/// telling us the actual answer; guessing when we have been told is rude and
/// usually wrong in the expensive direction.
fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    let secs: u64 = raw.trim().parse().ok()?;
    Some(Duration::from_secs(secs).min(MAX_RETRY_AFTER))
}

/// A wait said only in the error's words (Google's `retryDelay`, "try again in 6m0s"), for when no header says it.
/// One longer than all the retries together could sit out is a quota, left to fail as before (`limit_resume` reads it);
/// so is a day's quota, whatever short wait comes with it.
fn stated_wait(body: &str) -> Option<Duration> {
    let m = body.to_lowercase();
    if m.contains("perday") || m.contains("per day") {
        return None;
    }
    let ms = ["retrydelay", "try again in", "retry in"].iter().find_map(|lead| {
        m.split(lead).skip(1).find_map(|r| crate::limit_resume::stated_length(r.trim_start_matches([' ', ':', '"', '\\'])))
    })?;
    let wait = Duration::from_millis(u64::try_from(ms).ok()?);
    (!wait.is_zero() && wait <= MAX_RETRY_AFTER * MAX_RETRIES).then(|| wait.min(MAX_RETRY_AFTER))
}

/// Sleep out a backoff, telling `on_retry` how long is left once a second and
/// stopping early if it says to. A second's granularity keeps the event stream
/// quiet and still answers a stop button faster than anyone can notice.
async fn wait_out(delay: Duration, attempt: u32, on_retry: RetryHook<'_>) -> bool {
    let tick = Duration::from_secs(1);
    let mut left = delay;
    loop {
        // Round up: "0s left" for the last 900ms reads as a stall.
        let secs = (left.as_millis() as u64).div_ceil(1_000);
        if !on_retry(attempt, MAX_RETRIES, secs) {
            return false;
        }
        if left.is_zero() {
            return true;
        }
        let step = tick.min(left);
        tokio::time::sleep(step).await;
        left -= step;
    }
}

pub struct LlmClient<'a> {
    pub http: &'a Client,
    pub base_url: String,
    pub api_key: Option<String>,
    /// The conversation this client speaks for, sent as `x-opencode-session`.
    ///
    /// opencode's Go gateway refuses a request without it (400 MissingSessionID)
    /// because it routes and caches per conversation. Other OpenAI-compatible
    /// providers ignore an unknown header, so it goes out unconditionally rather
    /// than being guessed at from the base URL.
    pub session: String,
    /// Give up at once when the host refuses the connection (0.22): set when
    /// the zone has a fallback to hand the turn to, so a dead local server
    /// costs nothing instead of the whole retry budget.
    pub fail_fast: bool,
    /// See [`LlmClient::waits_for_load`].
    patient: bool,
    /// The chat's project folder, for a CLI provider to run in (see `llm::cli`).
    pub workdir: Option<String>,
}

/// The fallback session id for work that belongs to no chat — listing models,
/// embedding a document. Stable for the life of the process, which is the most
/// a sessionless request can honestly claim.
fn process_session() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| format!("multizone-{}", uuid::Uuid::new_v4()))
}

impl<'a> LlmClient<'a> {
    pub fn new(http: &'a Client, base_url: &str, api_key: Option<&str>) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.map(|s| s.to_string()),
            session: process_session().to_string(),
            fail_fast: false,
            patient: false,
            workdir: None,
        }
    }

    /// See [`LlmClient::workdir`]. HTTP providers ignore it.
    pub fn in_dir(mut self, dir: Option<&str>) -> Self {
        self.workdir = dir.map(str::to_string);
        self
    }

    /// See [`LlmClient::fail_fast`].
    pub fn fail_fast(mut self, on: bool) -> Self {
        self.fail_fast = on;
        self
    }

    /// For a request nobody sits waiting for (a title, a summary): `chat_completion` too waits while the model is loaded.
    pub fn waits_for_load(mut self) -> Self {
        self.patient = true;
        self
    }

    /// Is the provider answering at all? A model list, the cheapest request
    /// every OpenAI-compatible server takes (0.22, `fallback`). A CLI provider
    /// is a local program, so it always is.
    pub async fn probe(&self, timeout: Duration) -> Result<(), String> {
        // A CLI has no model list to ask; it is down while its plan's limit
        // holds (0.23.0), and the reset is the earliest it can be back.
        if let Some(cli) = self.cli() {
            let info = crate::llm::cli::plan_usage_of(cli);
            return match crate::limit_resume::limited_until(info.as_ref(), crate::commands::now_ts()) {
                Some(ms) => Err(format!("usage limit until {}", chrono::DateTime::from_timestamp_millis(ms).map(|t| t.to_rfc3339()).unwrap_or_default())),
                None => Ok(()),
            };
        }
        let req = self.auth(crate::state::awake_http(self.http).get(self.url("/models")).timeout(timeout));
        match req.send().await {
            Ok(res) => {
                let res = no_web_page(res, &self.base_url).await.map_err(|e| e.to_string())?;
                if crate::fallback::answered(Some(res.status().as_u16())) { Ok(()) } else { Err(format!("models endpoint {}", res.status())) }
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Tie this client to a chat, so every request it sends carries that chat's
    /// id as its session. Chat ids are already stable and unique per
    /// conversation, which is exactly what the header wants.
    pub fn for_chat(mut self, chat_id: &str) -> Self {
        if !chat_id.is_empty() {
            self.session = chat_id.to_string();
        }
        self
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let req = req.header("x-opencode-session", &self.session);
        if let Some(key) = &self.api_key {
            if !key.is_empty() {
                return req.bearer_auth(key);
            }
        }
        req
    }

    /// A `cli://` provider is a local CLI, not an HTTP server (0.19.1).
    fn cli(&self) -> Option<crate::llm::cli::Cli> {
        crate::llm::cli::Cli::from_base_url(&self.base_url)
    }

    /// The model list with what the server says about each model (a CLI provider's list has only ids).
    pub async fn list_models_detailed(&self) -> AppResult<Vec<crate::llm::types::ModelEntry>> {
        if let Some(cli) = self.cli() {
            return Ok(cli.models().into_iter().map(|id| crate::llm::types::ModelEntry { id, extra: Default::default() }).collect());
        }
        let req = crate::state::awake_http(self.http).get(self.url("/models")).timeout(LIST_TIMEOUT);
        let res = no_web_page(self.auth(req).send().await?, &self.base_url).await?;
        if !res.status().is_success() {
            let status = res.status();
            let body = res.text().await.unwrap_or_default();
            return Err(AppError::Provider(format!("models endpoint {status}: {body}")));
        }
        let list: ModelList = res.json().await?;
        let mut models = list.data;
        models.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(models)
    }

    /// Embed a batch of input strings via the OpenAI-compatible `/embeddings`
    /// endpoint. Returns one vector per input, in request order. Works against
    /// OpenAI (`text-embedding-3-*`), Ollama's `/v1/embeddings`
    /// (`nomic-embed-text`, etc.), and any other compatible provider — an
    /// embedding model is just a model id on a normal provider.
    pub async fn embed(&self, model: &str, inputs: &[String]) -> AppResult<Vec<Vec<f32>>> {
        self.embed_patiently(model, inputs, &mut 0).await
    }

    /// `embed`, waiting out a busy server up to `patience` times. An answer brings that back to `EMBED_RETRIES`, so an
    /// index run rides out a rate limit, but one that lasts holds it up once and not at every file.
    pub async fn embed_patiently(&self, model: &str, inputs: &[String], patience: &mut u32) -> AppResult<Vec<Vec<f32>>> {
        if self.cli().is_some() {
            return Err(AppError::Provider("a CLI provider cannot embed; pick an embedding model on another provider".into()));
        }
        #[derive(serde::Serialize)]
        struct EmbeddingRequest<'a> {
            model: &'a str,
            input: &'a [String],
        }
        #[derive(serde::Deserialize)]
        struct EmbeddingData {
            embedding: Vec<f32>,
            #[serde(default)]
            index: usize,
        }
        #[derive(serde::Deserialize)]
        struct EmbeddingResponse {
            data: Vec<EmbeddingData>,
        }

        let body = EmbeddingRequest { model, input: inputs };
        // Every index run waits its turn behind this one: a server that takes the call and never answers must not hold them all.
        let res = loop {
            let http_req = crate::state::awake_http(self.http).post(self.url("/embeddings")).json(&body).timeout(EMBED_TIMEOUT);
            let res = self.auth(http_req).send().await?;
            if !is_transient(Some(res.status())) || *patience == 0 {
                break res;
            }
            *patience -= 1;
            tokio::time::sleep(retry_after(res.headers()).unwrap_or_else(|| backoff_delay(EMBED_RETRIES.saturating_sub(*patience), jitter()))).await;
        };
        let res = no_web_page(res, &self.base_url).await?; // before the status: a sign-in page may come as 511
        if !res.status().is_success() {
            let status = res.status();
            let text = res.text().await.unwrap_or_default();
            return Err(AppError::Provider(format!("embeddings {status}: {text}")));
        }
        let mut resp: EmbeddingResponse = res.json().await?;
        // Providers should return embeddings in input order, but sort by the
        // echoed index defensively so chunk N always maps to vector N.
        resp.data.sort_by_key(|d| d.index);
        // One short, every text after the gap would be stored under its neighbour's vector.
        if resp.data.len() != inputs.len() {
            return Err(AppError::Provider(format!("embeddings: {} came back for {} texts", resp.data.len(), inputs.len())));
        }
        *patience = EMBED_RETRIES;
        Ok(resp.data.into_iter().map(|d| d.embedding).collect())
    }

    /// Which endpoint serves this request here. Almost always chat
    /// completions; see `llm::responses` for the exceptions and why.
    fn dialect(&self, req: &ChatRequest) -> Dialect {
        let tools = offers_tools(req);
        if only_responses().lock().is_ok_and(|s| s.contains(&(self.base_url.clone(), req.model.clone(), tools))) {
            return Dialect::Responses;
        }
        responses::dialect_for(&req.model, &self.base_url, tools, req.reasoning_effort.as_deref())
    }

    /// The request as it goes on the wire: the endpoint path and the body.
    fn wire(&self, req: &ChatRequest) -> (&'static str, serde_json::Value) {
        self.wire_with(req, self.dialect(req), default_token_field(&req.model), false)
    }

    fn wire_with(&self, req: &ChatRequest, dialect: Dialect, token_field: TokenLimitField, strip_replay: bool) -> (&'static str, serde_json::Value) {
        match dialect {
            Dialect::ChatCompletions => {
                let mut v = serde_json::to_value(req).unwrap_or(serde_json::Value::Null);
                if let Some(obj) = v.as_object_mut() {
                    if token_field == TokenLimitField::MaxCompletionTokens {
                        if let Some(limit) = obj.remove("max_tokens") {
                            obj.insert("max_completion_tokens".into(), limit);
                        }
                    }
                    // GPT-5.2 and 5.4 take it with thinking off, and only then
                    // (https://developers.openai.com/api/docs/guides/latest-model?model=gpt-5.4).
                    if is_openai_reasoning_model(&req.model) && thinking_in(req) != Some(false) {
                        obj.remove("temperature");
                    }
                }
                // DeepSeek requires `reasoning_content` on every previous assistant message
                // whenever `tools` is present and thinking is not disabled
                // (https://api-docs.deepseek.com/guides/thinking_mode).
                let has_tools = offers_tools(req);
                let replay = !strip_replay
                    && has_tools
                    && thinking_in(req) != Some(false)
                    && crate::llm::thinking::needs_reasoning_replay(&req.model, &self.base_url);
                if let Some(msgs) = v.get_mut("messages").and_then(|m| m.as_array_mut()) {
                    self.sign_calls(req, msgs, strip_replay);
                    for m in msgs.iter_mut() {
                        let Some(obj) = m.as_object_mut() else { continue };
                        let is_assistant = obj.get("role").and_then(|r| r.as_str()) == Some("assistant");
                        if replay && is_assistant {
                            if !obj.contains_key("reasoning_content") {
                                obj.insert("reasoning_content".into(), serde_json::Value::String(String::new()));
                            }
                        } else {
                            obj.remove("reasoning_content");
                        }
                    }
                    join_user_messages(msgs);
                }
                ("/chat/completions", v)
            }
            Dialect::Responses => {
                let mut v = responses::request(req, |c| self.given(c, &req.model).filter(|_| !strip_replay));
                if !crate::llm::context_window::host_of(&self.base_url).ends_with("opencode.ai") {
                    // Left out, this endpoint tries to make a tool strict, where every parameter is required
                    // (https://developers.openai.com/api/docs/guides/function-calling).
                    for t in v.get_mut("tools").and_then(|t| t.as_array_mut()).into_iter().flatten() {
                        t["strict"] = false.into();
                    }
                    // Refused while a model reasons (https://developers.openai.com/api/docs/guides/reasoning).
                    if req.reasoning_effort.as_deref() != Some("none") {
                        v.as_object_mut().map(|o| (o.remove("temperature"), o.remove("top_p")));
                    }
                }
                ("/responses", v)
            }
        }
    }

    /// Gemini from 3 on refuses a step whose first call comes back without the thought signature it was given with. One
    /// from another model has none: Google's own stand-in for that goes with it. 2.5 doesn't need it and is sent none.
    /// https://docs.cloud.google.com/vertex-ai/generative-ai/docs/thought-signatures (where it sits, the 400)
    /// https://ai.google.dev/gemini-api/docs/thought-signatures (which calls, the stand-in)
    fn sign_calls(&self, req: &ChatRequest, sent: &mut [serde_json::Value], stand_ins_only: bool) {
        let model = req.model.to_lowercase();
        if ["gemini-1", "gemini-2"].iter().any(|old| model.contains(old)) {
            return;
        }
        let google = crate::llm::context_window::host_of(&self.base_url).ends_with(".googleapis.com");
        let stand_in = model.contains("gemini") && (google || stand_ins_only);
        for (m, sent) in req.messages.iter().zip(sent) {
            let Some(sent) = sent.get_mut("tool_calls").and_then(|c| c.as_array_mut()) else { continue };
            for (i, (call, sent)) in m.tool_calls.iter().flatten().zip(sent).enumerate() {
                let given = self.given(call, &req.model).and_then(|d| d.get("extra_content")).filter(|_| !stand_ins_only);
                if let Some(extra) = given {
                    sent["extra_content"] = extra.clone();
                } else if i == 0 && stand_in {
                    sent["extra_content"] = serde_json::json!({ "google": { "thought_signature": "skip_thought_signature_validator" } });
                }
            }
        }
    }

    /// What came with `call`, if this very provider and model gave it.
    fn given<'c>(&self, call: &'c ToolCall, model: &str) -> Option<&'c serde_json::Value> {
        call.replay.as_ref().filter(|r| r.model == model && r.base_url.trim_end_matches('/') == self.base_url).map(|r| &r.data)
    }

    pub async fn chat_completion(&self, req: &ChatRequest) -> AppResult<ChatResponse> {
        if let Some(cli) = self.cli() {
            let answer = crate::llm::cli::complete(cli, req, &self.session, self.workdir.as_deref());
            return tokio::time::timeout(LONGEST, answer).await.unwrap_or_else(|_| Err(AppError::Provider("no answer within an hour".into())));
        }
        let asked = std::time::Instant::now();
        let (res, dialect) = loop {
            match self.send_with_fallbacks(req, Some(LONGEST)).await {
                Err((_, _, e)) if self.patient && is_loading(&e.to_string()) => {
                    if asked.elapsed() >= LONGEST_LOAD {
                        return Err(AppError::Provider(STILL_LOADING.into()));
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                sent => break sent.map_err(|(_, _, e)| e)?,
            }
        };
        match dialect {
            Dialect::ChatCompletions => Ok(crate::llm::types::lenient(&res.text().await?)?),
            Dialect::Responses => {
                let v: serde_json::Value = res.json().await?;
                Ok(responses::response(&v))
            }
        }
    }

    /// Stream a completion, asking the provider to report its own token counts.
    ///
    /// `stream_options.include_usage` is an OpenAI field that most compatible
    /// servers honour and a few reject outright. Those counts are the only exact
    /// token figures available — everything else in the app is a character-based
    /// estimate — so it is worth one wasted round trip to find out, once, which
    /// kind of provider this is. After that the answer is remembered and the
    /// field is simply omitted.
    /// Send it, and try again if the provider was merely busy (0.14.1).
    ///
    /// Retries happen here, before a single byte has been streamed, which is the
    /// only place they are safe: once tokens have reached the transcript a retry
    /// would duplicate them.
    pub async fn chat_stream(
        &self,
        req: &ChatRequest,
        on_retry: RetryHook<'_>,
    ) -> AppResult<LlmStream> {
        if let Some(cli) = self.cli() {
            let response = crate::llm::cli::stream(cli, req, &self.session, self.workdir.as_deref()).await?;
            return Ok(LlmStream { response, dialect: Dialect::ChatCompletions, quiet: crate::llm::streaming::Quiet::new(None) });
        }
        let mut attempt = 0;
        let asked = std::time::Instant::now();
        loop {
            match self.chat_stream_once(req).await {
                Ok((response, dialect)) => {
                    return Ok(LlmStream { response, dialect, quiet: crate::llm::streaming::Quiet::new(None) });
                }
                Err((status, wait, e)) => {
                    // llama.cpp, while it loads: it will answer, so no try is spent on it (0 says so to the page). A zone
                    // that can stand in answers now instead (T467).
                    if status == Some(reqwest::StatusCode::SERVICE_UNAVAILABLE) && is_loading(&e.to_string()) {
                        if self.fail_fast {
                            return Err(e);
                        }
                        if asked.elapsed() >= LONGEST_LOAD {
                            return Err(AppError::Provider(STILL_LOADING.into()));
                        }
                        if !wait_out(Duration::from_secs(1), 0, on_retry).await {
                            return Err(e);
                        }
                        continue;
                    }
                    // Not the provider's health — a bad key, an unknown model, a
                    // malformed body. It will fail identically next time, and
                    // retrying only delays the message that says so.
                    // Nor can a request that could not even be made (an address without http://).
                    if !is_transient(status) || matches!(&e, AppError::Http(re) if re.is_builder()) {
                        return Err(e);
                    }
                    // A refused or unresolvable host, with a fallback waiting:
                    // no retry changes that in the next few seconds (0.22). Just after a sleep
                    // it may be the network that isn't back yet: that is waited for first.
                    if self.fail_fast && matches!(&e, AppError::Http(re) if re.is_connect()) && !crate::state::just_woke() {
                        return Err(e);
                    }
                    attempt += 1;
                    // A host that can't be reached (phone off Tailscale, server down) isn't a
                    // blip: two quick retries, then say so. The chat's Retry and the
                    // network-back retry take it from there.
                    if attempt > MAX_UNREACHABLE_RETRIES && matches!(&e, AppError::Http(re) if re.is_connect()) && !crate::state::just_woke() {
                        return Err(e);
                    }
                    if attempt > MAX_RETRIES {
                        return Err(e);
                    }
                    let delay = wait.unwrap_or_else(|| backoff_delay(attempt, jitter()));
                    tracing::debug!(
                        "{} returned {:?}; retry {attempt}/{MAX_RETRIES} in {}ms",
                        self.base_url,
                        status.map(|s| s.as_u16()),
                        delay.as_millis(),
                    );
                    if !wait_out(delay, attempt, on_retry).await {
                        return Err(e);
                    }
                }
            }
        }
    }

    /// One attempt, including the optional-field probes and their fallbacks.
    ///
    /// Two optional shapes ride on a request — `stream_options` and the
    /// thinking fields (0.17.9) — and a provider that rejects one says so with
    /// the same 400 it uses for the other. When the body names a field, that
    /// one is blamed; otherwise `stream_options` is dropped first (the more
    /// commonly refused of the two), then the thinking fields. Each refusal is
    /// remembered so the wasted round trip happens once per provider (and, for
    /// thinking, per model: the same gateway serves models that do and do not
    /// take `reasoning_effort`).
    async fn chat_stream_once(
        &self,
        req: &ChatRequest,
    ) -> Result<(reqwest::Response, Dialect), (Option<reqwest::StatusCode>, Option<Duration>, AppError)> {
        self.send_with_fallbacks(req, None).await
    }

    async fn send_with_fallbacks(
        &self,
        req: &ChatRequest,
        timeout: Option<Duration>,
    ) -> Result<(reqwest::Response, Dialect), (Option<reqwest::StatusCode>, Option<Duration>, AppError)> {
        let expected = self.dialect(req);
        let mut dialect = expected;
        let learned_key = req
            .thinking_ask
            .as_ref()
            .map(|a| (self.base_url.clone(), req.model.clone(), a.enabled));
        let thinking = thinking_in(req); // as asked, like the look-up in `prepared`: a refused shape is swapped below
        let mut req = self.prepared(req);
        let mut token_field = default_token_field(&req.model);
        let mut tried_alt_token_field = false;
        let mut unsupported = Vec::new();
        let has_calls = req.messages.iter().any(|m| m.tool_calls.is_some());
        let mut strip_replay = false;
        // Kept once a request without them goes through: one refused for something else (too long for the model, a name
        // it doesn't know) went on being refused, and thinking and token counts stayed off for that model until a restart.
        let (mut no_usage, mut shape) = (false, None);
        let usage = req.stream_options.clone();

        loop {
            let has_usage = req.stream_options.is_some();
            let has_thinking = req.reasoning_effort.is_some()
                || req.chat_template_kwargs.is_some()
                || !req.thinking_extra.is_empty();
            match self.post_request(&req, dialect, token_field, strip_replay, timeout).await {
                Ok(res) => {
                    if let (Some(key), Some(shape), Ok(mut map)) = (learned_key, shape, thinking_learned().lock()) {
                        map.insert(key, shape);
                    }
                    if let Ok(mut set) = refused_sampling().lock() {
                        set.extend(unsupported.iter().map(|&f| (self.base_url.clone(), req.model.clone(), thinking, f)));
                    }
                    if let (true, Ok(mut set)) = (no_usage, no_stream_options().lock()) {
                        set.insert(self.base_url.clone());
                    }
                    if dialect != expected {
                        if let Ok(mut set) = only_responses().lock() {
                            set.insert((self.base_url.clone(), req.model.clone(), offers_tools(&req)));
                        }
                    }
                    return Ok((res, dialect));
                }
                // Only an "I don't understand this request" answer is evidence
                // about a field. A bad key, a rate limit or a provider outage
                // says nothing about them, and retrying those would double
                // every failure and then blame the wrong thing.
                Err(e) if !rejects_the_request(e.0) => return Err(e),
                // Nor does "too long": without any of them it is as long, and each try sends all of it again.
                Err(e) if crate::tools::compact::is_context_overflow(&e.2.to_string()) => return Err(e),
                Err(e) => {
                    let body = e.2.to_string();
                    let lower = body.to_lowercase();
                    // "This model is only supported in v1/responses and not in v1/chat/completions."
                    if dialect == Dialect::ChatCompletions && lower.contains("v1/responses") {
                        tracing::debug!("{} serves {} on /responses only ({body}); asking there", self.base_url, req.model);
                        dialect = Dialect::Responses;
                        req.stream_options = None;
                        continue;
                    }
                    if !strip_replay
                        && offers_tools(&req)
                        && crate::llm::thinking::needs_reasoning_replay(&req.model, &self.base_url)
                        && lower.contains("reasoning_content")
                    {
                        tracing::debug!("{} refused reasoning_content for {} ({body}); retrying without it", self.base_url, req.model);
                        strip_replay = true;
                        continue;
                    }
                    // Its key belongs to another project now, or the server only passes on what Google asks for.
                    if !strip_replay && has_calls && ["thought_signature", "thought signature", "encrypted_content", "encrypted content"].iter().any(|w| lower.contains(w)) {
                        tracing::debug!("{} refused what came with its calls for {} ({body}); retrying without", self.base_url, req.model);
                        strip_replay = true;
                        continue;
                    }
                    let sampling = [("temperature", &mut req.temperature), ("top_p", &mut req.top_p)]
                        .into_iter()
                        .find(|(name, value)| value.is_some() && lower.contains(name));
                    if let Some((name, value)) = sampling {
                        *value = None;
                        if says_unsupported(&lower) {
                            unsupported.push(name);
                        }
                        tracing::debug!("{} refused {name} for {} ({body}); retrying without it", self.base_url, req.model);
                        continue;
                    }
                    if req.max_tokens.is_some() && (lower.contains("max_tokens") || lower.contains("max_completion_tokens")) {
                        if !tried_alt_token_field {
                            token_field = match token_field {
                                TokenLimitField::MaxTokens => TokenLimitField::MaxCompletionTokens,
                                TokenLimitField::MaxCompletionTokens => TokenLimitField::MaxTokens,
                            };
                            tried_alt_token_field = true;
                        } else {
                            req.max_tokens = None;
                        }
                        tracing::debug!("{} refused token limit field for {} ({body}); retrying", self.base_url, req.model);
                        continue;
                    }
                    if !has_usage && !has_thinking {
                        return Err(e);
                    }
                    let blame_thinking = has_thinking
                        && (!has_usage || crate::llm::thinking::rejection_names_thinking(&body));
                    if blame_thinking {
                        // A guessed shape falls through to the next one a
                        // gateway might speak; a chosen one, or the last, is
                        // dropped.
                        let next = req
                            .thinking_ask
                            .as_ref()
                            .and_then(|a| crate::llm::thinking::next_style(a.style));
                        tracing::debug!(
                            "{} refused thinking fields for {} ({body}); retrying with {next:?}",
                            self.base_url,
                            req.model,
                        );
                        if req.thinking_ask.is_some() {
                            shape = Some(next);
                        } else if quiet(&req) {
                            unsupported.push("quiet");
                        }
                        set_thinking(&mut req, next);
                        // Thinking was refused without the counts too, so they were not shown to be at fault.
                        no_usage = false;
                        if next.is_none() {
                            req.stream_options = usage.clone();
                        }
                    } else {
                        tracing::debug!(
                            "{} refused stream_options ({body}); retrying without usage reporting",
                            self.base_url,
                        );
                        no_usage = true;
                        req.stream_options = None;
                    }
                }
            }
        }
    }

    /// The request as this provider is first sent it: what it is known to
    /// refuse taken out, before any probing.
    fn prepared(&self, req: &ChatRequest) -> ChatRequest {
        let mut req = req.clone();
        // The Responses body has no `stream_options`; usage rides on the
        // final event unasked. Dropping the field keeps the probe in
        // `chat_stream_once` from blaming it for a rejection it could not
        // have caused.
        if self.dialect(&req) == Dialect::Responses
            || no_stream_options().lock().map(|s| s.contains(&self.base_url)).unwrap_or(false)
        {
            req.stream_options = None;
        }
        if let Ok(set) = refused_sampling().lock() {
            let key = |f| (self.base_url.clone(), req.model.clone(), thinking_in(&req), f);
            let (temp, top_p) = (set.contains(&key("temperature")), set.contains(&key("top_p")));
            let plain = quiet(&req) && set.contains(&key("quiet"));
            req.temperature = req.temperature.filter(|_| !temp);
            req.top_p = req.top_p.filter(|_| !top_p);
            if plain {
                set_thinking(&mut req, None);
            }
        }
        // Only a guess is corrected from memory. A shape the user picked is
        // sent as picked every time — they may have picked it *because* the
        // guesses all failed.
        if let Some(enabled) = req.thinking_ask.as_ref().map(|a| a.enabled) {
            let key = (self.base_url.clone(), req.model.clone(), enabled);
            if let Some(learned) = thinking_learned().lock().ok().and_then(|m| m.get(&key).copied()) {
                set_thinking(&mut req, learned);
            }
        }
        req
    }

    /// What `chat_stream` would send, without sending it (0.21.0): the
    /// endpoint path and the body. A CLI provider has no HTTP body; it is
    /// shown the request as built.
    pub fn preview(&self, req: &ChatRequest) -> (String, serde_json::Value) {
        if self.cli().is_some() {
            return ("cli".into(), serde_json::to_value(req).unwrap_or_default());
        }
        let (path, body) = self.wire(&self.prepared(req));
        (path.into(), body)
    }

    /// The response status and any `Retry-After`, alongside the error, so the
    /// caller can tell an unusable request apart from a busy provider.
    async fn post_request(
        &self,
        req: &ChatRequest,
        dialect: Dialect,
        token_field: TokenLimitField,
        strip_replay: bool,
        timeout: Option<Duration>,
    ) -> Result<reqwest::Response, (Option<reqwest::StatusCode>, Option<Duration>, AppError)> {
        let (path, body) = self.wire_with(req, dialect, token_field, strip_replay);
        let mut http_req = crate::state::awake_http(self.http).post(self.url(path)).json(&body);
        if let Some(t) = timeout {
            http_req = http_req.timeout(t);
        }
        let res = self
            .auth(http_req)
            .send()
            .await
            .map_err(|e| (None, None, AppError::from(e)))?;
        let status = res.status();
        let res = no_web_page(res, &self.url(path)).await.map_err(|e| (Some(status), None, e))?;
        if !res.status().is_success() {
            let status = res.status();
            let wait = retry_after(res.headers());
            // A long one is a usage limit: said in the words, which is what `limit_resume::reset_of` reads.
            let later = res.headers().get(reqwest::header::RETRY_AFTER)
                .filter(|_| status.as_u16() == 429)
                .and_then(|v| crate::tools::smart_search::retry_after(v.to_str().ok()?))
                .filter(|d| d.as_millis() as i64 > crate::limit_resume::MIN_STATED_MS)
                .map(|d| format!("\nRate limit: the provider says to try again in {}s", d.as_secs()))
                .unwrap_or_default();
            let body = res.text().await.unwrap_or_default();
            return Err((
                Some(status),
                wait.or_else(|| stated_wait(&body)),
                AppError::Provider(format!("{} {status}: {body}{later}", &path[1..])),
            ));
        }
        Ok(res)
    }
}

/// An open streaming reply and the protocol it speaks, so the consumer can
/// read it without asking the client again.
pub struct LlmStream {
    pub response: reqwest::Response,
    pub dialect: Dialect,
    /// How long it may go silent; no limit unless the caller sets one.
    pub quiet: crate::llm::streaming::Quiet,
}

/// User messages in a row, as one. The app's own notes go as user messages, so there often are some, and a server that wants
/// user and assistant to take turns (Perplexity, Mistral's chat templates) refuses the whole request.
fn join_user_messages(msgs: &mut Vec<serde_json::Value>) {
    use serde_json::Value;
    let parts = |content: Value| match content {
        Value::Array(parts) => parts,
        text => vec![serde_json::json!({ "type": "text", "text": text })],
    };
    msgs.dedup_by(|next, kept| {
        if next["role"] != "user" || kept["role"] != "user" || next.get("name") != kept.get("name") {
            return false;
        }
        kept["content"] = match (kept["content"].take(), next["content"].take()) {
            (Value::String(a), Value::String(b)) => format!("{a}\n\n{b}").into(),
            (Value::Null, one) | (one, Value::Null) => one,
            (a, b) => [parts(a), parts(b)].concat().into(),
        };
        true
    });
}

/// Did the provider reject the request itself, as opposed to failing to serve
/// it? 400 and 422 are how OpenAI-compatible servers report an unrecognised
/// field; 404 covers the shims that route on the request body and can't find a
/// handler for one carrying an option they don't implement.
fn rejects_the_request(status: Option<reqwest::StatusCode>) -> bool {
    matches!(
        status.map(|s| s.as_u16()),
        Some(400) | Some(404) | Some(422)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::StatusCode;
    use std::time::Instant;

    fn code(n: u16) -> Option<StatusCode> {
        Some(StatusCode::from_u16(n).unwrap())
    }

    #[test]
    fn a_busy_provider_is_retried_and_a_broken_request_is_not() {
        assert!(is_transient(code(429)), "rate limit");
        assert!(is_transient(code(500)));
        assert!(is_transient(code(503)));
        assert!(is_transient(None), "a socket that never answered");

        // These fail identically the second time; retrying only delays the
        // message that explains them.
        assert!(!is_transient(code(401)), "a bad key");
        assert!(!is_transient(code(404)), "a model that does not exist");
        assert!(!is_transient(code(400)));
    }

    /// An address without http://, or a key with a line break in it: no try can send that, so it is said at once.
    #[tokio::test]
    async fn a_request_that_cannot_be_made_is_not_tried_again() {
        let http = reqwest::Client::new();
        let req = ChatRequest {
            model: "m".into(), messages: vec![], temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
        };
        for (base, key) in [("localhost:1234/v1", None), ("http://127.0.0.1:1/v1", Some("sk-a\nb"))] {
            let tries = std::sync::atomic::AtomicU32::new(0);
            let r = LlmClient::new(&http, base, key).chat_stream(&req, &|_, _, _| {
                tries.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                false
            }).await;
            assert!(r.is_err() && tries.into_inner() == 0, "{base}");
        }
    }

    /// A hotel's sign-in page is no model list, no sign that the provider is back, and no empty answer; a list that never
    /// comes is given up.
    #[tokio::test]
    async fn on_a_bad_network_nothing_is_taken_for_an_answer() {
        use crate::error::bad_net::{behind, ends, Net};
        let http = reqwest::Client::new();
        let req = ChatRequest {
            model: "m".into(), messages: vec![], temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
        };
        for net in [Net::Hotel, Net::Portal] {
            let hotel = behind(net).await;
            let client = LlmClient::new(&http, &hotel, None);
            assert!(client.probe(Duration::from_secs(5)).await.unwrap_err().contains("a web page"), "{net:?}");
            for e in [client.list_models_detailed().await.err(), client.embed_patiently("m", &["a".into()], &mut 3).await.err(), client.chat_stream(&req, &|_, _, _| panic!("asked again at once")).await.err()] {
                let e = e.expect("taken for an answer").to_string();
                assert!(e.starts_with(&hotel) && e.contains("sign in to it first"), "{net:?} {e}");
            }
        }
        assert!(ends(LlmClient::new(&http, &behind(Net::Silent).await, None).list_models_detailed()).await.is_err());
    }

    /// A gateway's own error page is the provider's trouble: tried again, and said with its status.
    #[tokio::test]
    async fn a_gateways_error_page_is_still_tried_again_in_its_own_words() {
        use axum::{http::StatusCode, response::Html};
        let app = axum::Router::new().fallback(|| async { (StatusCode::BAD_GATEWAY, Html("<h1>Bad gateway</h1>")) });
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let req = ChatRequest {
            model: "m".into(), messages: vec![], temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
        };
        let tries = std::sync::atomic::AtomicU32::new(0);
        let http = reqwest::Client::new();
        let client = LlmClient::new(&http, &base, None);
        let e = client.chat_stream(&req, &|_, _, _| { tries.fetch_add(1, std::sync::atomic::Ordering::Relaxed); false }).await.err().unwrap().to_string();
        assert!(tries.into_inner() == 1 && e.contains("chat/completions 502 Bad Gateway: <h1>"), "{e}");
        let e = client.embed("m", &["a".into()]).await.err().unwrap().to_string();
        assert!(e.contains("embeddings 502 Bad Gateway: <h1>"), "{e}");
    }

    /// The network isn't back yet when the computer has just woken: no reason to move to the stand-in at once.
    #[tokio::test]
    async fn just_woken_a_zone_with_a_stand_in_waits_for_the_network() {
        let req = ChatRequest {
            model: "m".into(), messages: vec![], temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
        };
        let http = reqwest::Client::new();
        for woke in [false, true] {
            crate::state::WOKE.set(woke);
            let tries = std::sync::atomic::AtomicU32::new(0);
            let r = LlmClient::new(&http, "http://127.0.0.1:9/v1", None).fail_fast(true).chat_stream(&req, &|_, _, _| {
                tries.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                false
            }).await;
            assert!(r.is_err() && tries.into_inner() == u32::from(woke), "woke: {woke}");
        }
    }

    /// llama.cpp answers 503 "Loading model" for as long as it takes, a minute or more for a big one: none of the tries is spent on that.
    #[tokio::test]
    async fn a_model_still_loading_is_waited_for() {
        use axum::{http::StatusCode, response::IntoResponse, routing::post, Json};
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = asked.clone();
        let app = axum::Router::new().route("/v1/chat/completions", post(move || async move {
            match count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
                0 | 1 => (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "error": { "code": 503, "message": "Loading model", "type": "unavailable_error" } }))).into_response(),
                _ => "data: [DONE]\n\n".into_response(),
            }
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let req = ChatRequest {
            model: "m".into(), messages: vec![], temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
        };
        let tries = std::sync::Mutex::new(vec![]);
        let r = LlmClient::new(&reqwest::Client::new(), &base, None).chat_stream(&req, &|n, _, _| { tries.lock().unwrap().push(n); true }).await;
        assert!(r.is_ok());
        let tries = tries.into_inner().unwrap();
        assert!(!tries.is_empty() && tries.iter().all(|n| *n == 0), "{tries:?}");
        // T467: a title or a summary waits too.
        asked.store(0, std::sync::atomic::Ordering::Relaxed);
        let _ = LlmClient::new(&reqwest::Client::new(), &base, None).waits_for_load().chat_completion(&req).await;
        assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 3);
    }

    /// T467: a server that never finishes loading ends the wait once, in plain words, not with ten tries more; and where
    /// another zone can answer, that isn't waited for at all.
    #[tokio::test]
    async fn a_load_that_never_ends_is_given_up_once() {
        use axum::{http::StatusCode, routing::post};
        let app = axum::Router::new().route("/v1/chat/completions", post(|| async { (StatusCode::SERVICE_UNAVAILABLE, r#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#) }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let req = ChatRequest {
            model: "m".into(), messages: vec![], temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
        };
        let http = reqwest::Client::new();
        let t = std::time::Instant::now();
        let e = LlmClient::new(&http, &base, None).waits_for_load().chat_completion(&req).await.err().unwrap().to_string();
        assert!(e.contains("still loading") && t.elapsed() >= LONGEST_LOAD, "{e}");
        assert!(is_loading(&LlmClient::new(&http, &base, None).chat_completion(&req).await.err().unwrap().to_string()));
        for stand_in in [false, true] {
            let tries = std::sync::Mutex::new(vec![]);
            let t = std::time::Instant::now();
            let e = LlmClient::new(&http, &base, None).fail_fast(stand_in).chat_stream(&req, &|n, _, _| { tries.lock().unwrap().push(n); true }).await.err().unwrap().to_string();
            let tries = tries.into_inner().unwrap();
            assert!(tries.iter().all(|n| *n == 0), "{tries:?}");
            assert_eq!((tries.is_empty(), t.elapsed() < LONGEST_LOAD), (stand_in, stand_in));
            assert_eq!(e.contains("still loading"), !stand_in, "{e}");
        }
    }

    /// A message too long for the model is refused whatever fields it carries: the next one still asks for thinking and counts.
    #[tokio::test]
    async fn a_refusal_for_another_reason_turns_nothing_off() {
        use axum::{http::StatusCode, response::IntoResponse, routing::post, Json};
        static LONG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let app = axum::Router::new().route("/v1/chat/completions", post(|Json(b): Json<serde_json::Value>| async move {
            let has = |k: &str| b.get(k).is_some();
            match b["model"].as_str().unwrap() {
                "long" => {
                    LONG.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    (StatusCode::BAD_REQUEST, "context length exceeded").into_response()
                }
                "name" => (StatusCode::BAD_REQUEST, "unknown model").into_response(),
                "plain" if has("stream_options") || has("reasoning_effort") => (StatusCode::BAD_REQUEST, "unknown field").into_response(),
                _ => "data: [DONE]\n\n".into_response(),
            }
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let client = LlmClient::new(&http, &base, None);
        let ask = crate::llm::thinking::Ask { enabled: true, level: "high".into(), style: crate::llm::thinking::Control::Effort, off: None };
        let req = |model: &str| ChatRequest {
            model: model.into(), messages: vec![], temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
            reasoning_effort: Some("high".into()), chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: Some(ask.clone()),
            stream_options: Some(serde_json::json!({ "include_usage": true })), stream: true,
        };
        for model in ["long", "name"] {
            assert!(client.chat_stream(&req(model), &|_, _, _| false).await.is_err());
            let next = client.prepared(&req(model));
            assert!(next.reasoning_effort.is_some() && next.stream_options.is_some(), "nothing was learned from {model}");
        }
        assert_eq!(LONG.load(std::sync::atomic::Ordering::Relaxed), 1, "as long without them: not asked again");
        // Two fields at fault and neither named: one is learned from each message.
        for _ in 0..2 {
            assert!(client.chat_stream(&req("plain"), &|_, _, _| false).await.is_ok());
        }
        let next = client.prepared(&req("plain"));
        assert!(next.reasoning_effort.is_none() && next.stream_options.is_none(), "what the provider really refuses is not sent again");
    }

    /// Claude through its API refuses `temperature` and `top_p` by name: left out, then remembered for that model. A
    /// value merely out of range is dropped for that request only.
    #[tokio::test]
    async fn refused_sampling_settings_are_left_out_and_remembered() {
        use axum::{http::StatusCode, response::IntoResponse, routing::post, Json};
        static SENT: Mutex<Vec<(bool, bool)>> = Mutex::new(Vec::new());
        let app = axum::Router::new().route("/v1/chat/completions", post(|Json(b): Json<serde_json::Value>| async move {
            let (t, p) = (b.get("temperature").is_some(), b.get("top_p").is_some());
            SENT.lock().unwrap().push((t, p));
            match b["model"].as_str().unwrap() {
                "new" if t => (StatusCode::BAD_REQUEST, "`temperature` is deprecated for this model.").into_response(),
                "new" if p => (StatusCode::BAD_REQUEST, "`top_p` is deprecated for this model.").into_response(),
                "picky" if t => (StatusCode::BAD_REQUEST, "temperature: range is 0 to 1").into_response(),
                _ => "data: [DONE]\n\n".into_response(),
            }
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let client = LlmClient::new(&http, &base, None);
        let req = |model: &str| ChatRequest {
            model: model.into(), messages: vec![], temperature: Some(1.5), max_tokens: None, top_p: Some(0.9), tools: None, tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
        };
        let ask = |model: &'static str| {
            let (client, req) = (&client, req(model));
            async move {
                SENT.lock().unwrap().clear();
                client.chat_stream(&req, &|_, _, _| false).await.unwrap();
                SENT.lock().unwrap().clone()
            }
        };
        assert_eq!(ask("new").await, [(true, true), (false, true), (false, false)], "first request as asked");
        assert_eq!(ask("new").await, [(false, false)]);
        for _ in 0..2 {
            assert_eq!(ask("picky").await, [(true, true), (false, true)]);
        }
    }

    /// A local server that takes no switch for thinking was asked with it first on every message, and every title.
    #[tokio::test]
    async fn a_local_server_that_refuses_the_switch_is_asked_with_it_once() {
        use crate::llm::thinking::{controls_with, Control, Hint};
        use axum::{http::StatusCode, response::IntoResponse, routing::post, Json};
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        static REFUSED: AtomicUsize = AtomicUsize::new(0);
        let app = axum::Router::new().route("/v1/chat/completions", post(|Json(b): Json<serde_json::Value>| async move {
            if b.get("chat_template_kwargs").is_some() || b.get("reasoning_effort").is_some() {
                REFUSED.fetch_add(1, SeqCst);
                return (StatusCode::BAD_REQUEST, "unknown field chat_template_kwargs").into_response();
            }
            Json(serde_json::json!({ "choices": [{ "message": { "role": "assistant", "content": "ok" } }] })).into_response()
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let client = LlmClient::new(&http, &base, None);
        let request = |on: bool, control: Option<Control>| {
            let c = controls_with("small-model", &base, on, "medium", &Hint { control, ..Default::default() });
            ChatRequest {
                model: "small-model".into(), messages: vec![], temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
                reasoning_effort: c.reasoning_effort, chat_template_kwargs: c.chat_template_kwargs, thinking_extra: c.extra, thinking_ask: c.ask, stream_options: None, stream: false,
            }
        };
        for (on, control, times, refused) in [(true, None, 3, 1), (false, None, 3, 1), (true, Some(Control::Toggle), 2, 2)] {
            for _ in 0..times {
                client.chat_completion(&request(on, control)).await.unwrap();
            }
            assert_eq!(REFUSED.swap(0, SeqCst), refused, "thinking {on}, chosen by the user: {}", control.is_some());
        }
        let plain = ChatRequest { reasoning_effort: None, chat_template_kwargs: None, thinking_ask: None, ..request(false, None) };
        for _ in 0..3 {
            crate::commands::chats::request_quietly(&client, plain.clone()).await.unwrap();
        }
        assert!(REFUSED.load(SeqCst) <= 1, "titles: {}", REFUSED.load(SeqCst));
    }

    /// Refused only while thinking, the setting was left out with thinking off too: where the shape is not a guess, the two
    /// were remembered as one.
    #[tokio::test]
    async fn a_setting_refused_while_thinking_is_still_sent_without() {
        use crate::llm::thinking::{controls_with, Control, Hint};
        use axum::{http::StatusCode, response::IntoResponse, routing::post, Json};
        let app = axum::Router::new().route("/v1/chat/completions", post(|Json(b): Json<serde_json::Value>| async move {
            let on = b["thinking"]["type"] == "enabled" || b["reasoning"]["effort"].is_string() || b["chat_template_kwargs"]["enable_thinking"] == true || b["reasoning_effort"] == "high" || b["enable_thinking"] == true;
            match b.get("top_p") {
                Some(_) if on => (StatusCode::BAD_REQUEST, "`top_p` is not supported with thinking.").into_response(),
                p => format!("data: {}\n\n", p.is_some()).into_response(),
            }
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let client = LlmClient::new(&http, &base, None);
        for style in [Control::Budget, Control::ReasoningObject, Control::Toggle, Control::ThinkingObject, Control::EnableThinking, Control::Effort] {
            for on in [true, false, true] {
                let c = controls_with("m", &base, on, "high", &Hint { control: Some(style), ..Default::default() });
                let req = ChatRequest {
                    model: format!("{style:?}"), messages: vec![], temperature: None, max_tokens: None, top_p: Some(0.9), tools: None, tool_choice: None,
                    reasoning_effort: c.reasoning_effort, chat_template_kwargs: c.chat_template_kwargs, thinking_extra: c.extra, thinking_ask: c.ask, stream_options: None, stream: true,
                };
                let sent = client.chat_stream(&req, &|_, _, _| false).await.unwrap().response.text().await.unwrap();
                assert_eq!(sent.trim(), format!("data: {}", !on), "{style:?}, thinking {on}");
            }
        }
    }

    /// OpenAI: temperature is "only supported" with effort `none` on GPT-5.2 and 5.4
    /// (https://developers.openai.com/api/docs/guides/latest-model?model=gpt-5.4).
    #[test]
    fn gpt_5_keeps_its_temperature_only_with_thinking_off() {
        let http = Client::new();
        let sent = |effort: Option<&str>| {
            let req = ChatRequest {
                model: "gpt-5.4".into(), messages: vec![], temperature: Some(0.3), max_tokens: None, top_p: None, tools: None, tool_choice: None,
                reasoning_effort: effort.map(Into::into), chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
            };
            let (_, v) = LlmClient::new(&http, "https://api.openai.com/v1", None).wire_with(&req, Dialect::ChatCompletions, TokenLimitField::MaxTokens, false);
            v.get("temperature").is_some()
        };
        assert_eq!([sent(Some("none")), sent(Some("low")), sent(None)], [true, false, false]);
    }

    /// A refusal that doesn't say what it refuses costs the token counts only where they were at fault.
    #[tokio::test]
    async fn thinking_refused_without_a_name_keeps_the_token_counts() {
        use axum::{http::StatusCode, response::IntoResponse, routing::post, Json};
        let app = axum::Router::new().route("/v1/chat/completions", post(|Json(b): Json<serde_json::Value>| async move {
            let has = |k: &str| b.get(k).is_some();
            match has("reasoning_effort") || has("chat_template_kwargs") && b["model"] == "none" || has("reasoning") || has("think") || has("thinking") {
                true => (StatusCode::BAD_REQUEST, "bad request").into_response(),
                false => format!("data: {}\n\n", has("stream_options")).into_response(),
            }
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let client = LlmClient::new(&http, &base, None);
        let ask = crate::llm::thinking::Ask { enabled: true, level: "high".into(), style: crate::llm::thinking::Control::Effort, off: None };
        for (model, guessed) in [("template", true), ("none", true), ("none", false)] {
            let req = ChatRequest {
                model: model.into(), messages: vec![], temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
                reasoning_effort: Some("high".into()), chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: guessed.then(|| ask.clone()),
                stream_options: Some(serde_json::json!({ "include_usage": true })), stream: true,
            };
            client.chat_stream(&req, &|_, _, _| false).await.unwrap();
            // By the second message at the latest.
            let said = client.chat_stream(&req, &|_, _, _| false).await.unwrap().response.text().await.unwrap();
            assert_eq!(said, "data: true\n\n", "{model} {guessed}");
        }
    }

    #[tokio::test]
    async fn embeddings_wait_out_a_busy_server() {
        use axum::{http::StatusCode, response::IntoResponse, routing::post, Json};
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let n = calls.clone();
        let app = axum::Router::new().route("/embeddings", post(move || async move {
            match n.fetch_add(1, std::sync::atomic::Ordering::Relaxed) {
                0 => StatusCode::TOO_MANY_REQUESTS.into_response(),
                1 => StatusCode::SERVICE_UNAVAILABLE.into_response(),
                2 | 3 => Json(serde_json::json!({ "data": [{ "index": 0, "embedding": [1.0] }] })).into_response(),
                4 => StatusCode::UNAUTHORIZED.into_response(),
                _ => StatusCode::TOO_MANY_REQUESTS.into_response(),
            }
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let client = LlmClient::new(&http, &base, None);
        let (text, mut patience) = (["a".to_string()], 2);
        let asked = || calls.load(std::sync::atomic::Ordering::Relaxed);
        assert_eq!(client.embed_patiently("m", &text, &mut patience).await.unwrap(), [[1.0]]);
        assert_eq!(patience, EMBED_RETRIES, "an answer brings it back");
        client.embed_patiently("m", &text, &mut patience).await.unwrap();
        assert!(client.embed_patiently("m", &text, &mut patience).await.is_err() && asked() == 5, "a bad key is not tried again");
        patience = 1;
        assert!(client.embed_patiently("m", &text, &mut patience).await.is_err() && asked() == 7);
        assert!(client.embed_patiently("m", &text, &mut patience).await.is_err() && asked() == 8, "the next file doesn't wait again");
    }

    #[test]
    fn backoff_doubles_and_is_capped() {
        // Same jitter throughout, so this measures the curve rather than luck.
        let at = |n| backoff_delay(n, 1.0).as_millis();
        assert_eq!(at(1), BASE_BACKOFF_MS as u128);
        assert_eq!(at(2), (BASE_BACKOFF_MS * 2) as u128);
        assert_eq!(at(3), (BASE_BACKOFF_MS * 4) as u128);
        assert_eq!(at(20), MAX_BACKOFF_MS as u128, "capped, and no overflow");
    }

    /// The reason jitter is here at all: seven panel members that all wait the
    /// same 1s arrive together and trigger the same limit again.
    #[test]
    fn jitter_spreads_retries_without_ever_waiting_nothing() {
        let low = backoff_delay(3, 0.0);
        let high = backoff_delay(3, 0.999);
        assert!(low < high, "{low:?} !< {high:?}");
        assert!(low.as_millis() >= 50, "a retry that waits no time is a second request");
    }

    #[test]
    fn retry_after_is_read_and_clamped() {
        let secs = |s: f64| Some(Duration::from_secs_f64(s));
        for (body, want) in [
            (r#"{"details":[{"@type":"type.googleapis.com/google.rpc.RetryInfo","retryDelay": "1.5s"}]}"#, secs(1.5)),
            (r#"{"error":{"details":[{"retryDelay":"12s"}]}}"#, secs(12.0)),
            ("Rate limit reached. Please try again in 300ms.", secs(0.3)),
            ("Please try again in 6.5s. Visit the page", secs(6.5)),
            ("Please retry in 42.5s.", Some(MAX_RETRY_AFTER)),
            ("try again in 1m30s", Some(MAX_RETRY_AFTER)),
            // Longer than every retry together, a day's quota, and nonsense.
            ("try again in 6m0s", None),
            (r#"quotaId: "GenerateRequestsPerDayPerProjectPerModel", "retryDelay": "30s""#, None),
            ("on requests per day (RPD). Please try again in 8s", None),
            ("try again in -5s", None),
            ("try again in 99999999999999999999h", None),
            ("try again in 0s", None),
            (r#"{"retryDelay":"soon"}"#, None),
            ("try again later", None),
        ] {
            assert_eq!(stated_wait(body), want, "{body}");
        }
        let mut h = reqwest::header::HeaderMap::new();
        h.insert(reqwest::header::RETRY_AFTER, "7".parse().unwrap());
        assert_eq!(retry_after(&h), Some(Duration::from_secs(7)));

        // A provider asking for ten minutes is telling us to fail instead.
        h.insert(reqwest::header::RETRY_AFTER, "600".parse().unwrap());
        assert_eq!(retry_after(&h), Some(MAX_RETRY_AFTER));

        // An HTTP-date form is valid per the RFC and not understood here; the
        // fallback is the ordinary backoff, not a panic.
        h.insert(reqwest::header::RETRY_AFTER, "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap());
        assert_eq!(retry_after(&h), None);
    }

    /// The stop button, from the inside: a hook that says no ends the wait
    /// instead of sleeping out the full backoff.
    #[tokio::test]
    async fn a_refusing_hook_abandons_the_wait() {
        let seen = std::sync::Mutex::new(Vec::new());
        let start = Instant::now();
        let kept = wait_out(Duration::from_secs(8), 2, &|attempt, max, left| {
            seen.lock().unwrap().push((attempt, max, left));
            false
        })
        .await;
        assert!(!kept, "the hook said stop");
        assert_eq!(*seen.lock().unwrap(), vec![(2, MAX_RETRIES, 8)]);
        assert!(start.elapsed() < Duration::from_secs(1), "and it did not sleep");
    }

    #[tokio::test]
    async fn a_wait_counts_down_to_zero() {
        let seen = std::sync::Mutex::new(Vec::new());
        let kept = wait_out(Duration::from_millis(1_200), 1, &|_, _, left| {
            seen.lock().unwrap().push(left);
            true
        })
        .await;
        assert!(kept);
        assert_eq!(*seen.lock().unwrap(), vec![2, 1, 0], "rounded up, ending at zero");
    }

    #[test]
    fn reasoning_content_is_replayed_only_for_deepseek_with_tools() {
        use crate::llm::types::{ChatMessage, FunctionCall, MessageContent, Tool, ToolCall, ToolFunction};
        let http = Client::new();
        let tc = |id: &str| ToolCall {
            id: id.into(),
            call_type: "function".into(),
            function: FunctionCall { name: "read".into(), arguments: "{}".into() },
            replay: None,
        };
        let sample_tool = vec![Tool {
            tool_type: "function".into(),
            function: ToolFunction { name: "read".into(), description: "read".into(), parameters: serde_json::json!({}) },
        }];
        let req = ChatRequest {
            model: "deepseek-chat".into(),
            messages: vec![
                ChatMessage { role: "user".into(), content: Some(MessageContent::Text("turn 1".into())), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None },
                ChatMessage { role: "assistant".into(), content: Some(MessageContent::Text("plain answer".into())), tool_calls: None, tool_call_id: None, name: None, reasoning_content: Some("turn 1 thought".into()) },
                ChatMessage { role: "user".into(), content: Some(MessageContent::Text("turn 2".into())), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None },
                ChatMessage { role: "assistant".into(), content: None, tool_calls: Some(vec![tc("c2")]), tool_call_id: None, name: None, reasoning_content: Some("turn 2 thought".into()) },
                ChatMessage { role: "tool".into(), content: Some(MessageContent::Text("r2".into())), tool_calls: None, tool_call_id: Some("c2".into()), name: None, reasoning_content: None },
            ],
            temperature: None,
            max_tokens: None,
            top_p: None,
            tools: Some(sample_tool),
            tool_choice: None,
            reasoning_effort: None,
            chat_template_kwargs: None,
            thinking_extra: Default::default(),
            thinking_ask: None,
            stream_options: None,
            stream: true,
        };

        // DeepSeek with tools keeps reasoning_content across ALL previous assistant turns (even non-tool turns, and even with no thinking field sent because thinking is on by default).
        let ds = LlmClient::new(&http, "https://api.deepseek.com/v1", None);
        let (_, ds_body) = ds.wire(&req);
        assert_eq!(ds_body["messages"][1]["reasoning_content"], "turn 1 thought");
        assert_eq!(ds_body["messages"][3]["reasoning_content"], "turn 2 thought");

        // Without tools, DeepSeek ignores reasoning_content so we omit it.
        let mut no_tools = req.clone();
        no_tools.tools = None;
        let (_, no_tools_body) = ds.wire(&no_tools);
        assert!(no_tools_body["messages"][1].get("reasoning_content").is_none());
        assert!(no_tools_body["messages"][3].get("reasoning_content").is_none());

        // Fallback to another maker strips reasoning_content completely (byte-for-byte identical to a request without it).
        let mut other_req = req.clone();
        other_req.model = "gpt-4o".into();
        let mut clean_req = other_req.clone();
        for m in &mut clean_req.messages {
            m.reasoning_content = None;
        }
        let openai = LlmClient::new(&http, "https://api.openai.com/v1", None);
        let (_, fallback_body) = openai.wire(&other_req);
        let (_, clean_body) = openai.wire(&clean_req);
        assert_eq!(fallback_body, clean_body);
        assert!(fallback_body["messages"][1].get("reasoning_content").is_none());

        // Assistant messages with no stored thinking (e.g. old chat or fallback into DeepSeek) get empty reasoning_content.
        let mut into_ds = clean_req;
        into_ds.model = "deepseek-chat".into();
        let (_, into_ds_body) = ds.wire(&into_ds);
        assert_eq!(into_ds_body["messages"][1]["reasoning_content"], "");
        assert_eq!(into_ds_body["messages"][3]["reasoning_content"], "");

        // When thinking is explicitly disabled on DeepSeek, reasoning_content is omitted.
        let mut disabled = req.clone();
        disabled.thinking_extra.insert("thinking".into(), serde_json::json!({"type": "disabled"}));
        let (_, dis_body) = ds.wire(&disabled);
        assert!(dis_body["messages"][1].get("reasoning_content").is_none());
    }

    /// Mistral's templates and Perplexity refuse two user messages in a row, which the app's own notes are.
    #[test]
    fn user_messages_in_a_row_go_as_one() {
        let msg = |role: &str, content: MessageContent| ChatMessage { role: role.into(), content: Some(content), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None };
        let text = |role: &str, t: &str| msg(role, MessageContent::Text(t.into()));
        let picture = || MessageContent::Parts(vec![ContentPart::ImageUrl { image_url: crate::llm::types::ImageUrl { url: "data:x".into(), detail: None } }]);
        let req = ChatRequest {
            model: "m".into(),
            messages: vec![text("system", "s"), text("user", "a"), text("user", "b"), text("user", "c"), text("assistant", "d"), text("assistant", "e"), msg("user", picture()), text("user", "f")],
            temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None, reasoning_effort: None, chat_template_kwargs: None,
            thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
        };
        let (_, body) = LlmClient::new(&reqwest::Client::new(), "http://127.0.0.1:1/v1", None).wire(&req);
        let sent = body["messages"].as_array().unwrap();
        assert_eq!(sent.iter().map(|m| m["role"].as_str().unwrap()).collect::<Vec<_>>(), ["system", "user", "assistant", "assistant", "user"]);
        assert_eq!(sent[1]["content"], "a\n\nb\n\nc");
        assert_eq!((&sent[4]["content"][0]["image_url"]["url"], &sent[4]["content"][1]), (&serde_json::json!("data:x"), &serde_json::json!({ "type": "text", "text": "f" })));
    }

    #[test]
    fn a_user_message_without_content_leaves_the_other_ones_text_plain() {
        let (none, text) = (|| serde_json::json!({ "role": "user", "content": null }), || serde_json::json!({ "role": "user", "content": "a" }));
        for mut msgs in [vec![none(), text()], vec![text(), none()], vec![serde_json::json!({ "role": "user" }), text(), none()]] {
            join_user_messages(&mut msgs);
            assert_eq!(msgs, [text()]);
        }
    }

    #[test]
    fn a_thought_signature_goes_back_only_to_the_model_that_gave_it() {
        const GOOGLE: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
        let call = |id: &str, sig: Option<&str>| ToolCall {
            id: id.into(),
            call_type: "function".into(),
            function: FunctionCall { name: "read".into(), arguments: "{}".into() },
            replay: sig.map(|s| Replay {
                base_url: format!("{GOOGLE}/"),
                model: "gemini-3-pro".into(),
                data: serde_json::json!({ "extra_content": { "google": { "thought_signature": s } } }),
            }),
        };
        let step = |calls| ChatMessage { role: "assistant".into(), content: None, tool_calls: Some(calls), tool_call_id: None, name: None, reasoning_content: None };
        let mut req = ChatRequest {
            model: "gemini-3-pro".into(),
            messages: vec![step(vec![call("a", Some("S1")), call("b", None)]), step(vec![call("c", Some("S2"))]), step(vec![call("d", None), call("e", None)])],
            temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None, reasoning_effort: None, chat_template_kwargs: None,
            thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true,
        };
        let http = Client::new();
        let sent = |base: &str, req: &ChatRequest, stand_ins: bool| -> Vec<Option<String>> {
            let (_, v) = LlmClient::new(&http, base, None).wire_with(req, Dialect::ChatCompletions, TokenLimitField::MaxTokens, stand_ins);
            v["messages"].as_array().unwrap().iter().flat_map(|m| m["tool_calls"].as_array().unwrap().clone())
                .map(|c| c.get("extra_content").map(|e| e["google"]["thought_signature"].as_str().unwrap().to_string())).collect()
        };
        let some = |s: &str| Some(s.to_string());
        let skip = || some("skip_thought_signature_validator");
        assert_eq!(sent(GOOGLE, &req, false), [some("S1"), None, some("S2"), skip(), None]);
        assert_eq!(sent(GOOGLE, &req, true), [skip(), None, skip(), skip(), None], "after they were refused");
        assert_eq!(sent("https://openrouter.ai/api/v1", &req, false), [None, None, None, None, None], "another provider");
        req.model = "gemini-3-flash".into();
        assert_eq!(sent(GOOGLE, &req, false), [skip(), None, skip(), skip(), None], "another model");
        for (base, model) in [(GOOGLE, "gemini-2.5-pro"), ("https://api.openai.com/v1", "gpt-4o"), ("https://api.deepseek.com", "deepseek-chat")] {
            req.model = model.into();
            assert_eq!(sent(base, &req, false), [None, None, None, None, None], "{model}");
        }
    }

    /// OpenAI's own answer for a model that is not on chat/completions; the next request goes straight to the other.
    #[tokio::test]
    async fn a_model_only_on_responses_is_asked_there_and_remembered() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(Mutex::new(Vec::<(String, serde_json::Value)>::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 16_384];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let raw = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = raw.split(' ').nth(1).unwrap_or("").to_string();
                log.lock().unwrap().push((path.clone(), serde_json::from_str(raw.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or_default()));
                let (status, body) = if path.ends_with("/responses") {
                    ("200 OK", r#"{"output":[{"type":"message","content":[{"type":"output_text","text":"hi"}]}]}"#)
                } else {
                    ("404 Not Found", r#"{"error":{"message":"This model is only supported in v1/responses and not in v1/chat/completions."}}"#)
                };
                let _ = sock.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        let http = Client::new();
        let client = LlmClient::new(&http, &base, None);
        let req = ChatRequest {
            model: "new-model".into(), messages: vec![], temperature: Some(0.4), max_tokens: None, top_p: None,
            tools: Some(vec![Tool { tool_type: "function".into(), function: ToolFunction { name: "read".into(), description: "".into(), parameters: serde_json::json!({}) } }]),
            tool_choice: None, reasoning_effort: Some("low".into()), chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: false,
        };
        for _ in 0..2 {
            let said = client.chat_completion(&req).await.unwrap();
            assert!(matches!(&said.choices[0].message.content, Some(MessageContent::Text(t)) if t == "hi"));
        }
        let seen = seen.lock().unwrap();
        let paths: Vec<&str> = seen.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["/v1/chat/completions", "/v1/responses", "/v1/responses"]);
        let body = &seen[1].1;
        assert_eq!((&body["store"], &body["tools"][0]["strict"], &body["reasoning"]["effort"]), (&false.into(), &false.into(), &"low".into()));
        assert!(body.get("temperature").is_none());
    }

    #[tokio::test]
    async fn refused_thinking_off_is_remembered_without_disabling_thinking_on() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen_srv = seen.clone();

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let mut buf = vec![0u8; 16_384];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let raw = String::from_utf8_lossy(&buf[..n]);
                let body_str = raw.split("\r\n\r\n").nth(1).unwrap_or("");
                let body: serde_json::Value = serde_json::from_str(body_str).unwrap_or_default();
                seen_srv.lock().unwrap().push(body.clone());

                let rejects = body.get("reasoning_effort").and_then(|v| v.as_str()) == Some("none")
                    || body.get("reasoning").is_some()
                    || body.get("thinking").is_some()
                    || body.get("enable_thinking").is_some();
                let resp = if rejects {
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: 48\r\n\r\n{\"error\":{\"message\":\"reasoning_effort invalid\"}}"
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: 14\r\n\r\ndata: [DONE]\n\n"
                };
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let http = Client::new();
        let base = format!("http://{addr}/v1");
        let client = LlmClient::new(&http, &base, None);
        let mk_req = |enabled: bool| {
            let c = crate::llm::thinking::controls_with(
                "gemini-2.5-flash",
                "https://generativelanguage.googleapis.com/v1beta/openai",
                enabled,
                "high",
                &crate::llm::thinking::Hint::default(),
            );
            ChatRequest {
                model: "gemini-2.5-flash".into(),
                messages: vec![],
                temperature: None,
                max_tokens: None,
                top_p: None,
                tools: None,
                tool_choice: None,
                reasoning_effort: c.reasoning_effort,
                chat_template_kwargs: c.chat_template_kwargs,
                thinking_extra: c.extra,
                thinking_ask: c.ask,
                stream_options: None,
                stream: true,
            }
        };

        // First thinking-off call probes and succeeds after stripping the refused off-fields.
        client.chat_stream(&mk_req(false), &|_, _, _| true).await.unwrap();
        let after_first = seen.lock().unwrap().len();
        assert!(after_first > 1, "first call should have retried after 400");

        // Second thinking-off call remembers the refusal and succeeds in one request.
        client.chat_stream(&mk_req(false), &|_, _, _| true).await.unwrap();
        assert_eq!(seen.lock().unwrap().len(), after_first + 1, "second off call must not pay a 400");

        // Turning thinking back ON still sends reasoning_effort: high.
        client.chat_stream(&mk_req(true), &|_, _, _| true).await.unwrap();
        let last = seen.lock().unwrap().last().unwrap().clone();
        assert_eq!(last["reasoning_effort"], "high");

        server.abort();
    }

    #[test]
    fn openai_reasoning_models_use_max_completion_tokens_and_omit_temperature() {
        let http = Client::new();
        let client = LlmClient::new(&http, "https://api.openai.com/v1", None);
        let mk = |model: &str| ChatRequest {
            model: model.into(),
            messages: vec![],
            temperature: Some(0.2),
            max_tokens: Some(4000),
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

        for model in ["o1", "o3", "o3-mini", "o4-mini-2025-04-16", "gpt-5", "openai/gpt-5-mini", "gpt-5.4", "gpt-6-luna", "openai/gpt-7", "gpt-10.1"] {
            let (_, body) = client.wire(&mk(model));
            assert_eq!(body["max_completion_tokens"], 4000, "{model}");
            assert!(body.get("max_tokens").is_none(), "{model} must not send max_tokens");
            assert!(body.get("temperature").is_none(), "{model} must omit temperature");
        }
        for model in ["gpt-4o", "gpt-35-turbo", "gpt-oss-120b", "gpt-5-chat-latest", "openai/gpt-5.1-chat-latest", "claude-sonnet-4-6", "qwen3-32b", "deepseek-chat"] {
            let (_, body) = client.wire(&mk(model));
            assert_eq!(body["max_tokens"], 4000, "{model} must keep max_tokens");
            assert!(body.get("max_completion_tokens").is_none(), "{model}");
            assert_eq!(body["temperature"], 0.2, "{model} must keep temperature");
        }
    }

    #[tokio::test]
    async fn non_streaming_completion_retries_without_refused_temperature_or_limit_field() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen_srv = seen.clone();

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let mut buf = vec![0u8; 16_384];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let raw = String::from_utf8_lossy(&buf[..n]);
                let body_str = raw.split("\r\n\r\n").nth(1).unwrap_or("");
                let body: serde_json::Value = serde_json::from_str(body_str).unwrap_or_default();
                seen_srv.lock().unwrap().push(body.clone());

                let (status, payload) = if body.get("temperature").is_some() {
                    ("400 Bad Request", r#"{"error":{"message":"Unsupported parameter: 'temperature'"}}"#)
                } else if body.get("max_tokens").is_some() {
                    ("400 Bad Request", r#"{"error":{"message":"Unsupported parameter: 'max_tokens'. Use 'max_completion_tokens' instead."}}"#)
                } else {
                    ("200 OK", r#"{"choices":[{"message":{"role":"assistant","content":"ok"}}]}"#)
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });

        let http = Client::new();
        let client = LlmClient::new(&http, &format!("http://{addr}/v1"), None);
        let req = ChatRequest {
            model: "custom-reasoning-model".into(),
            messages: vec![],
            temperature: Some(0.2),
            max_tokens: Some(1024),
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
        let resp = client.chat_completion(&req).await.unwrap();
        assert_eq!(resp.choices.len(), 1);
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 3, "should drop temperature, then swap to max_completion_tokens");
        assert!(calls[2].get("temperature").is_none());
        assert!(calls[2].get("max_tokens").is_none());
        assert_eq!(calls[2]["max_completion_tokens"], 1024);

        server.abort();
    }
}
