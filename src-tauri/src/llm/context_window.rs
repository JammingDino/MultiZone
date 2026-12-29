//! How big a model's context window is (0.17.9).
//!
//! The meter has always shown how much context a chat carries and never how
//! much it *may* carry, because no OpenAI-compatible `/models` response says.
//! The harnesses that do show a ceiling get it from several places, and so
//! does this, in order of how much each is to be trusted:
//!
//! 1. **The provider's own model entry.** Some servers do put it on `/models`:
//!    OpenRouter as `context_length`, vLLM as `max_model_len`, a few gateways
//!    as `context_window` or `max_context_length`. When the server that will
//!    run the request says, that is the answer.
//! 2. **A local server's native API.** Ollama's `POST /api/show` reports the
//!    architecture's `context_length` (and a `num_ctx` override, when the
//!    Modelfile set one — that is the figure it will actually honour). LM
//!    Studio's `GET /api/v0/models` carries `max_context_length`, and KoboldCpp
//!    has an address of its own for it; llama.cpp and TabbyAPI say it at
//!    `/props`. These are tried only against a private address, so a cloud
//!    provider never sees a stray request.
//! 3. **The models.dev catalogue** — the community-maintained database that
//!    opencode reads: every model on every notable provider with its
//!    `limit.context`. Kept on disk under the app data dir; fetched only for a
//!    model it and the provider don't name, at most weekly, and never for a
//!    provider on this computer or its network.
//! 4. **A short table of family names**, for a model nobody has catalogued,
//!    which is mostly a local fine-tune whose name still says what it is.
//!
//! Every answer says where it came from, and the panel repeats that, because
//! a ceiling from a catalogue is a claim about the model and a ceiling from
//! the server is a fact about this deployment. Failures return `None` rather
//! than an error: this is a readout, and a provider that will not answer is
//! not a reason to blank the rest of the meter.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use crate::db::models::Provider;

/// A model's context ceiling and the evidence for it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContextWindow {
    pub tokens: i64,
    /// `provider`, `ollama`, `lmstudio`, `koboldcpp`, `catalog` or `heuristic`.
    pub source: &'static str,
}

const CATALOG_URL: &str = "https://models.dev/api.json";
const CATALOG_FILE: &str = "models-dev.json";
/// The catalogue is fetched at most this often, and only for a model nothing else knows.
const CATALOG_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// A provider is asked again after a day (sooner if its model list is shown); see [`kept_for`].
const LOOKUP_TTL: u64 = 24 * 60 * 60;
/// Seconds an answer of the provider at `base` holds: a server of the user's own may be restarted with another size, and asking it costs nothing.
fn kept_for(base: &str) -> u64 {
    if is_private_host(base) { 60 * 60 } else { LOOKUP_TTL }
}
/// When one that didn't answer counts as asked, so that it is tried again in an hour, or in a minute for a server of the user's own: they may be starting it.
fn unanswered(base: &str) -> u64 {
    let again = if is_private_host(base) { 60 } else { 60 * 60 };
    unix_now().saturating_sub(kept_for(base) - again)
}
const LOOKUP_FILE: &str = "context-windows.json";
const PROBE_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Serialize, Deserialize, Clone)]
struct Cached {
    /// When the provider was asked, Unix seconds.
    at: u64,
    tokens: Option<i64>,
    source: String,
    /// It answered, so this outlives a restart.
    #[serde(default)]
    kept: bool,
}

impl Cached {
    fn value(&self) -> Option<ContextWindow> {
        let source = ["provider", "ollama", "lmstudio", "koboldcpp", "catalog", "heuristic"].into_iter().find(|s| *s == self.source)?;
        self.tokens.map(|tokens| ContextWindow { tokens, source })
    }
}

/// What one provider's model list said, for every model at once.
#[derive(Serialize, Deserialize, Clone)]
struct Listing {
    at: u64,
    answered: bool,
    sizes: HashMap<String, i64>,
}

#[derive(Serialize, Deserialize, Default)]
struct Lookups {
    models: HashMap<String, Cached>,
    providers: HashMap<String, Listing>,
}

fn sizes_of<'a>(entries: impl Iterator<Item = (&'a str, &'a Value)>) -> HashMap<String, i64> {
    entries.filter_map(|(id, e)| Some((id.to_string(), window_field(e)?))).collect()
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Where the models.dev catalogue is cached on disk, for callers that have no
/// `AppState` in hand — a tool running inside a turn, say. Set once at startup;
/// `None` before that (and in tests), in which case only the sources that need
/// no disk are consulted.
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_data_dir(dir: PathBuf) {
    let _ = DATA_DIR.set(dir);
}

/// [`lookup`] using the startup data dir. `None` when nothing knows — or when
/// no data dir has been set, since the catalogue then has nowhere to live.
pub async fn lookup_default(
    http: &reqwest::Client,
    provider: &Provider,
    model: &str,
) -> Option<ContextWindow> {
    let dir = DATA_DIR.get()?;
    lookup(http, dir, provider, model).await
}

/// The last answers, kept on disk so a restart doesn't ask every provider again.
fn lookup_cache(dir: &Path) -> std::sync::MutexGuard<'static, Lookups> {
    static CACHE: OnceLock<Mutex<Lookups>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let kept = std::fs::read(dir.join(LOOKUP_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok());
            Mutex::new(kept.unwrap_or_default())
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn save_lookups(dir: &Path, cache: &Lookups) {
    let kept = serde_json::json!({
        "models": cache.models.iter().filter(|(_, c)| c.kept).collect::<HashMap<_, _>>(),
        "providers": cache.providers.iter().filter(|(_, l)| l.answered).collect::<HashMap<_, _>>(),
    });
    let _ = std::fs::write(dir.join(LOOKUP_FILE), kept.to_string());
}

/// The provider's list, asked at most once a day however many chats and models want a size.
async fn provider_listing(http: &reqwest::Client, dir: &Path, base: &str, api_key: Option<&str>) -> Listing {
    static ASKING: OnceLock<Mutex<HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let one = ASKING.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).entry(base.to_string()).or_default().clone();
    let _one = one.lock().await;
    if let Some(l) = lookup_cache(dir).providers.get(base).filter(|l| unix_now().saturating_sub(l.at) < kept_for(base)) {
        return l.clone();
    }
    let list = models_listed(http, base, api_key).await;
    let data = list.as_ref().and_then(|l| l.get("data")?.as_array());
    let listing = Listing {
        at: if data.is_some() { unix_now() } else { unanswered(base) },
        answered: data.is_some(),
        sizes: sizes_of(data.into_iter().flatten().filter_map(|e| Some((e.get("id")?.as_str()?, e)))),
    };
    let mut cache = lookup_cache(dir);
    cache.providers.insert(base.to_string(), listing.clone());
    save_lookups(dir, &cache);
    listing
}

fn cache_key(base: &str, model: &str) -> String {
    format!("{}\u{0}{}", base.trim_end_matches('/'), model)
}

/// The ceiling for `model` as served by `provider`, from the best source that
/// will answer, or `None` if nothing knows. Cached per provider+model for a
/// day, misses included.
pub async fn lookup(
    http: &reqwest::Client,
    app_data_dir: &Path,
    provider: &Provider,
    model: &str,
) -> Option<ContextWindow> {
    let key = cache_key(&provider.base_url, model);
    let hit = lookup_cache(app_data_dir).models.get(&key).filter(|c| unix_now().saturating_sub(c.at) < kept_for(&provider.base_url)).cloned();
    if let Some(hit) = hit {
        return hit.value();
    }
    let (value, known) = resolve(http, app_data_dir, provider, model).await;
    let entry = Cached {
        at: known.unwrap_or_else(|| unanswered(&provider.base_url)),
        tokens: value.as_ref().map(|v| v.tokens),
        source: value.as_ref().map_or("", |v| v.source).to_string(),
        kept: known.is_some(),
    };
    let mut cache = lookup_cache(app_data_dir);
    cache.models.insert(key, entry);
    save_lookups(app_data_dir, &cache);
    value
}

/// What the user's own server has room for with `model`, by its own word, as last read; no request is made. Ollama, LM
/// Studio and KoboldCpp leave out what doesn't fit and say nothing; others refuse the request.
pub fn loaded(base: &str, model: &str) -> Option<ContextWindow> {
    loaded_in(DATA_DIR.get()?, base, model)
}

fn loaded_in(dir: &Path, base: &str, model: &str) -> Option<ContextWindow> {
    let said = lookup_cache(dir).models.get(&cache_key(base, model)).and_then(Cached::value)?;
    (is_private_host(base) && !matches!(said.source, "catalog" | "heuristic")).then_some(said)
}

/// [`loaded`], asked of the server: it may have loaded the model since, or anew with another size.
async fn loaded_now(http: &reqwest::Client, dir: &Path, provider: &Provider, model: &str) -> Option<ContextWindow> {
    let base = provider.base_url.trim_end_matches('/');
    let read_at = || lookup_cache(dir).models.get(&cache_key(base, model)).map(|c| c.at);
    let before = read_at();
    {
        // One that didn't answer may only have been loading.
        let mut cache = lookup_cache(dir);
        cache.models.retain(|k, c| c.kept || *k != cache_key(base, model));
        cache.providers.retain(|k, l| l.answered || k != base);
    }
    lookup(http, dir, provider, model).await;
    let known = loaded_in(dir, base, model)?;
    if read_at() != before {
        return Some(known); // looked up just now
    }
    let key = provider.api_key.as_deref();
    let said = match known.source {
        "ollama" => from_ollama(http, base, key, model).await,
        "lmstudio" => from_lmstudio(http, base, key, model).await,
        "koboldcpp" => from_koboldcpp(http, base, key).await,
        _ => match models_entry(http, base, key, model).await.and_then(|e| window_field(&e)) {
            Some(n) => Some((n, true)),
            None => from_props(http, base, key).await,
        },
    };
    let Some((tokens, true)) = said else { return Some(known) };
    let entry = Cached { at: unix_now(), tokens: Some(tokens), source: known.source.into(), kept: true };
    let mut cache = lookup_cache(dir);
    cache.models.insert(cache_key(base, model), entry);
    if tokens != known.tokens {
        save_lookups(dir, &cache);
    }
    Some(ContextWindow { tokens, ..known })
}

/// [`loaded_now`] for a request about to go. `None` for a provider that isn't the user's own, or doesn't say.
pub async fn loaded_soon(http: &reqwest::Client, provider: &Provider, model: &str) -> Option<ContextWindow> {
    let (dir, base) = (DATA_DIR.get()?, &provider.base_url);
    if !is_private_host(base) {
        return None;
    }
    let ask = { let (http, provider, model) = (http.clone(), provider.clone(), model.to_string()); async move { loaded_now(&http, dir, &provider, &model).await } };
    soon(base, ask).await.unwrap_or_else(|| loaded(base, model))
}

impl ContextWindow {
    /// Whether the server leaves out what it has no room for without a word, rather than refuse the request.
    pub fn cuts_silently(&self) -> bool {
        matches!(self.source, "ollama" | "lmstudio" | "koboldcpp")
    }

    /// Whether older messages of a request of `size` tokens are to be left out before it goes. Where one too long is refused,
    /// only what surely would be: a chat that merely fills up is summed up after its answer, which keeps more of it.
    pub fn outgrown(&self, size: i64) -> bool {
        if self.cuts_silently() { crate::tools::rolling::outgrown(size, self.tokens) } else { size > self.tokens }
    }

    /// How its owner gives a model more room there, by the setting's own name. The two that say nothing of what they are
    /// show it in how they refused.
    pub fn more_room(&self, refusal: &str) -> &'static str {
        match self.source {
            "ollama" => "Raise Context length in Ollama's settings (OLLAMA_CONTEXT_LENGTH where it runs without them)",
            "lmstudio" => "Load it in LM Studio with a larger Context Length",
            "koboldcpp" => "Start KoboldCpp with a larger Context Size",
            _ if refusal.contains("available context size") => "Start llama.cpp with a larger --ctx-size",
            _ if refusal.contains("maximum context length") => "Load it with a larger context length (--max-model-len in vLLM)",
            _ => "Load it with a larger context length",
        }
    }
}

/// What `ask` finds out from the user's own server at `base`, for an answer that shouldn't have to wait for it: `None` when
/// that takes more than a moment, and at once for a server that did last time. It goes on by itself then, for what it keeps.
pub(crate) async fn soon<T: Send + 'static>(base: &str, ask: impl std::future::Future<Output = T> + Send + 'static) -> Option<T> {
    static SLOW: Mutex<std::collections::BTreeSet<String>> = Mutex::new(std::collections::BTreeSet::new());
    let slow = || SLOW.lock().unwrap_or_else(|e| e.into_inner());
    let (at, key) = (std::time::Instant::now(), origin_of(base));
    let wait = if slow().contains(&key) { Duration::ZERO } else { MOMENT };
    let asked = key.clone();
    let task = tokio::spawn(async move {
        let found = ask.await;
        if at.elapsed() < MOMENT {
            slow().remove(&asked);
        }
        found
    });
    let found = tokio::time::timeout(wait, task).await.ok().and_then(Result::ok);
    if found.is_none() {
        slow().insert(key);
    }
    found
}
const MOMENT: Duration = Duration::from_secs(1);

/// The user was just shown this provider's model list: take the sizes it states, and for a
/// server of their own that states none, ask again next time (its settings may have changed).
pub fn listed(app_data_dir: &Path, base: &str, models: &[crate::llm::types::ModelEntry]) {
    let values: Vec<(&str, Value)> = models.iter().map(|m| (m.id.as_str(), Value::Object(m.extra.clone()))).collect();
    let sizes = sizes_of(values.iter().map(|(id, v)| (*id, v)));
    let mut cache = lookup_cache(app_data_dir);
    for m in models {
        let key = cache_key(base, &m.id);
        match sizes.get(&m.id) {
            Some(&tokens) => {
                cache.models.insert(key, Cached { at: unix_now(), tokens: Some(tokens), source: "provider".into(), kept: true });
            }
            None if is_private_host(base) => {
                cache.models.remove(&key);
            }
            None => {}
        }
    }
    cache.providers.insert(base.trim_end_matches('/').to_string(), Listing { at: unix_now(), answered: true, sizes });
    save_lookups(app_data_dir, &cache);
}

/// The window, and when what it rests on was read; None when something didn't answer, so it is asked again soon.
async fn resolve(
    http: &reqwest::Client,
    app_data_dir: &Path,
    provider: &Provider,
    model: &str,
) -> (Option<ContextWindow>, Option<u64>) {
    let base = provider.base_url.trim_end_matches('/');
    let listing = provider_listing(http, app_data_dir, base, provider.api_key.as_deref()).await;
    let mut read_at = listing.answered.then_some(listing.at);
    let found = |tokens, source| (Some(ContextWindow { tokens, source }), read_at);
    if let Some(&t) = listing.sizes.get(model) {
        return found(t, "provider");
    }
    if is_private_host(base) {
        // Not loaded yet, it said what the model could take: asked again in a minute, when a request may have loaded it with less.
        let read = |loaded| Some(if loaded { unix_now() } else { unanswered(base) });
        let key = provider.api_key.as_deref();
        if let Some((tokens, loaded)) = from_ollama(http, base, key, model).await {
            return (Some(ContextWindow { tokens, source: "ollama" }), read(loaded));
        }
        if let Some((tokens, loaded)) = from_lmstudio(http, base, key, model).await {
            return (Some(ContextWindow { tokens, source: "lmstudio" }), read(loaded));
        }
        if let Some((tokens, loaded)) = from_koboldcpp(http, base, key).await {
            return (Some(ContextWindow { tokens, source: "koboldcpp" }), read(loaded));
        }
        if let Some((tokens, loaded)) = from_props(http, base, key).await {
            return (Some(ContextWindow { tokens, source: "provider" }), read(loaded));
        }
    }
    if let Some(t) = kept_catalog(app_data_dir).and_then(|c| c.find(base, model)) {
        return found(t, "catalog");
    }
    let age = std::fs::metadata(catalog_path(app_data_dir)).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    let age = age.filter(|_| kept_catalog(app_data_dir).is_some()); // a hotel's page was kept as one until 0.23.17
    if may_fetch_catalog(base, age) {
        match fetch_into_slot(http, CATALOG_URL, app_data_dir).await.map(|c| c.find(base, model)) {
            Some(Some(t)) => return found(t, "catalog"),
            Some(None) => {}
            None => read_at = None, // the list couldn't be had: what follows is a guess, not kept
        }
    }
    (heuristic(model).map(|tokens| ContextWindow { tokens, source: "heuristic" }), read_at)
}

/// Never for a provider on this computer or its network; otherwise when there is no copy under a week old.
fn may_fetch_catalog(base: &str, copy_age: Option<Duration>) -> bool {
    !is_private_host(base) && crate::llm::cli::Cli::from_base_url(base).is_none() && copy_age.is_none_or(|a| a >= CATALOG_MAX_AGE)
}

// ── 1. The provider's /models entry ─────────────────────────────────────────

/// The fields a `/models` entry might carry the ceiling in. Each is what one
/// family of servers calls it; none of them is standard.
fn window_field(entry: &Value) -> Option<i64> {
    const KEYS: &[&str] = &[
        "context_length",
        "max_model_len",
        "context_window",
        "max_context_length",
        "max_input_tokens",
        "n_ctx",
    ];
    for key in KEYS {
        if let Some(n) = entry.get(key).and_then(positive) {
            return Some(n);
        }
    }
    // OpenRouter repeats it under `top_provider`; LiteLLM's /model/info shape
    // nests it under `model_info`, llama.cpp what each chat gets under `meta`.
    for nest in ["top_provider", "model_info", "limits", "limit", "meta"] {
        if let Some(inner) = entry.get(nest) {
            for key in KEYS.iter().chain(["context"].iter()) {
                if let Some(n) = inner.get(key).and_then(positive) {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn positive(v: &Value) -> Option<i64> {
    let n = v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))?;
    (n > 0).then_some(n)
}

/// The provider's own key or password goes with every question to its address. Sent on to another one, a request loses it.
pub(crate) fn with_key(req: reqwest::RequestBuilder, key: Option<&str>) -> reqwest::RequestBuilder {
    match key.filter(|k| !k.is_empty()) {
        Some(k) => req.bearer_auth(k),
        None => req,
    }
}

/// `GET {base}/models`, or None if it couldn't be had.
async fn models_listed(http: &reqwest::Client, base: &str, api_key: Option<&str>) -> Option<Value> {
    with_key(http.get(format!("{base}/models")).timeout(PROBE_TIMEOUT), api_key).send().await.ok()?.error_for_status().ok()?.json().await.ok()
}

fn find_model(list: &Value, model: &str) -> Option<Value> {
    list.get("data")?.as_array()?.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(model)).cloned()
}

/// `model`'s entry in the provider's `/models` list, if it lists it.
pub(crate) async fn models_entry(
    http: &reqwest::Client,
    base: &str,
    api_key: Option<&str>,
    model: &str,
) -> Option<Value> {
    find_model(&models_listed(http, base, api_key).await?, model)
}

// ── 2. Local servers ────────────────────────────────────────────────────────

/// True for an HTTP(S) address on this computer or its own network (loopback,
/// RFC 1918, link-local, Tailscale 100.64/10, IPv6 ULA/link-local, a bare
/// hostname, or a local/home/tailnet domain). Single source of truth used by
/// context-window lookup, thinking detection, provider queueing, and brain.
pub fn is_private_host(base: &str) -> bool {
    let trimmed = base.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return false;
    }
    let host = host_of(trimmed);
    let host = host.trim_end_matches('.');
    if host.is_empty() || host.contains(char::is_whitespace) {
        return false;
    }
    match host.parse() {
        Ok(ip) => is_private_ip(ip),
        Err(_) => {
            !host.contains('.')
                || [".local", ".localhost", ".lan", ".internal", ".home.arpa", ".ts.net"]
                    .iter()
                    .any(|end| host.ends_with(end))
        }
    }
}

/// An address on this computer or its own network, written as IPv4, IPv6 or the one inside the other.
pub(crate) fn is_private_ip(ip: std::net::IpAddr) -> bool {
    match ip.to_canonical() {
        std::net::IpAddr::V4(a) => {
            let [x, y, ..] = a.octets();
            a.is_loopback()
                || a.is_private()
                || a.is_link_local()
                || a.is_unspecified()
                || (x == 100 && (64..128).contains(&y))
        }
        std::net::IpAddr::V6(a) => {
            a.is_loopback()
                || a.is_unspecified()
                || (a.segments()[0] & 0xfe00) == 0xfc00
                || (a.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// `scheme://host:port` with any path removed, for a server whose native API
/// sits beside its OpenAI-compatible one rather than under it.
pub(crate) fn origin_of(base: &str) -> String {
    let (scheme, rest) = base.split_once("://").unwrap_or(("http", base));
    let authority = rest.split('/').next().unwrap_or(rest);
    format!("{scheme}://{authority}")
}

pub(crate) fn host_of(base: &str) -> String {
    let rest = base.split_once("://").map_or(base, |(_, r)| r);
    let authority = rest.split('/').next().unwrap_or(rest);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    // `[::1]:11434` keeps its brackets; `host:port` loses the port.
    if let Some(v6) = authority.strip_prefix('[') {
        return v6.split(']').next().unwrap_or(v6).to_lowercase();
    }
    authority.split(':').next().unwrap_or(authority).to_lowercase()
}

/// The window, and whether the model is loaded with it (`/api/ps`); otherwise it is what the model could take.
async fn from_ollama(http: &reqwest::Client, base: &str, key: Option<&str>, model: &str) -> Option<(i64, bool)> {
    // Without this one it is no Ollama, and isn't asked for more.
    let running = beside(http, base, key, "/api/ps").await?;
    running.get("models")?;
    if let Some(n) = ollama_loaded(&running, model) {
        return Some((n, true));
    }
    let body: Value = with_key(http.post(format!("{}/api/show", origin_of(base))), key)
        .timeout(PROBE_TIMEOUT)
        .json(&serde_json::json!({ "model": model }))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()?;
    Some((ollama_window(&body)?, false))
}

/// A name without a tag is its `latest`.
fn ollama_loaded(ps: &Value, model: &str) -> Option<i64> {
    let whole = |m: &str| if m.contains(':') { m.to_string() } else { format!("{m}:latest") };
    let running = ps.get("models")?.as_array()?;
    let ours = running.iter().find(|m| m["name"].as_str().is_some_and(|n| whole(n) == whole(model)))?;
    positive(&ours["context_length"])
}

/// A newer server says what it was told to load the model with, or 0 when it decides that itself. Otherwise a Modelfile
/// `num_ctx` wins over the architecture's ceiling: it is the size the server will actually allocate, and it is usually
/// smaller.
fn ollama_window(show: &Value) -> Option<i64> {
    if let Some(n) = show.get("serving_context_length").and_then(positive) {
        return Some(n);
    }
    if let Some(params) = show.get("parameters").and_then(Value::as_str) {
        for line in params.lines() {
            let mut it = line.split_whitespace();
            if it.next() == Some("num_ctx") {
                if let Some(n) = it.next().and_then(|s| s.parse::<i64>().ok()).filter(|n| *n > 0) {
                    return Some(n);
                }
            }
        }
    }
    let info = show.get("model_info")?.as_object()?;
    info.iter()
        .find(|(k, _)| k.ends_with(".context_length"))
        .and_then(|(_, v)| positive(v))
}

/// `GET {path}` beside the OpenAI-compatible API, or None if the server has no such thing.
async fn beside(http: &reqwest::Client, base: &str, key: Option<&str>, path: &str) -> Option<Value> {
    with_key(http.get(format!("{}{path}", origin_of(base))), key).timeout(PROBE_TIMEOUT).send().await.ok()?.error_for_status().ok()?.json().await.ok()
}

async fn from_lmstudio(http: &reqwest::Client, base: &str, key: Option<&str>, model: &str) -> Option<(i64, bool)> {
    let older = match beside(http, base, key, "/api/v0/models").await {
        Some(list) => Some(find_model(&list, model)?),
        None => None,
    };
    // What it was loaded with is what a request must fit in; the other is what the model could take.
    if let Some(n) = older.as_ref().and_then(|m| positive(m.get("loaded_context_length")?)) {
        return Some((n, true));
    }
    let most = older.as_ref().and_then(|m| positive(m.get("max_context_length")?));
    if older.as_ref().is_some_and(|m| m["state"] != "loaded") {
        return Some((most?, false));
    }
    // Only its newer list is documented to say (https://lmstudio.ai/docs/developer/rest/list), and it may be the only one left.
    let list = beside(http, base, key, "/api/v1/models").await.unwrap_or_default();
    let every = || list["models"].as_array().into_iter().flatten();
    let loaded = every().flat_map(|m| m["loaded_instances"].as_array().into_iter().flatten().filter(move |i| m["key"] == model || i["id"] == model));
    if let Some(n) = loaded.filter_map(|i| positive(&i["config"]["context_length"])).next() {
        return Some((n, true));
    }
    let most = most.or_else(|| positive(&every().find(|m| m["key"] == model)?["max_context_length"]));
    Some((most?, false))
}

/// What llama.cpp gives each chat, for one too old to say so in its list; TabbyAPI answers the same.
async fn from_props(http: &reqwest::Client, base: &str, key: Option<&str>) -> Option<(i64, bool)> {
    let said = beside(http, base, key, "/props").await?;
    Some((positive(&said["default_generation_settings"]["n_ctx"])?, true))
}

/// It serves the one model it was started with, whatever name it is asked for.
async fn from_koboldcpp(http: &reqwest::Client, base: &str, key: Option<&str>) -> Option<(i64, bool)> {
    let said = beside(http, base, key, "/api/extra/true_max_context_length").await?;
    Some((positive(&said["value"])?, true))
}

// ── 3. The models.dev catalogue ─────────────────────────────────────────────

/// The catalogue reduced to what this module asks of it.
pub struct Catalog {
    /// Provider id → its API base host (when the catalogue names one).
    hosts: HashMap<String, String>,
    /// Model id → every (provider id, context) pair that lists it.
    models: HashMap<String, Vec<(String, i64)>>,
    /// Model id → whether any provider lists it as a reasoning model (0.18.1).
    reasoning: HashMap<String, bool>,
}

#[derive(Deserialize)]
struct CatalogProvider {
    #[serde(default)]
    api: Option<String>,
    #[serde(default)]
    models: HashMap<String, CatalogModel>,
}

#[derive(Deserialize)]
struct CatalogModel {
    #[serde(default)]
    limit: Option<CatalogLimit>,
    #[serde(default)]
    reasoning: Option<bool>,
}

#[derive(Deserialize)]
struct CatalogLimit {
    #[serde(default)]
    context: Option<i64>,
}

impl Catalog {
    pub fn parse(json: &str) -> Option<Catalog> {
        let raw: HashMap<String, CatalogProvider> = serde_json::from_str(json).ok()?;
        let mut hosts = HashMap::new();
        let mut models: HashMap<String, Vec<(String, i64)>> = HashMap::new();
        let mut reasoning: HashMap<String, bool> = HashMap::new();
        for (pid, p) in raw {
            if let Some(api) = p.api.as_deref() {
                hosts.insert(pid.clone(), host_of(api));
            }
            for (mid, m) in p.models {
                if let Some(r) = m.reasoning {
                    *reasoning.entry(mid.to_lowercase()).or_insert(false) |= r;
                }
                if let Some(ctx) = m.limit.and_then(|l| l.context).filter(|c| *c > 0) {
                    models.entry(mid.to_lowercase()).or_default().push((pid.clone(), ctx));
                }
            }
        }
        Some(Catalog { hosts, models, reasoning })
    }

    /// The ceiling for `model` on the provider at `base`, or the commonest
    /// answer across providers when this one is not in the catalogue.
    ///
    /// The id is tried as given, then without a `vendor/` prefix (a router's
    /// `openai/gpt-4o` is the catalogue's `gpt-4o` on OpenAI), then without an
    /// Ollama-style `:tag`.
    pub fn find(&self, base: &str, model: &str) -> Option<i64> {
        let host = host_of(base);
        let m = model.to_lowercase();
        let mut candidates: Vec<&str> = vec![&m];
        if let Some((_, rest)) = m.split_once('/') {
            candidates.push(rest);
        }
        if let Some((stem, _)) = m.split_once(':') {
            candidates.push(stem);
        }
        for id in candidates {
            let Some(entries) = self.models.get(id) else { continue };
            // The provider we are actually talking to, if the catalogue knows
            // its host.
            if let Some((_, ctx)) = entries.iter().find(|(pid, _)| {
                self.hosts.get(pid).map_or(false, |h| !h.is_empty() && h == &host)
            }) {
                return Some(*ctx);
            }
            // A well-known host the catalogue lists without an `api` field.
            if let Some(pid) = provider_for_host(&host) {
                if let Some((_, ctx)) = entries.iter().find(|(p, _)| p == pid) {
                    return Some(*ctx);
                }
            }
            // Otherwise the value most providers agree on: the model's own
            // ceiling, rather than one router's truncation of it.
            let mut counts: HashMap<i64, usize> = HashMap::new();
            for (_, ctx) in entries {
                *counts.entry(*ctx).or_default() += 1;
            }
            if let Some((ctx, _)) = counts.into_iter().max_by_key(|(ctx, n)| (*n, *ctx)) {
                return Some(ctx);
            }
        }
        None
    }
}

/// Whether the catalogue lists `model` as a reasoning model, if it is loaded
/// and knows the model. Same id fallbacks as [`Catalog::find`].
pub fn catalog_reasoning(model: &str) -> Option<bool> {
    let cat = kept_catalog(DATA_DIR.get()?)?;
    let m = model.to_lowercase();
    let mut ids: Vec<&str> = vec![&m];
    if let Some((_, rest)) = m.rsplit_once('/') {
        ids.push(rest);
    }
    if let Some((stem, _)) = m.split_once(':') {
        ids.push(stem);
    }
    ids.iter().find_map(|id| cat.reasoning.get(*id).copied())
}

/// First-party hosts whose catalogue entry carries no `api` field.
fn provider_for_host(host: &str) -> Option<&'static str> {
    Some(match host {
        "api.openai.com" => "openai",
        "api.anthropic.com" => "anthropic",
        "api.groq.com" => "groq",
        "api.mistral.ai" => "mistral",
        "api.x.ai" => "xai",
        "generativelanguage.googleapis.com" => "google",
        "api.deepseek.com" => "deepseek",
        "api.together.xyz" => "togetherai",
        "api.fireworks.ai" => "fireworks-ai",
        "api.cerebras.ai" => "cerebras",
        _ => return None,
    })
}

fn catalog_slot() -> &'static Mutex<Option<std::sync::Arc<Catalog>>> {
    static SLOT: OnceLock<Mutex<Option<std::sync::Arc<Catalog>>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn catalog_path(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(CATALOG_FILE)
}

/// The kept copy (memory, else disk). Never the network.
fn kept_catalog(app_data_dir: &Path) -> Option<std::sync::Arc<Catalog>> {
    if let Some(c) = catalog_slot().lock().ok().and_then(|s| s.clone()) {
        return Some(c);
    }
    remember(&std::fs::read_to_string(catalog_path(app_data_dir)).ok()?)
}

fn remember(text: &str) -> Option<std::sync::Arc<Catalog>> {
    let parsed = std::sync::Arc::new(Catalog::parse(text)?);
    if let Ok(mut s) = catalog_slot().lock() {
        *s = Some(parsed.clone());
    }
    Some(parsed)
}

async fn fetch_into_slot(http: &reqwest::Client, url: &str, app_data_dir: &Path) -> Option<std::sync::Arc<Catalog>> {
    let text = fetch_catalog(http, url).await?;
    let read = remember(&text)?; // a sign-in page is not kept in place of the copy that is there
    let _ = tokio::fs::create_dir_all(app_data_dir).await;
    let _ = tokio::fs::write(catalog_path(app_data_dir), &text).await;
    Some(read)
}

async fn fetch_catalog(http: &reqwest::Client, url: &str) -> Option<String> {
    http.get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .text()
        .await
        .ok()
}

// ── 4. Family names ─────────────────────────────────────────────────────────

/// The last resort, for a model nothing else knows. The smallest size a family is served with, because too large breaks a
/// chat and too small only shortens it sooner. From the makers' model pages (OpenAI's counts what may go in, not the
/// answer: https://developers.openai.com/api/docs/models) and https://models.dev/api.json, 27 Dec 2026.
pub fn heuristic(model: &str) -> Option<i64> {
    let name = model.to_lowercase();
    // Claude Code's own mark for the long window: https://code.claude.com/docs/en/model-config
    let (m, long) = name.strip_suffix("[1m]").map_or((&name[..], false), |m| (m, true));
    // The Claude Code provider's aliases; whole names only, so "magnum-opus-7b" isn't one.
    if ["haiku", "sonnet", "opus", "fable"].contains(&m) {
        return Some(if long { 1_000_000 } else { 200_000 });
    }
    // Models whose weights anyone can run, first: "Qwen3-14B-Claude-Distill" is a Qwen.
    const OPEN: &[(&str, i64)] = &[
        ("gpt-oss", 128_000),
        ("deepseek", 128_000),
        ("qwen3-coder", 131_072),
        ("qwen3-next", 131_072),
        ("qwen3-vl", 131_072),
        ("qwen3.", 131_072),
        ("qwen4", 131_072),
        ("qwen3", 40_960),
        ("qwen2.5", 32_768),
        ("qwen-plus", 131_072),
        ("qwen-max", 32_768),
        ("llama-4", 128_000),
        ("llama4", 128_000),
        ("llama-3.", 131_072),
        ("llama3.", 131_072),
        ("llama3-1", 128_000),
        ("llama3-2", 128_000),
        ("llama3-3", 128_000),
        ("llama-3", 8_192),
        ("llama3", 8_192),
        ("mistral-small-latest", 128_000),
        ("mistral-small", 32_768),
        ("mistral-7b", 32_768),
        ("ministral", 128_000),
        ("magistral", 32_768),
        ("devstral", 128_000),
        ("codestral", 32_768),
        ("mixtral", 32_768),
        ("mistral", 128_000),
        ("gemma-4", 131_072),
        ("gemma4", 131_072),
        ("gemma-3", 131_072),
        ("gemma3", 131_072),
        ("gemma", 8_192),
        ("phi-4", 16_384),
        ("phi4", 16_384),
        ("phi-3", 4_096),
        ("phi3", 4_096),
        ("command-r", 128_000),
        ("command-a", 128_000),
        ("kimi", 128_000),
        ("glm-4.5v", 64_000),
        ("glm-4", 128_000),
        ("glm-5", 200_000),
        ("minimax-m", 196_000),
    ];
    if let Some((_, n)) = OPEN.iter().find(|(needle, _)| m.contains(needle)) {
        return Some(*n);
    }
    // Only served by their makers, so a name that speaks of weights ("claude-style-8b-gguf") is something else.
    let mut words = m.split(|c: char| !c.is_alphanumeric() && c != '.');
    let weights = |w: &str| {
        ["gguf", "mlx", "awq", "gptq", "distill", "distilled", "finetune", "finetuned"].contains(&w)
            || ["b", "bit"].iter().any(|unit| w.strip_suffix(unit).is_some_and(|n| n.parse::<f64>().is_ok()))
    };
    if words.any(weights) {
        return None;
    }
    const HOSTED: &[(&str, i64)] = &[
        ("claude", 200_000),
        ("gpt-5-chat", 128_000),
        ("gpt-5.1-chat", 128_000),
        ("gpt-5.2-chat", 128_000),
        ("gpt-5.3-chat", 128_000),
        ("gpt-5.4-mini", 272_000),
        ("gpt-5.4-nano", 272_000),
        ("gpt-5.4", 922_000),
        ("gpt-5.5", 922_000),
        ("gpt-5.6", 922_000),
        ("gpt-5", 272_000),
        ("gpt-6", 922_000),
        ("gpt-4.1", 1_047_576),
        ("gpt-4o", 128_000),
        ("chatgpt-4o", 128_000),
        ("gpt-4-turbo", 128_000),
        ("gpt-4", 8_192),
        ("gpt-3.5", 16_384),
        ("o1-mini", 128_000),
        ("o1-preview", 128_000),
        ("o1", 200_000),
        ("o3", 200_000),
        ("o4", 200_000),
        ("gemini", 1_048_576),
        ("grok-4", 256_000),
        ("grok-code", 256_000),
        ("grok", 131_072),
    ];
    // At the start of a word: "o1" is not in "solo1".
    let named = |needle: &str| m.match_indices(needle).any(|(i, _)| !m[..i].ends_with(|c: char| c.is_alphanumeric()));
    let (needle, n) = HOSTED.iter().find(|(needle, _)| named(needle))?;
    Some(match *needle {
        "claude" if long => 1_000_000,
        "gemini" if m.contains("image") => 32_768,
        _ => *n,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_each_servers_name_for_the_field() {
        assert_eq!(window_field(&json!({ "context_length": 200000 })), Some(200_000));
        assert_eq!(window_field(&json!({ "max_model_len": 32768 })), Some(32_768));
        assert_eq!(window_field(&json!({ "top_provider": { "context_length": 128000 } })), Some(128_000));
        assert_eq!(window_field(&json!({ "model_info": { "max_input_tokens": 100000 } })), Some(100_000));
        // llama.cpp: https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md
        assert_eq!(window_field(&json!({ "owned_by": "llamacpp", "meta": { "n_ctx_train": 131072, "n_ctx": 8192 } })), Some(8_192), "what a chat gets, not what the model was trained with");
        assert_eq!(window_field(&json!({ "id": "x" })), None);
        assert_eq!(window_field(&json!({ "context_length": 0 })), None);
    }

    #[test]
    fn ollama_prefers_the_modelfile_num_ctx() {
        let show = json!({
            "parameters": "num_ctx 16384\nstop \"<|eot|>\"",
            "model_info": { "llama.context_length": 131072, "general.architecture": "llama" }
        });
        assert_eq!(ollama_window(&show), Some(16_384));
        // Newer ones say what the server was told to load models with; 0 is "not told".
        let info = json!({ "llama.context_length": 131072 });
        assert_eq!(ollama_window(&json!({ "serving_context_length": 64000, "model_info": info })), Some(64_000));
        assert_eq!(ollama_window(&json!({ "serving_context_length": 0, "model_info": info })), Some(131_072));
        let show = json!({ "model_info": { "qwen2.context_length": 32768 } });
        assert_eq!(ollama_window(&show), Some(32_768));
    }

    #[test]
    fn private_hosts_are_the_only_ones_probed() {
        assert!(is_private_host("http://localhost:11434/v1"));
        assert!(is_private_host("http://192.168.1.20:1234/v1"));
        assert!(is_private_host("http://172.20.0.5:8000/v1"));
        assert!(is_private_host("http://[::1]:11434/v1"));
        assert!(!is_private_host("https://api.openai.com/v1"));
        assert!(!is_private_host("http://172.40.0.5/v1"));
        for own in ["http://127.0.1.1/v1", "http://studio:1234/v1", "http://[fd00::2]/v1", "http://100.100.1.2/v1", "http://mac.tail1.ts.net/v1", "http://nas.home.arpa/v1"] {
            assert!(is_private_host(own), "{own}");
        }
        for public in ["http://10.example.com/v1", "http://100.200.1.1/v1", "https://openrouter.ai/api/v1"] {
            assert!(!is_private_host(public), "{public}");
        }
    }

    #[tokio::test]
    async fn a_hotels_page_does_not_replace_the_kept_catalogue() {
        let (dir, url) = (tempfile::tempdir().unwrap(), crate::error::bad_net::behind(crate::error::bad_net::Net::Hotel).await);
        std::fs::write(catalog_path(dir.path()), "kept").unwrap();
        assert!(fetch_into_slot(&reqwest::Client::new(), &url, dir.path()).await.is_none());
        assert_eq!(std::fs::read_to_string(catalog_path(dir.path())).unwrap(), "kept");
    }

    #[test]
    fn the_catalogue_is_fetched_weekly_and_never_for_your_own_server() {
        let day = Duration::from_secs(24 * 60 * 60);
        assert!(may_fetch_catalog("https://api.openai.com/v1", None));
        assert!(may_fetch_catalog("https://api.openai.com/v1", Some(day * 8)));
        assert!(!may_fetch_catalog("https://api.openai.com/v1", Some(day * 6)));
        assert!(!may_fetch_catalog("http://localhost:11434/v1", None));
        assert!(!may_fetch_catalog("http://192.168.1.5:8000/v1", None));
        assert!(!may_fetch_catalog("cli://claude", None));
    }

    #[test]
    fn your_own_server_is_asked_again_within_the_hour() {
        assert_eq!((kept_for("http://localhost:11434/v1"), kept_for("https://api.example.com/v1")), (3_600, LOOKUP_TTL));
    }

    #[test]
    fn a_shown_model_list_refreshes_the_sizes_it_states() {
        let dir = std::env::temp_dir().join(format!("mz-windows-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let m: crate::llm::types::ModelEntry = serde_json::from_value(json!({ "id": "listed-model", "context_length": 9000 })).unwrap();
        listed(&dir, "https://listed.example/v1/", &[m]);
        let kept = lookup_cache(&dir).models[&cache_key("https://listed.example/v1", "listed-model")].clone();
        assert_eq!(kept.value(), Some(ContextWindow { tokens: 9000, source: "provider" }));
        assert!(std::fs::read_to_string(dir.join(LOOKUP_FILE)).unwrap().contains("listed-model"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn chats_opened_together_ask_a_provider_once() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let list = buf[..n].starts_with(b"GET /v1/models");
                if list {
                    seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
                let body = if list { r#"{"data":[{"id":"a","context_length":1000}]}"# } else { "{}" };
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        let dir = std::env::temp_dir().join(format!("mz-windows-once-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = Provider { id: "p".into(), name: "p".into(), base_url: base, api_key: None, default_model: None, created_at: 0, max_parallel: None, updated_at: 0 };
        let http = reqwest::Client::new();
        let ask = |m| lookup(&http, &dir, &p, m);
        let (a, b, c, d, e) = tokio::join!(ask("a"), ask("a"), ask("b"), ask("c"), ask("d"));
        assert_eq!((a.map(|w| w.tokens), b.map(|w| w.tokens), c, d, e), (Some(1000), Some(1000), None, None, None));
        ask("e").await;
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// LM Studio says what a model could take and what it was loaded with; a request longer than the second is refused.
    #[tokio::test]
    async fn lm_studios_window_is_the_one_the_model_was_loaded_with() {
        let list = r#"{"data":[{"id":"loaded","max_context_length":131072,"loaded_context_length":8192},{"id":"idle","max_context_length":131072,"loaded_context_length":null}]}"#;
        let app = axum::Router::new().route("/api/v0/models", axum::routing::get(move || async move { ([("content-type", "application/json")], list) }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        let http = reqwest::Client::new();
        assert_eq!((from_lmstudio(&http, &base, None, "loaded").await, from_lmstudio(&http, &base, None, "idle").await), (Some((8192, true)), Some((131072, false))));
    }

    #[test]
    fn a_server_that_refuses_is_sent_all_that_fits() {
        let at = |source| ContextWindow { tokens: 8_192, source };
        assert_eq!((at("ollama").outgrown(7_000), at("provider").outgrown(7_000)), (true, false));
        assert_eq!((at("ollama").outgrown(9_000), at("provider").outgrown(9_000)), (true, true));
    }

    fn own(base: String) -> Provider {
        Provider { id: "p".into(), name: "p".into(), base_url: base, api_key: None, default_model: None, created_at: 0, max_parallel: None, updated_at: 0 }
    }

    /// llama.cpp restarted with less room, and KoboldCpp, which its list says nothing of: asked before each turn, not once an hour.
    #[tokio::test]
    async fn what_your_own_server_has_room_for_is_asked_afresh() {
        use axum::routing::get;
        let room = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(8192));
        let (a, b) = (room.clone(), room.clone());
        let models = move || async move { axum::Json(json!({"data": [{"id": "gguf", "owned_by": "llamacpp", "meta": {"n_ctx": a.load(std::sync::atomic::Ordering::SeqCst)}}, {"id": "kobold"}]})) };
        let size = move || async move { axum::Json(json!({"value": b.load(std::sync::atomic::Ordering::SeqCst)})) };
        let app = axum::Router::new().route("/v1/models", get(models)).route("/api/extra/true_max_context_length", get(size));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = own(format!("http://{}/v1", l.local_addr().unwrap()));
        tokio::spawn(async move { axum::serve(l, app).await });
        let (http, dir) = (reqwest::Client::new(), std::env::temp_dir().join(format!("mz-room-{}", crate::commands::new_id())));
        std::fs::create_dir_all(&dir).unwrap();
        for window in [8192, 4096] {
            room.store(window, std::sync::atomic::Ordering::SeqCst);
            for (model, source) in [("gguf", "provider"), ("kobold", "koboldcpp")] {
                let has = Some(ContextWindow { tokens: window, source });
                assert_eq!((loaded_now(&http, &dir, &p, model).await, loaded_in(&dir, &p.base_url, model)), (has.clone(), has));
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// llama.cpp says nothing of itself while it loads the model, and refuses the request that waited for that if it is too long.
    #[tokio::test]
    async fn a_server_that_was_loading_is_asked_again_at_once() {
        let loading = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let l2 = loading.clone();
        let app = axum::Router::new().route("/v1/models", axum::routing::get(move || async move {
            use axum::response::IntoResponse;
            if l2.load(std::sync::atomic::Ordering::SeqCst) { axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response() } else { axum::Json(json!({"data": [{"id": "qwen3-8b.gguf", "meta": {"n_ctx": 4096}}]})).into_response() }
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = own(format!("http://{}/v1", l.local_addr().unwrap()));
        tokio::spawn(async move { axum::serve(l, app).await });
        let (http, dir) = (reqwest::Client::new(), std::env::temp_dir().join(format!("mz-loading-{}", crate::commands::new_id())));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(loaded_now(&http, &dir, &p, "qwen3-8b.gguf").await, None, "a guess from its name is not its word");
        loading.store(false, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(loaded_now(&http, &dir, &p, "qwen3-8b.gguf").await.map(|w| w.tokens), Some(4096));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The first answer doesn't wait on a server that is slow to say, and the second not at all.
    #[tokio::test]
    async fn a_server_slow_to_say_is_not_waited_for() {
        let base = "http://127.0.0.1:9/v1";
        let ask = |ms| async move { tokio::time::sleep(Duration::from_millis(ms)).await; ms };
        assert_eq!(soon(base, ask(1)).await, Some(1));
        let t = std::time::Instant::now();
        assert_eq!(soon(base, ask(5_000)).await, None);
        assert!(t.elapsed() < Duration::from_millis(2_500));
        let t = std::time::Instant::now();
        assert_eq!(soon(base, ask(200)).await, None);
        assert!(t.elapsed() < Duration::from_millis(150));
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(soon(base, ask(50)).await, Some(50), "quick again");
    }

    /// Its older list may leave out what a loaded model was loaded with; the newer one says it.
    #[tokio::test]
    async fn lm_studios_newer_list_is_asked_when_the_older_one_does_not_say() {
        use axum::routing::get;
        let v0 = json!({"data": [{"id": "qwen/qwen3-8b", "state": "loaded", "max_context_length": 131072}]});
        let v1 = json!({"models": [{"key": "other"}, {"key": "qwen/qwen3-8b", "max_context_length": 131072, "loaded_instances": [{"id": "qwen/qwen3-8b", "config": {"context_length": 4096}}]}]});
        let app = axum::Router::new().route("/api/v0/models", get(move || async move { axum::Json(v0) })).route("/api/v1/models", get(move || async move { axum::Json(v1) }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        assert_eq!(from_lmstudio(&reqwest::Client::new(), &base, None, "qwen/qwen3-8b").await, Some((4096, true)));
    }

    /// Ollama loads a model with 4,096 tokens or so unless told more, whatever it was made for, and drops what doesn't fit without a word.
    #[tokio::test]
    async fn ollamas_window_is_the_one_the_model_was_loaded_with() {
        use axum::routing::{get, post};
        let ps = json!({"models": [{"name": "qwen3:latest", "model": "qwen3:latest", "context_length": 4096}]});
        let show = json!({"model_info": {"qwen3.context_length": 262144}});
        let app = axum::Router::new().route("/api/ps", get(move || async move { axum::Json(ps) })).route("/api/show", post(move || async move { axum::Json(show) }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        let http = reqwest::Client::new();
        assert_eq!((from_ollama(&http, &base, None, "qwen3").await, from_ollama(&http, &base, None, "qwen3:8b").await), (Some((4096, true)), Some((262144, false))));
    }

    /// A made-up server that answers `paths`, wants `key` where there is one, and notes what it was asked and with which key.
    async fn made_up(key: Option<&'static str>, paths: Vec<(&'static str, Value)>) -> (Provider, std::sync::Arc<Mutex<Vec<(String, Option<String>)>>>) {
        use axum::{extract::Request, http::StatusCode, response::IntoResponse};
        let asked = std::sync::Arc::new(Mutex::new(vec![]));
        let seen = asked.clone();
        let app = axum::Router::new().fallback(move |r: Request| {
            let path = r.uri().path().to_string();
            let said = r.headers().get("authorization").and_then(|v| v.to_str().ok()).map(String::from);
            seen.lock().unwrap().push((path.clone(), said.clone()));
            let answer = match paths.iter().find(|(p, _)| *p == path) {
                _ if key.is_some_and(|k| said != Some(format!("Bearer {k}"))) => StatusCode::UNAUTHORIZED.into_response(),
                Some((_, Value::String(to))) => axum::response::Redirect::temporary(to).into_response(),
                Some((_, v)) => axum::Json(v.clone()).into_response(),
                None => StatusCode::NOT_FOUND.into_response(),
            };
            async move { answer }
        });
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = Provider { api_key: key.map(String::from), ..own(format!("http://{}/v1", l.local_addr().unwrap())) };
        tokio::spawn(async move { axum::serve(l, app).await });
        (p, asked)
    }

    fn fresh_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mz-{name}-{}", crate::commands::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// T467: with a key or password set on it, a server answered only what came with that, so its room was never found out.
    #[tokio::test]
    async fn a_server_with_a_key_is_asked_everything_with_it_and_no_other_server_gets_it() {
        let bare = json!({"data": [{"id": "m"}]});
        let v1 = json!({"models": [{"key": "m", "max_context_length": 131072, "loaded_instances": [{"id": "m", "config": {"context_length": 4096}}], "capabilities": {"reasoning": {"allowed_options": ["low", "high"]}}}]});
        let show = json!({"capabilities": ["thinking"], "model_info": {"q.context_length": 4096}});
        for (source, paths) in [
            ("ollama", vec![("/api/ps", json!({"models": [{"name": "m:latest", "context_length": 4096}]})), ("/api/show", show.clone())]),
            ("ollama", vec![("/api/ps", json!({"models": []})), ("/api/show", show)]),
            ("lmstudio", vec![("/api/v0/models", json!({"data": [{"id": "m", "state": "loaded"}]})), ("/api/v1/models", v1)]),
            ("koboldcpp", vec![("/api/extra/true_max_context_length", json!({"value": 4096}))]),
        ] {
            let thinks = source != "koboldcpp";
            let (p, _) = made_up(Some("made-up-key"), [vec![("/v1/models", bare.clone())], paths].concat()).await;
            let dir = fresh_dir("key");
            assert_eq!(loaded_now(&reqwest::Client::new(), &dir, &p, "m").await, Some(ContextWindow { tokens: 4096, source }));
            assert_eq!(crate::llm::thinking::detect(&p.base_url, p.api_key.as_deref(), "m").await.is_some(), thinks, "{source}");
            let _ = std::fs::remove_dir_all(dir);
        }
        // Sent on to another address, the question goes there without it.
        let (other, asked) = made_up(None, vec![("/taken", json!({"value": 4096}))]).await;
        let there = other.base_url.replace("/v1", "/taken");
        let (p, _) = made_up(Some("made-up-key"), vec![("/v1/models", bare), ("/api/extra/true_max_context_length", json!(there))]).await;
        let dir = fresh_dir("key-away");
        assert!(loaded_now(&reqwest::Client::new(), &dir, &p, "m").await.is_some());
        assert_eq!(*asked.lock().unwrap(), [("/taken".to_string(), None)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// T467: LM Studio without its older list, older llama.cpp and TabbyAPI, which say their room only beside the list.
    #[tokio::test]
    async fn a_server_is_asked_where_it_says_its_room_and_no_more() {
        let lm = json!({"models": [{"key": "m", "max_context_length": 131072, "loaded_instances": [{"id": "m", "config": {"context_length": 4096}}]}, {"key": "idle", "max_context_length": 32768, "loaded_instances": []}]});
        let (p, asked) = made_up(None, vec![("/v1/models", json!({"data": [{"id": "m"}, {"id": "idle"}]})), ("/api/v1/models", lm)]).await;
        let (http, dir) = (reqwest::Client::new(), fresh_dir("newer"));
        assert_eq!(loaded_now(&http, &dir, &p, "m").await, Some(ContextWindow { tokens: 4096, source: "lmstudio" }));
        assert_eq!(loaded_now(&http, &dir, &p, "idle").await, Some(ContextWindow { tokens: 32768, source: "lmstudio" }));
        assert!(!asked.lock().unwrap().iter().any(|(p, _)| p == "/api/show"), "it is no Ollama");

        let props = |n: i64| json!({"default_generation_settings": {"n_ctx": n}, "total_slots": 1});
        let old = json!({"data": [{"id": "m", "owned_by": "llamacpp", "meta": {"n_ctx_train": 131072}}]});
        let (p, asked) = made_up(None, vec![("/v1/models", old.clone()), ("/props", props(4096))]).await;
        assert_eq!(loaded_now(&http, &dir, &p, "m").await, Some(ContextWindow { tokens: 4096, source: "provider" }));
        // Asked again before the next message, and it goes to the one address that knew.
        asked.lock().unwrap().clear();
        assert_eq!(loaded_now(&http, &dir, &p, "m").await.map(|w| w.tokens), Some(4096));
        let again: Vec<String> = asked.lock().unwrap().iter().map(|(p, _)| p.clone()).collect();
        assert_eq!(again, ["/v1/models", "/props"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// T467: what a server said just before a message was lost with the app, and an older size came back.
    #[tokio::test]
    async fn the_room_last_read_survives_a_restart() {
        use axum::routing::get;
        let room = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(8192));
        let says = room.clone();
        let app = axum::Router::new().route("/v1/models", get(move || async move { axum::Json(json!({"data": [{"id": "m", "meta": {"n_ctx": says.load(std::sync::atomic::Ordering::SeqCst)}}]})) }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let p = own(format!("http://{}/v1", l.local_addr().unwrap()));
        tokio::spawn(async move { axum::serve(l, app).await });
        let (http, dir) = (reqwest::Client::new(), fresh_dir("restart"));
        for window in [8192, 4096] {
            room.store(window, std::sync::atomic::Ordering::SeqCst);
            loaded_now(&http, &dir, &p, "m").await;
            let kept: Lookups = serde_json::from_slice(&std::fs::read(dir.join(LOOKUP_FILE)).unwrap()).unwrap();
            assert_eq!(kept.models[&cache_key(&p.base_url, "m")].tokens, Some(window));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn origin_drops_the_path() {
        assert_eq!(origin_of("http://localhost:11434/v1"), "http://localhost:11434");
        assert_eq!(host_of("https://user@openrouter.ai/api/v1"), "openrouter.ai");
    }

    #[test]
    fn the_catalogue_matches_by_host_then_by_consensus() {
        let json = r#"{
            "openrouter": { "api": "https://openrouter.ai/api/v1", "models": {
                "openai/gpt-4o": { "limit": { "context": 128000 } } } },
            "openai": { "models": { "gpt-4o": { "limit": { "context": 128000 } } } },
            "azure": { "models": { "gpt-4o": { "limit": { "context": 64000 } } } },
            "other": { "models": { "gpt-4o": { "limit": { "context": 128000 } } } }
        }"#;
        let c = Catalog::parse(json).unwrap();
        assert_eq!(c.find("https://openrouter.ai/api/v1", "openai/gpt-4o"), Some(128_000));
        assert_eq!(c.find("https://api.openai.com/v1", "gpt-4o"), Some(128_000));
        // Unknown host: the commonest figure, not the outlier.
        assert_eq!(c.find("https://gateway.example/v1", "gpt-4o"), Some(128_000));
        // A router prefix and an Ollama tag are both peeled.
        assert_eq!(c.find("https://gateway.example/v1", "vendor/gpt-4o"), Some(128_000));
        assert_eq!(c.find("http://localhost:11434/v1", "gpt-4o:latest"), Some(128_000));
        assert_eq!(c.find("https://gateway.example/v1", "nothing"), None);
    }

    #[test]
    fn family_names_fall_back() {
        assert_eq!(heuristic("Llama-3.1-8B-Instruct-Q4"), Some(131_072));
        assert_eq!(heuristic("totally-unknown"), None);
        assert_eq!(heuristic("haiku"), Some(200_000));
        assert_eq!(heuristic("magnum-opus-7b"), None);
        for (model, tokens) in [
            ("o1", 200_000),
            ("openai/o1-mini", 128_000),
            ("o3-pro", 200_000),
            ("grok-4", 256_000),
            ("claude-sonnet-4-6", 200_000),
            ("anthropic.claude-sonnet-4-5-v1:0", 200_000),
            ("claude-opus-5-5[1m]", 1_000_000),
            ("opus[1m]", 1_000_000),
            ("gpt-4-1106-preview", 8_192),
            ("gpt-5-mini", 272_000),
            ("gpt-5.4-pro", 922_000),
            ("gpt-5.4-mini", 272_000),
            ("gpt-6.2-sol", 922_000),
            ("gemini-3-flash", 1_048_576),
            ("qwen2.5-72b-instruct", 32_768),
            ("qwen3:8b", 40_960),
            ("meta-llama/Meta-Llama-3-8B-Instruct", 8_192),
            ("mistral-large-latest", 128_000),
        ] {
            assert_eq!(heuristic(model), Some(tokens), "{model}");
        }
    }

    /// A model run at home named after a hosted one doesn't get its size.
    #[test]
    fn a_local_name_never_gets_a_hosted_models_window() {
        for (model, tokens) in [
            ("Qwen3-14B-Claude-Opus-Distill-GGUF", Some(40_960)),
            ("llama-3-8b-gpt-4o-style", Some(8_192)),
            ("gemini-writer-9b", None),
            ("claude-style-7B-Q4", None),
            ("my-claude-finetune", None),
            ("tiny-gpt-5-mlx-4bit", None),
            ("solo1", None),
            ("dolphin-2.9", None),
        ] {
            assert_eq!(heuristic(model), tokens, "{model}");
        }
    }
}
