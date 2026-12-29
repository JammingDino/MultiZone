//! `smart_search` — keyless, multi-engine web search.
//!
//! Hound-based searching tool: <https://github.com/dondai1234/master-fetch>.
//! Hound fans out to ~10 engines and merges them with an ONNX neural
//! cross-encoder. This is the simplified take on the same idea: keyless engines
//! read through the browser-emulating client and merged with Reciprocal Rank
//! Fusion, with no API key, no neural model and no headless browser.
//!
//! The engines don't want programs searching them, and asking all of them every
//! time got every one of them to refuse within a few searches (16 Dec). So two
//! are asked at a time and others only if those bring nothing, one that refuses
//! is left alone for a growing while by every chat, requests to one engine are
//! spaced out, and an answer is reused for a while. Wikipedia, Hacker News
//! (Algolia) and Stack Overflow (Stack Exchange API), whose APIs are made for
//! programs without a key, are asked together last.
//!
//! What an engine really sent is told apart (a challenge, hidden links, decoys,
//! a changed page, nothing found), and when none answers the model is told when
//! one will and what it can do meanwhile. A challenge is never worked around.

use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use crate::tools::web_util::{client, percent_decode};
use crate::util::clock::Moment;
use futures_util::stream::{FuturesUnordered, StreamExt};
use scraper::{Html, Selector};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

// ── Result type ───────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Hit {
    title: String,
    url: String,
    snippet: String,
}

pub fn definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "smart_search".into(),
            description:
                "Search the web. Asks a few independent engines (Yandex, DuckDuckGo, Bing, Brave, Yahoo, \
                 Ecosia) and merges the results, with Wikipedia, Hacker News and Stack Overflow when none of \
                 them answers. Keyless: no API key or \
                 paid service. Engines limit automated searches, so make each query count and don't repeat one. \
                 Returns ranked results with title, url, and snippet, plus which engines found each. If it says \
                 search is unavailable, do as it says rather than searching again."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "The search query" },
                    "num_results": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 20,
                        "default": 8,
                        "description": "Number of merged results to return (default 8)"
                    }
                },
                "required": ["query"]
            }),
        },
    }
}

pub async fn run(db: &sqlx::SqlitePool, args: &Value) -> AppResult<String> {
    let query = crate::tools::web_util::collapse_ws(args.get("query").and_then(|v| v.as_str()).unwrap_or(""));
    let n = args
        .get("num_results")
        .and_then(|v| v.as_u64())
        .unwrap_or(8)
        .clamp(1, 20) as usize;

    if query.is_empty() {
        return Ok(json!({ "error": "query parameter required" }).to_string());
    }

    // A stand-in engine for tests (the research run's live check): a URL that
    // answers `?q=&n=` with `{results: [{title, url, snippet}]}`. Never set in
    // a real install, and read per call so a test instance can be launched
    // with it without a rebuild.
    if let Ok(stub) = std::env::var("MULTIZONE_SEARCH_STUB") {
        return stub_search(&stub, &query, n).await;
    }
    static ENGINES: LazyLock<Engines> = LazyLock::new(Engines::default);
    static LOADED: tokio::sync::OnceCell<()> = tokio::sync::OnceCell::const_new();
    LOADED
        .get_or_init(|| async {
            if let Some(v) = load_engine_state(db).await {
                ENGINES.restore(&v, unix_now(), Instant::now());
            }
        })
        .await;
    let server = searxng_url(db).await;
    let out = ENGINES.search(&query, n, server.as_deref()).await;
    save_engine_state(db, &ENGINES.snapshot(unix_now(), Instant::now())).await;
    Ok(out.to_string())
}

const STATE_KEY: &str = "search_engine_state";

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

async fn load_engine_state(db: &sqlx::SqlitePool) -> Option<Value> {
    let raw: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1")
        .bind(STATE_KEY)
        .fetch_optional(db)
        .await
        .ok()??;
    serde_json::from_str(&raw).ok()
}

async fn save_engine_state(db: &sqlx::SqlitePool, state: &Value) {
    let _ = sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)")
        .bind(STATE_KEY)
        .bind(state.to_string())
        .execute(db)
        .await;
}

/// The user's own SearXNG server (app setting `searxngUrl`), if they set one.
/// An agent that wants to change it is asked about like one changing a program (`approvals::call_category`).
async fn searxng_url(db: &sqlx::SqlitePool) -> Option<String> {
    let raw: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_optional(db).await.ok()??;
    let v: Value = serde_json::from_str(&raw).ok()?;
    v.get("searxngUrl")?.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// Ask this SearXNG one question, for the user's Check button: how many results, or why not.
pub(crate) async fn try_searxng(address: &str) -> Result<usize, String> {
    match Engines::default().fetch(SEARXNG, "weather", Some(address.trim())).await {
        Ok(hits) => Ok(hits.len()),
        Err(Miss::Empty) => Ok(0),
        Err(Miss::Refused(why, _) | Miss::Unreached(why)) => Err(why),
    }
}

// ── Asking the engines ────────────────────────────────────────────────────────

/// The web engines, best first. Yandex is currently the only one answering
/// reliably without a challenge, so it is tried first. The open keyless APIs
/// are asked together only when none of them answers.
const WEB: [&str; 6] = ["yandex", "duckduckgo", "bing", "brave", "yahoo", "ecosia"];
const WIKIPEDIA: &str = "wikipedia";
const HACKERNEWS: &str = "hackernews";
const STACKOVERFLOW: &str = "stackoverflow";
const OPEN: [&str; 3] = [WIKIPEDIA, HACKERNEWS, STACKOVERFLOW];
/// The user's own server, asked before all of them when its address is set.
const SEARXNG: &str = "searxng";
const ADD_SERVER: &str = "The user can get dependable web results by adding a SearXNG address in Settings, Runs, Web search, \
    or by connecting a search service's MCP server.";
/// Engines asked together; the next ones only if these bring nothing.
const AT_ONCE: usize = 2;
/// How long a second engine may still add to an answer that is already there.
const GRACE: Duration = Duration::from_secs(3);
/// An engine's rest after it refuses: this, then four times as long each time, up to `MAX_REST`.
const FIRST_REST: Duration = Duration::from_secs(120);
const MAX_REST: Duration = Duration::from_secs(3600);
/// How long an open-source-only fallback answer is reused during an outage: short enough that
/// web engines take over as soon as their rest expires, long enough to protect Stack Exchange's
/// daily quota if a model repeats a query mid-outage.
const DEGRADED_KEEP: Duration = Duration::from_secs(60);
/// The longest `Retry-After` believed.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(24 * 3600);
/// Results kept from one engine's page.
const PER_ENGINE: usize = 20;

type Lists = Vec<(&'static str, Vec<Hit>)>;

enum Miss {
    /// The engine answered: nothing matches.
    Empty,
    /// It refused, broke, or sent a page we can't read. Left alone for a while (at least its `Retry-After`).
    Refused(String, Option<Duration>),
    /// Never reached, most likely because this device is offline, so not held against the engine.
    Unreached(String),
}

#[derive(Default)]
struct Engine {
    /// Refusals in a row.
    strikes: u32,
    rest_until: Option<Instant>,
    /// Its latest request, which may be one still waiting for its turn.
    last: Option<Instant>,
    /// When it last returned results without refusing.
    last_ok: Option<Instant>,
    why: String,
}

impl Engine {
    fn rest_left(&self, now: Instant) -> Option<Duration> {
        self.rest_until.and_then(|t| t.checked_duration_since(now)).filter(|d| !d.is_zero())
    }
}

#[derive(Default)]
struct State {
    engines: HashMap<&'static str, Engine>,
    /// When each came, sleep counted: a morning's search doesn't get last night's news.
    answers: HashMap<String, (Moment, Duration, Lists)>,
    /// The SearXNG address the last search had.
    server: Option<String>,
}

/// Every chat's searches go through one of these, so an engine that refused one
/// agent is left alone by all of them. Rests and last successes are saved in
/// `settings` (no queries) so a restart keeps them.
struct Engines {
    /// Tests: a local server standing in for every engine, at `/<name>`.
    base: Option<String>,
    /// Between two requests to the same engine.
    gap: Duration,
    first_rest: Duration,
    /// How long an answer is reused for the same query.
    keep: Duration,
    timeout: Duration,
    state: Mutex<State>,
}

impl Default for Engines {
    fn default() -> Self {
        Engines {
            base: None,
            gap: Duration::from_secs(3),
            first_rest: FIRST_REST,
            keep: Duration::from_secs(30 * 60),
            timeout: Duration::from_secs(12),
            state: Default::default(),
        }
    }
}

impl Engines {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Only engine names, timestamps, strike counts and refusal reasons — never a query.
    fn snapshot(&self, now_wall: u64, now_mono: Instant) -> Value {
        let st = self.state();
        let mut map = serde_json::Map::new();
        for (&name, e) in st.engines.iter().filter(|(n, _)| **n != SEARXNG) {
            let rest_left = e.rest_left(now_mono).map(|d| d.as_secs()).unwrap_or(0);
            let rest_until_wall = if rest_left > 0 { now_wall.saturating_add(rest_left) } else { 0 };
            let last_ok_at = e
                .last_ok
                .and_then(|t| now_mono.checked_duration_since(t))
                .map(|d| now_wall.saturating_sub(d.as_secs()))
                .unwrap_or(0);
            if rest_until_wall == 0 && last_ok_at == 0 && e.strikes == 0 {
                continue;
            }
            map.insert(
                name.to_string(),
                json!({
                    "strikes": e.strikes,
                    "rest_until": rest_until_wall,
                    "rest_left": rest_left,
                    "last_ok_at": last_ok_at,
                    "why": e.why,
                }),
            );
        }
        Value::Object(map)
    }

    /// Restore saved engine health while defending against a jumped wall clock.
    fn restore(&self, data: &Value, now_wall: u64, now_mono: Instant) {
        let Some(obj) = data.as_object() else { return };
        let mut st = self.state();
        for name in WEB.into_iter().chain(OPEN) {
            let Some(v) = obj.get(name) else { continue };
            let strikes = v["strikes"].as_u64().unwrap_or(0).min(100) as u32;
            let rest_wall = v["rest_until"].as_u64().unwrap_or(0);
            let rest_until = if rest_wall > now_wall {
                // No more than was left when it was saved: the clock may have been put back since.
                let left = (rest_wall - now_wall).min(v["rest_left"].as_u64().unwrap_or(MAX_REST.as_secs()));
                Some(now_mono + Duration::from_secs(left).min(MAX_RETRY_AFTER))
            } else {
                None
            };
            let ok_wall = v["last_ok_at"].as_u64().unwrap_or(0);
            let last_ok = if ok_wall > 0 && ok_wall <= now_wall && now_wall - ok_wall <= 24 * 3600 {
                now_mono.checked_sub(Duration::from_secs(now_wall - ok_wall)).or(Some(now_mono))
            } else {
                None
            };
            let why = v["why"].as_str().unwrap_or("").chars().take(200).collect();
            if rest_until.is_some() || last_ok.is_some() || strikes > 0 {
                st.engines.insert(
                    name,
                    Engine {
                        strikes,
                        rest_until,
                        last: None,
                        last_ok,
                        why,
                    },
                );
            }
        }
    }

    /// `server`: the user's SearXNG address.
    async fn search(&self, query: &str, n: usize, server: Option<&str>) -> Value {
        {
            // Another address is another server: the last one's rest is not its own.
            let mut st = self.state();
            if st.server.as_deref() != server {
                st.server = server.map(String::from);
                st.engines.remove(SEARXNG);
            }
        }
        // With the address, so a server added or changed answers from the next search.
        let key = format!("{}\n{}", server.unwrap_or_default(), query.to_lowercase());
        let kept = self.state().answers.get(&key).filter(|(at, ttl, _)| Moment::now().duration_since(*at) < *ttl).map(|(_, _, l)| l.clone());
        let (lists, failures, empty) = match kept {
            Some(lists) => (lists, Vec::new(), false),
            None => {
                let found = self.ask_around(query, server).await;
                if !found.0.is_empty() {
                    // Open-source-only fallback answers expire after 60 s (so web engines take
                    // over once their rest ends, while still protecting Stack Exchange's daily
                    // quota from repeated identical queries mid-outage).
                    let degraded = found.0.iter().all(|(e, _)| OPEN.contains(e));
                    let ttl = if degraded { DEGRADED_KEEP.min(self.keep) } else { self.keep };
                    let mut st = self.state();
                    st.answers.retain(|_, (at, t, _)| Moment::now().duration_since(*at) < *t);
                    if st.answers.len() >= 200 {
                        if let Some(oldest) = st.answers.iter().min_by_key(|(_, (at, _, _))| *at).map(|(k, _)| k.clone()) {
                            st.answers.remove(&oldest);
                        }
                    }
                    st.answers.insert(key, (Moment::now(), ttl, found.0.clone()));
                }
                found
            }
        };
        if lists.is_empty() {
            return self.nothing(query, failures, empty, server.is_some());
        }
        let results: Vec<Value> = fuse(&lists, n)
            .iter()
            .enumerate()
            .map(|(i, m)| {
                json!({
                    "ref": i + 1,
                    "title": m.hit.title,
                    "url": m.hit.url,
                    "snippet": m.hit.snippet,
                    "found_by": m.engines,
                })
            })
            .collect();
        let mut out = json!({
            "query": query,
            "engines_used": lists.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            "results": results,
            "citation_instructions": "When you use information from a result, cite it inline with its \
                `ref` number in square brackets immediately after the claim, e.g. \"The crate is \
                memory-safe [1].\" Combine multiple sources as [1][3]. Only cite results you used.",
        });
        if lists.iter().all(|(e, _)| OPEN.contains(e)) {
            let names: Vec<&str> = lists
                .iter()
                .map(|(e, _)| match *e {
                    WIKIPEDIA => "Wikipedia",
                    HACKERNEWS => "Hacker News",
                    STACKOVERFLOW => "Stack Overflow",
                    other => other,
                })
                .collect();
            let who = match names.as_slice() {
                [one] => (*one).to_string(),
                [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
                [] => "no web engine".into(),
            };
            out["note"] = json!(format!(
                "Only {who} answered: the web search engines are refusing automated searches from this connection for \
                 now. For what those sources lack (general web pages, prices, local places), read pages whose address \
                 you know with smart_fetch, such as an official site, and tell the user web search was limited."
            ));
            unavailable(&mut out, server.is_some());
        }
        if !failures.is_empty() {
            // Non-fatal: some engine answered, but say which didn't.
            out["partial_engine_failures"] = json!(failures);
        }
        out
    }

    /// The user's server if set, then two engines at a time until one has results, then Wikipedia. Returns what
    /// was found, what failed, and whether some engine answered "nothing matches".
    async fn ask_around(&self, query: &str, server: Option<&str>) -> (Lists, Vec<String>, bool) {
        let mut asked: Vec<&'static str> = Vec::new();
        let (mut lists, mut failures, mut empty): (Lists, Vec<String>, bool) = Default::default();
        while lists.is_empty() {
            let round = self.pick(&asked, server.is_some());
            if round.is_empty() {
                break;
            }
            asked.extend(round.iter().map(|(e, _)| *e));
            let mut running: FuturesUnordered<_> =
                round.into_iter().map(|(e, at)| async move { (e, self.ask(e, at, query, server).await) }).collect();
            loop {
                let wait = if lists.is_empty() { self.timeout * 4 } else { GRACE.min(self.timeout) };
                let Ok(Some((engine, res))) = tokio::time::timeout(wait, running.next()).await else { break };
                match res {
                    Ok(hits) => lists.push((engine, hits)),
                    Err(Miss::Empty) => {
                        // The open sources cover little, so their silence doesn't mean the web has nothing.
                        empty |= !OPEN.contains(&engine);
                        failures.push(format!("{engine}: no results"));
                    }
                    Err(Miss::Refused(why, _) | Miss::Unreached(why)) => failures.push(format!("{engine}: {why}")),
                }
            }
        }
        (lists, failures, empty)
    }

    /// The next engines to ask, each with the moment its turn comes. Prefers an
    /// engine that answered recently (longest unused first to spread load) beside
    /// at most one untried or recovered engine, so one working engine stays in
    /// the first round instead of cycling through every refusing engine first.
    fn pick(&self, asked: &[&'static str], server: bool) -> Vec<(&'static str, Instant)> {
        let now = Instant::now();
        let mut st = self.state();
        let ready = |st: &State, e: &'static str| !asked.contains(&e) && st.engines.get(e).is_none_or(|s| s.rest_left(now).is_none());
        let mut next: Vec<&'static str> = if server && ready(&st, SEARXNG) {
            vec![SEARXNG]
        } else {
            let answered = |e: &&'static str| st.engines.get(e).is_some_and(|s| s.last_ok.is_some());
            let mut web: Vec<&'static str> = WEB.into_iter().filter(|e| ready(&st, e)).collect();
            web.sort_by_key(|e| (answered(e), st.engines.get(e).and_then(|s| s.last)));
            if let Some(i) = web.iter().position(answered) {
                web[..=i].rotate_right(1);
            }
            web.truncate(AT_ONCE);
            web
        };
        if next.is_empty() {
            next.extend(OPEN.into_iter().filter(|e| ready(&st, e)));
        }
        next.into_iter()
            .map(|e| {
                let engine = st.engines.entry(e).or_default();
                let at = engine.last.map_or(now, |l| (l + self.gap).max(now));
                engine.last = Some(at);
                (e, at)
            })
            .collect()
    }

    async fn ask(&self, engine: &'static str, at: Instant, query: &str, server: Option<&str>) -> Result<Vec<Hit>, Miss> {
        tokio::time::sleep_until(at.into()).await;
        // Another chat's search may have been refused while this one waited.
        if let Some(s) = self.state().engines.get(engine).filter(|s| s.rest_left(Instant::now()).is_some()) {
            return Err(Miss::Refused(s.why.clone(), None));
        }
        let mut res = self.fetch(engine, query, server).await;
        if engine == WIKIPEDIA && matches!(res, Err(Miss::Empty)) {
            if let Some(q) = any_word(query) {
                res = self.fetch(engine, &q, server).await;
            }
        } else if engine == STACKOVERFLOW && matches!(res, Err(Miss::Empty)) {
            if let Some(q) = short_query(query) {
                res = self.fetch(engine, &q, server).await;
            }
        }
        let now = Instant::now();
        let mut st = self.state();
        let s = st.engines.entry(engine).or_default();
        match &res {
            // Requests already on their way when it refused count as that one refusal.
            Err(Miss::Refused(..)) if s.rest_left(now).is_some() => {}
            // The user's own server is tried again soon: they may be putting it right.
            Err(Miss::Refused(why, _) | Miss::Unreached(why)) if engine == SEARXNG => {
                s.rest_until = Some(now + self.first_rest / 2);
                s.why = why.clone();
            }
            Err(Miss::Refused(why, retry_after)) => {
                let rest = (self.first_rest * 4u32.pow(s.strikes.min(6))).min(MAX_REST);
                s.rest_until = Some(now + rest.max(retry_after.unwrap_or_default().min(MAX_RETRY_AFTER)));
                s.strikes += 1;
                s.last_ok = None;
                s.why = why.clone();
            }
            Err(Miss::Unreached(_)) => {}
            Ok(_) => {
                s.strikes = 0;
                s.last_ok = Some(now);
            }
            Err(Miss::Empty) => s.strikes = 0,
        }
        res
    }

    async fn fetch(&self, engine: &str, query: &str, server: Option<&str>) -> Result<Vec<Hit>, Miss> {
        let hn_query = if engine == HACKERNEWS && wants_latest(query) { strip_news_words(query) } else { query.to_string() };
        let (url, params): (&str, Vec<(&str, &str)>) = match engine {
            "duckduckgo" => ("https://html.duckduckgo.com/html/", vec![("q", query), ("kl", "en-us")]),
            "bing" => ("https://www.bing.com/search", vec![("q", query), ("setlang", "en-us")]),
            "brave" => ("https://search.brave.com/search", vec![("q", query), ("source", "web")]),
            "yahoo" => ("https://search.yahoo.com/search", vec![("p", query)]),
            "ecosia" => ("https://www.ecosia.org/search", vec![("q", query)]),
            "yandex" => ("https://yandex.com/search/", vec![("text", query)]),
            SEARXNG => (server.unwrap_or_default(), vec![("q", query), ("format", "json")]),
            HACKERNEWS => (
                if wants_latest(query) { "https://hn.algolia.com/api/v1/search_by_date" } else { "https://hn.algolia.com/api/v1/search" },
                vec![("query", hn_query.as_str()), ("tags", "story"), ("hitsPerPage", "10")],
            ),
            STACKOVERFLOW => (
                "https://api.stackexchange.com/2.3/search/advanced",
                vec![("order", "desc"), ("sort", "relevance"), ("site", "stackoverflow"), ("pagesize", "10"), ("q", query)],
            ),
            _ => (
                "https://en.wikipedia.org/w/api.php",
                vec![("action", "query"), ("list", "search"), ("format", "json"), ("srlimit", "10"), ("srsearch", query)],
            ),
        };
        let url = match (&self.base, engine) {
            (_, SEARXNG) => searxng_search(url).map_err(|why| Miss::Refused(why.into(), None))?,
            (Some(base), _) => format!("{base}/{engine}"),
            _ => url.to_string(),
        };
        // reqwest and wreq have the same shape but not the same types.
        macro_rules! get {
            ($client:expr) => {{
                let resp = $client.get(&url).query(&params).timeout(self.timeout).send().await.map_err(|e| {
                    if e.is_connect() {
                        Miss::Unreached("could not be reached".into())
                    } else {
                        Miss::Refused(if e.is_timeout() { "took too long" } else { "the request failed" }.into(), None)
                    }
                })?;
                let retry = resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(retry_after);
                let status = resp.status().as_u16();
                (status, retry, resp.text().await.map_err(|_| Miss::Refused("its answer broke off".into(), None))?)
            }};
        }
        // APIs that welcome programs want a client that says what it is, not one posing as a browser.
        let use_plain = matches!(engine, WIKIPEDIA | HACKERNEWS | STACKOVERFLOW | SEARXNG);
        let (status, retry, body) = if use_plain { get!(plain_client()) } else { get!(client()) };
        if engine == SEARXNG && status == 403 {
            return Err(Miss::Refused("HTTP 403: add json to search.formats in the server's settings.yml, or let this device past its limiter".into(), None));
        }
        // DuckDuckGo sends its challenge page as a 202.
        if !(200..300).contains(&status) {
            return Err(Miss::Refused(format!("HTTP {status}"), retry));
        }
        // Stack Exchange's terms: a `backoff` in an answer is how long to stay away.
        if engine == STACKOVERFLOW {
            if let Some(secs) = serde_json::from_str::<Value>(&body).ok().and_then(|v| v["backoff"].as_u64()) {
                let mut st = self.state();
                let s = st.engines.entry(STACKOVERFLOW).or_default();
                s.rest_until = Some(Instant::now() + Duration::from_secs(secs).min(MAX_RETRY_AFTER));
                s.why = "asked for a pause".into();
            }
        }
        match parse(engine, query, &body) {
            Ok(hits) if hits.is_empty() => Err(Miss::Empty),
            Ok(hits) => Ok(hits),
            Err(why) => Err(Miss::Refused(why, retry)),
        }
    }

    /// No results: either nothing matches, or no engine would answer, and then when one will.
    fn nothing(&self, query: &str, failures: Vec<String>, empty: bool, server: bool) -> Value {
        if empty {
            return json!({
                "query": query,
                "results": [],
                "note": "The engines that answered found nothing for these words. Try fewer or different ones.",
                "partial_engine_failures": failures,
            });
        }
        let now = Instant::now();
        let st = self.state();
        let mut resting: Vec<(Duration, String)> = WEB
            .into_iter()
            .chain(OPEN)
            .chain(server.then_some(SEARXNG))
            .filter_map(|e| {
                let s = st.engines.get(e)?;
                let left = s.rest_left(now)?;
                Some((left, format!("{e}: {}, ready again in about {} min", s.why, minutes(left))))
            })
            .collect();
        resting.sort_by_key(|(left, _)| *left);
        // When the web can be searched again: a small source back from its pause brings no web results.
        let back = WEB.into_iter().chain(server.then_some(SEARXNG)).filter_map(|e| st.engines.get(e)?.rest_left(now)).min();
        let error = match back {
            Some(left) => format!(
                "Search is unavailable for about {} min: the engines are refusing automated searches from this \
                 connection. This does NOT mean the topic has no results. Don't search again before then. You can \
                 still read pages with smart_fetch when you know the address, such as a project's or company's own \
                 site, its documentation, or https://en.wikipedia.org/wiki/<Topic>. Otherwise answer from what you \
                 already have, and tell the user that search was unavailable.",
                minutes(left)
            ),
            None => "No search engine could be reached: this device may be offline. This does NOT mean the topic has \
                     no results. Answer from what you already have, and tell the user that search was unavailable."
                .into(),
        };
        let why: Vec<String> = if back.is_none() { failures } else { resting.into_iter().map(|(_, l)| l).collect() };
        let mut out = json!({ "query": query, "results": [], "error": error, "engine_failures": why });
        if back.is_some() {
            unavailable(&mut out, server);
        }
        out
    }
}

/// Mark an answer the web engines had no part in, for [`point_to`], with what the user can do about it.
fn unavailable(out: &mut Value, server: bool) {
    out["web_search"] = json!("unavailable");
    if !server {
        out["for_the_user"] = json!(ADD_SERVER);
    }
}

/// When the engines refused and this zone has a web search from a connected
/// server, the answer sends the model there. `others`: the tools it may call.
pub fn point_to(result: String, others: &[String]) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(&result) else { return result };
    if others.is_empty() || v["web_search"] != "unavailable" {
        return result;
    }
    let names: Vec<String> = others.iter().map(|n| format!("`{n}`")).collect();
    let key = if v.get("error").is_some() { "error" } else { "note" };
    v[key] = json!(format!(
        "The built-in web search engines are refusing automated searches from this connection for now. This does NOT mean \
         the topic has no results. Search with {} instead: it is a web search from a server the user connected.",
        names.join(" or ")
    ));
    v.as_object_mut().map(|o| o.remove("for_the_user"));
    v.to_string()
}

/// Whether a connected server's tool searches the web, going by its name, what
/// it says it does, and a query to fill in. A mailbox or code search is not one.
pub fn is_web_search(t: &Tool) -> bool {
    let f = &t.function;
    let Some((_, name)) = crate::mcp::parse_qualified(&f.name) else { return false };
    let name = name.to_lowercase();
    let says = format!("{name} {}", f.description).to_lowercase();
    name.contains("search")
        && says.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "web" | "internet"))
        && ["query", "q"].iter().any(|k| f.parameters["properties"].get(k).is_some())
}

fn minutes(d: Duration) -> u64 {
    d.as_secs().div_ceil(60).max(1)
}

/// `Retry-After`: seconds, or a date.
pub(crate) fn retry_after(v: &str) -> Option<Duration> {
    let v = v.trim();
    v.parse().ok().map(Duration::from_secs).or_else(|| {
        let at = chrono::DateTime::parse_from_rfc2822(v).ok()?;
        (at.with_timezone(&chrono::Utc) - chrono::Utc::now()).to_std().ok()
    })
}

/// The search address of a SearXNG server, from what the user typed: its front
/// page, or the search page itself.
fn searxng_search(address: &str) -> Result<String, &'static str> {
    if !crate::tools::web_util::is_http_link(address) {
        return Err("its address in Settings must start with http:// or https://");
    }
    // Settings can be read by agents, so a password must not live there.
    if address.split('/').nth(2).is_some_and(|host| host.contains('@')) {
        return Err("its address in Settings must not hold a user name or password");
    }
    let base = address.split(['?', '#']).next().unwrap_or(address).trim_end_matches('/');
    Ok(format!("{}/search", base.strip_suffix("/search").unwrap_or(base)))
}

/// A client that says it is a program, for the engines that are APIs.
fn plain_client() -> &'static reqwest::Client {
    static C: LazyLock<reqwest::Client> = LazyLock::new(|| {
        reqwest::Client::builder()
            .user_agent("desktop-research-assistant/1.0")
            // The user's server may move http to https, but not send us to another machine.
            .redirect(reqwest::redirect::Policy::custom(|a| {
                let same = a.previous().last().is_some_and(|p| p.host_str() == a.url().host_str());
                if same && a.previous().len() <= 5 { a.follow() } else { a.stop() }
            }))
            .build()
            .unwrap_or_default()
    });
    &C
}

// ── Reading what came back ────────────────────────────────────────────────────

/// An engine's page as results. `Ok(empty)` only when it says nothing matches; a
/// challenge, hidden links, decoys or changed markup are an `Err` saying which.
fn parse(engine: &str, query: &str, body: &str) -> Result<Vec<Hit>, String> {
    let hits = match engine {
        SEARXNG => return parse_searxng(body),
        WIKIPEDIA => parse_wikipedia(body),
        HACKERNEWS => parse_hackernews(body),
        STACKOVERFLOW => parse_stackexchange(body),
        "duckduckgo" => parse_duckduckgo(body),
        "bing" => parse_bing(body),
        "yahoo" => parse_yahoo(body),
        // Organic titles only; these engines' enrichment cards use other classes.
        "brave" => parse_direct_anchors(body, "a.l1", "brave.com"),
        "ecosia" => parse_direct_anchors(body, "a.result__link", "ecosia.org"),
        _ => parse_yandex(body),
    }?;
    // Open APIs: drop individual off-topic hits, and treat none left as "nothing found", not a refusal.
    if OPEN.contains(&engine) {
        return Ok(filter_on_topic(query, hits));
    }
    if !hits.is_empty() {
        return if related(query, &hits) { Ok(hits) } else { Err("sent results that have nothing to do with the query".into()) };
    }
    // Brave replaces every result's address with a coded one for a client it takes for a program.
    if body.contains("href=\"/go/v1/") {
        return Err("hides its result links from automated searches".into());
    }
    let lower = body.to_lowercase();
    if ["captcha", "not a robot", "unusual traffic", "anomaly", "checking your browser", "challenge-platform"].iter().any(|m| lower.contains(m)) {
        return Err("asked for proof that a person is searching".into());
    }
    if ["class=\"b_no\"", "class=\"no-results\"", "did not find results for"].iter().any(|m| lower.contains(m)) {
        return Ok(hits);
    }
    Err("sent a page with no results this app can read".into())
}

/// Generic words that say *how* the user wants results, not *what* the subject is.
const NEWS_WORDS: &[&str] = &["latest", "recent", "news", "today", "tomorrow", "yesterday", "breaking", "headlines"];
const GENERIC_QUALIFIERS: &[&str] = &[
    "best", "top", "good", "great", "latest", "recent", "news", "today", "breaking", "headlines",
    "current", "price", "cost",
];

fn wants_latest(query: &str) -> bool {
    let this_year = chrono::Local::now().format("%Y").to_string();
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| NEWS_WORDS.contains(&w) || w == this_year)
}

/// Remove news/recency words when querying HN's `search_by_date` so stories without literal "news" still match.
fn strip_news_words(query: &str) -> String {
    let kept: Vec<&str> = query
        .split_whitespace()
        .filter(|w| {
            let clean = w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
            !matches!(clean.as_str(), "latest" | "recent" | "news" | "today" | "breaking" | "headlines")
        })
        .collect();
    if kept.is_empty() { query.to_string() } else { kept.join(" ") }
}

/// Characters from scripts written without spaces, or with endings joined to the word (Korean).
fn is_unspaced_char(c: char) -> bool {
    matches!(c, '\u{0e00}'..='\u{0eff}' | '\u{1000}'..='\u{109f}' | '\u{1780}'..='\u{17ff}'
        | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}')
}

/// Extract overlapping 2-char bigrams from runs of unspaced-script characters so
/// CJK/Korean/Thai queries can still be checked against decoy pages (e.g. English
/// login pages from Bing) without requiring whole phrases to match verbatim.
fn unspaced_bigrams(query: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut run: Vec<char> = Vec::new();
    let flush = |run: &mut Vec<char>, out: &mut Vec<String>| {
        for w in run.windows(2) {
            out.push(w.iter().collect::<String>().to_lowercase());
        }
        run.clear();
    };
    for c in query.chars() {
        if is_unspaced_char(c) {
            run.push(c);
        } else if !run.is_empty() {
            flush(&mut run, &mut out);
        }
    }
    if !run.is_empty() {
        flush(&mut run, &mut out);
    }
    out.sort();
    out.dedup();
    out
}

/// No stems means the query can't be judged by its words.
/// Returns `(stems, need, min_stems_to_judge)`.
fn stem_matcher(query: &str, drop_qualifiers: bool) -> (Vec<String>, usize, usize) {
    let bigrams = unspaced_bigrams(query);
    let mut terms: Vec<String> = crate::tools::web_util::query_terms(query)
        .into_iter()
        .filter(|t| !t.chars().any(is_unspaced_char))
        .filter(|t| !drop_qualifiers || !GENERIC_QUALIFIERS.contains(&t.as_str()))
        .collect();
    terms.sort();
    terms.dedup();
    // The start of a word, so "bicycles" finds "bicycle".
    let latin: Vec<String> = terms.iter().map(|t| t.chars().take(5).collect()).collect();
    if !bigrams.is_empty() {
        let mut stems = latin.clone();
        stems.extend(bigrams);
        // Mixed Latin + CJK query (e.g. "MacBook 価格") may return good Latin-only results
        // matching the product/company name, so 1 match suffices when there is only 1 Latin stem.
        let need = if latin.len() == 1 || stems.len() < 2 { 1 } else { 2 };
        return (stems, need, 1);
    }
    let need = (latin.len() * 2).div_ceil(5).max(2);
    (latin, need, 2)
}

fn hit_matches(stems: &[String], need: usize, hit: &Hit) -> bool {
    let text = format!("{} {} {}", hit.title, hit.snippet, hit.url).to_lowercase();
    stems.iter().filter(|s| text.contains(s.as_str())).count() >= need
}

/// Drop individual off-topic results from open APIs (Wikipedia, Hacker News, Stack Overflow).
fn filter_on_topic(query: &str, hits: Vec<Hit>) -> Vec<Hit> {
    let (stems, need, min_stems) = stem_matcher(query, true);
    if stems.len() < min_stems {
        return hits;
    }
    hits.into_iter().filter(|h| hit_matches(&stems, need, h)).collect()
}

/// Whether a page of results is about the query at all. Bing answers a client it
/// takes for a program with ten pages matching one word of it ("history of the
/// bicycle": Google's My Activity, Edge's browser history), or unrelated login
/// pages for non-English queries. Generic qualifiers ("latest", "price", "current")
/// are dropped so queries like "current bitcoin price" don't falsely reject real
/// results that omit the word "price". Real results carry several subject words
/// (or CJK bigrams); one page in five is enough.
fn related(query: &str, hits: &[Hit]) -> bool {
    let (stems, need, min_stems) = stem_matcher(query, true);
    if stems.len() < min_stems {
        return true;
    }
    let on_topic = hits.iter().filter(|h| hit_matches(&stems, need, h)).count();
    on_topic * 5 >= hits.len()
}

// ── Reciprocal Rank Fusion ────────────────────────────────────────────────────

struct Merged {
    hit: Hit,
    engines: Vec<String>,
}

/// Fuse per-engine ranked lists into one. RRF scores a URL as the sum over
/// engines of `1/(k + rank)` (k = 60, the standard constant); appearing high in
/// several engines beats ranking first in only one. URLs are keyed by a
/// normalized form so the same page from two engines merges into one row that
/// records both as `found_by`.
fn fuse(engine_lists: &[(&str, Vec<Hit>)], n: usize) -> Vec<Merged> {
    const K: f64 = 60.0;
    use std::collections::{HashMap, HashSet};

    struct Acc {
        score: f64,
        first_seen: usize,
        hit: Hit,
        engines: Vec<String>,
    }
    let mut acc: HashMap<String, Acc> = HashMap::new();
    let mut seq = 0usize;

    for (engine, hits) in engine_lists {
        // Each engine votes at most once per normalized URL so duplicate submissions
        // (e.g. two Hacker News posts to the same article) don't double-boost a rank.
        let mut seen_here: HashSet<String> = HashSet::new();
        for (rank, hit) in hits.iter().enumerate() {
            let key = norm_url(&hit.url);
            if key.is_empty() || !seen_here.insert(key.clone()) {
                continue;
            }
            let contribution = 1.0 / (K + rank as f64 + 1.0);
            let entry = acc.entry(key).or_insert_with(|| {
                let first_seen = seq;
                seq += 1;
                Acc {
                    score: 0.0,
                    first_seen,
                    hit: hit.clone(),
                    engines: Vec::new(),
                }
            });
            entry.score += contribution;
            entry.engines.push((*engine).to_string());
            // Prefer the longest snippet / title seen across engines.
            if hit.snippet.len() > entry.hit.snippet.len() {
                entry.hit.snippet = hit.snippet.clone();
            }
            if entry.hit.title.trim().is_empty() && !hit.title.trim().is_empty() {
                entry.hit.title = hit.title.clone();
            }
        }
    }

    let mut merged: Vec<(f64, usize, Merged)> = acc
        .into_values()
        .map(|a| {
            (
                a.score,
                a.first_seen,
                Merged {
                    hit: a.hit,
                    engines: a.engines,
                },
            )
        })
        .collect();
    // Highest fused score first; ties broken deterministically by first-seen order.
    merged.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    merged.into_iter().take(n).map(|(_, _, m)| m).collect()
}

/// Normalize a URL for cross-engine dedup: lowercase host, drop scheme, `www.`,
/// a trailing slash, and any `#fragment`. Keeps the path + query so distinct
/// pages stay distinct.
fn norm_url(url: &str) -> String {
    let no_frag = url.split('#').next().unwrap_or(url);
    let after = no_frag.split("://").nth(1).unwrap_or(no_frag);
    let mut s = after.to_string();
    if let Some(rest) = s.strip_prefix("www.") {
        s = rest.to_string();
    }
    let s = s.trim_end_matches('/');
    // lowercase only the host portion; leave the path case-sensitive
    match s.split_once('/') {
        Some((host, path)) => format!("{}/{}", host.to_lowercase(), path),
        None => s.to_lowercase(),
    }
}

// ── Engine: DuckDuckGo (html.duckduckgo.com) ──────────────────────────────────

fn parse_duckduckgo(html: &str) -> Result<Vec<Hit>, String> {
    let doc = Html::parse_document(html);
    let link_sel = Selector::parse("a.result__a").map_err(|e| e.to_string())?;
    let snip_sel = Selector::parse(".result__snippet").map_err(|e| e.to_string())?;

    let mut hits = Vec::new();
    for link in doc.select(&link_sel) {
        if hits.len() >= PER_ENGINE {
            break;
        }
        let title = link.text().collect::<String>().trim().to_string();
        let href = link.value().attr("href").unwrap_or("");
        let url = decode_ddg_url(href);
        if url.is_empty() || !url.starts_with("http") || url.contains("duckduckgo.com") {
            continue;
        }
        // The one in this result's own box, the largest that holds no other result: not every result has one.
        let snippet = link
            .ancestors()
            .filter_map(scraper::ElementRef::wrap)
            .take_while(|a| a.select(&link_sel).count() == 1)
            .find_map(|a| a.select(&snip_sel).next())
            .map(|s| s.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        hits.push(Hit { title, url, snippet });
    }
    Ok(hits)
}

/// DDG links look like `//duckduckgo.com/l/?uddg=<percent-encoded-url>&rut=...`.
fn decode_ddg_url(href: &str) -> String {
    if let Some(pos) = href.find("uddg=") {
        let encoded = &href[pos + 5..];
        let encoded = encoded.split('&').next().unwrap_or(encoded);
        percent_decode(encoded)
    } else if href.starts_with("http") {
        href.to_string()
    } else if let Some(rest) = href.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        String::new()
    }
}

// ── Generic HTML helpers ──────────────────────────────────────────────────────

/// Parse an engine whose organic result is a single title anchor with a *direct*
/// (non-redirect) href, matched by `title_css`. `skip_host` drops the engine's
/// own links. Snippets aren't paired (engine-specific); fusion fills them in
/// from whichever engine did carry one.
fn parse_direct_anchors(
    html: &str,
    title_css: &str,
    skip_host: &str,
) -> Result<Vec<Hit>, String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse(title_css).map_err(|e| e.to_string())?;
    let mut hits = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for a in doc.select(&sel) {
        if hits.len() >= PER_ENGINE {
            break;
        }
        let href = a.value().attr("href").unwrap_or("");
        if !href.starts_with("http") || href.contains(skip_host) {
            continue;
        }
        if !seen.insert(href.to_string()) {
            continue;
        }
        let title = a.text().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        hits.push(Hit {
            title,
            url: href.to_string(),
            snippet: String::new(),
        });
    }
    Ok(hits)
}

// ── Engine: Yandex ────────────────────────────────────────────────────────────

fn parse_yandex(html: &str) -> Result<Vec<Hit>, String> {
    let doc = Html::parse_document(html);
    let link_sel = Selector::parse("a.OrganicTitle-Link").map_err(|e| e.to_string())?;
    let snip_sel = Selector::parse(".OrganicText").map_err(|e| e.to_string())?;
    let mut hits = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for link in doc.select(&link_sel) {
        if hits.len() >= PER_ENGINE {
            break;
        }
        let href = link.value().attr("href").unwrap_or("");
        if !href.starts_with("http") || href.contains("yandex") {
            continue;
        }
        if !seen.insert(href.to_string()) {
            continue;
        }
        let title = link.text().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        // The snippet in this result's own card, stopping before an ancestor holding another result.
        let snippet = link
            .ancestors()
            .filter_map(scraper::ElementRef::wrap)
            .take_while(|a| a.select(&link_sel).count() == 1)
            .find_map(|a| a.select(&snip_sel).next())
            .map(|s| s.text().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        hits.push(Hit {
            title,
            url: href.to_string(),
            snippet,
        });
    }
    Ok(hits)
}

// ── Engine: Yahoo ─────────────────────────────────────────────────────────────
// Result titles are `<h3 ...> <a>` whose href is an `r.search.yahoo.com/…/RU=…`
// redirect wrapping the real target (percent-encoded in the `RU=` path segment).
// The anchor text prepends a breadcrumb URL to the title; we keep it as-is
// (display only — fusion keys on the decoded URL).

fn parse_yahoo(html: &str) -> Result<Vec<Hit>, String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("h3 a[href]").map_err(|e| e.to_string())?;
    let mut hits = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for a in doc.select(&sel) {
        if hits.len() >= PER_ENGINE {
            break;
        }
        let href = a.value().attr("href").unwrap_or("");
        let url = decode_yahoo_url(href);
        // Skip empties, the vertical tabs (video/image/news search), and self-links.
        if url.is_empty() || !url.starts_with("http") || url.contains("yahoo.com") {
            continue;
        }
        if !seen.insert(url.clone()) {
            continue;
        }
        let title = a.text().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        hits.push(Hit { title, url, snippet: String::new() });
    }
    Ok(hits)
}

/// Yahoo wraps targets as `https://r.search.yahoo.com/…/RU=<percent-encoded>/RK=…`.
/// Extract and decode the `RU=` segment; pass a direct http href through.
fn decode_yahoo_url(href: &str) -> String {
    if let Some(pos) = href.find("/RU=") {
        let rest = &href[pos + 4..];
        let enc = rest.split("/RK=").next().unwrap_or(rest);
        let enc = enc.split('/').next().unwrap_or(enc);
        return percent_decode(enc);
    }
    if href.starts_with("http") && !href.contains("search.yahoo.com") {
        return href.to_string();
    }
    String::new()
}

// ── Engine: Wikipedia ─────────────────────────────────────────────────────────
// Not a web engine: the encyclopedia's own search API, which welcomes programs
// that say what they are. It searches the text of the articles, so an ordinary
// question finds the pages about it.

fn parse_wikipedia(body: &str) -> Result<Vec<Hit>, String> {
    let data: Value = serde_json::from_str(body).map_err(|_| "sent an answer this app can't read".to_string())?;
    let rows = data.pointer("/query/search").and_then(Value::as_array).ok_or("sent an answer this app can't read")?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let title = r["title"].as_str()?.to_string();
            let snippet = Html::parse_fragment(r["snippet"].as_str().unwrap_or("")).root_element().text().collect();
            // `?curid=` needs no escaping of the title, but a readable address makes a better citation.
            let url = format!("https://en.wikipedia.org/wiki/{}", title.replace(' ', "_").replace('%', "%25").replace('?', "%3F").replace('#', "%23"));
            Some(Hit { title, url, snippet })
        })
        .collect())
}

// ── Engine: Hacker News (Algolia) ─────────────────────────────────────────────
// Keyless JSON API: https://hn.algolia.com/api (10,000 requests/hour per IP).

fn parse_hackernews(body: &str) -> Result<Vec<Hit>, String> {
    let data: Value = serde_json::from_str(body).map_err(|_| "sent an answer this app can't read".to_string())?;
    let rows = data["hits"].as_array().ok_or("sent an answer this app can't read")?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let title = r["title"].as_str()?.trim().to_string();
            if title.is_empty() {
                return None;
            }
            let url = r["url"]
                .as_str()
                .filter(|u| crate::tools::web_util::is_http_link(u))
                .map(String::from)
                .or_else(|| r["objectID"].as_str().map(|id| format!("https://news.ycombinator.com/item?id={id}")))?;
            let snippet = r["story_text"]
                .as_str()
                .map(|s| Html::parse_fragment(s).root_element().text().collect::<String>())
                .map(|s| crate::tools::web_util::collapse_ws(&s))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    let date = r["created_at"].as_str().and_then(|d| d.get(..10)).unwrap_or("");
                    if date.is_empty() { String::new() } else { format!("Hacker News, {date}") }
                });
            Some(Hit { title, url, snippet })
        })
        .collect())
}

// ── Engine: Stack Overflow (Stack Exchange API) ───────────────────────────────
// Keyless anonymous JSON API: 300 requests/day per IP. Because reqwest has no
// gzip feature enabled here, Stack Exchange answers with plain JSON.

fn parse_stackexchange(body: &str) -> Result<Vec<Hit>, String> {
    let data: Value = serde_json::from_str(body).map_err(|_| "sent an answer this app can't read".to_string())?;
    let rows = data["items"].as_array().ok_or("sent an answer this app can't read")?;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let raw_title = r["title"].as_str()?;
            let title = Html::parse_fragment(raw_title).root_element().text().collect::<String>();
            let title = crate::tools::web_util::collapse_ws(&title);
            let url = r["link"].as_str().filter(|u| crate::tools::web_util::is_http_link(u))?.to_string();
            let tags: Vec<&str> = r["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).take(5).collect();
            let answered = if r["is_answered"].as_bool().unwrap_or(false) { "answered" } else { "unanswered" };
            let snippet = if tags.is_empty() {
                format!("Stack Overflow ({answered})")
            } else {
                format!("Stack Overflow ({answered}) · tags: {}", tags.join(", "))
            };
            Some(Hit { title, url, snippet })
        })
        .collect())
}

// ── Engine: SearXNG ───────────────────────────────────────────────────────────

fn parse_searxng(body: &str) -> Result<Vec<Hit>, String> {
    let data: Value = serde_json::from_str(body).map_err(|_| "its answer is not a SearXNG result list".to_string())?;
    let rows = data["results"].as_array().ok_or("its answer is not a SearXNG result list")?;
    let text = |v: &Value| crate::tools::web_util::collapse_ws(v.as_str().unwrap_or(""));
    let hits: Vec<Hit> = rows
        .iter()
        .filter(|r| r["url"].as_str().is_some_and(crate::tools::web_util::is_http_link))
        .take(PER_ENGINE)
        .map(|r| Hit { title: text(&r["title"]), url: text(&r["url"]), snippet: text(&r["content"]) })
        .collect();
    // The engines it asks can refuse it too, each as `[name, reason]`.
    let refused: Vec<&str> = data["unresponsive_engines"].as_array().into_iter().flatten().filter_map(|e| e[0].as_str()).collect();
    if hits.is_empty() && !refused.is_empty() {
        return Err(format!("the engines it asks are not answering it ({})", refused.join(", ")));
    }
    Ok(hits)
}

/// The words of a query with any of them enough: for a long question no one article answers whole.
fn any_word(query: &str) -> Option<String> {
    let terms = crate::tools::web_util::query_terms(query);
    (terms.len() > 1).then(|| terms.join(" OR "))
}

/// Narrow a long query to 3 terms for Stack Exchange's strict-AND search: keep
/// the first non-generic term (usually the library/language name, e.g. `sqlx`)
/// plus the 2 longest remaining terms, in their original order.
fn short_query(query: &str) -> Option<String> {
    let mut terms: Vec<String> = crate::tools::web_util::query_terms(query)
        .into_iter()
        .filter(|t| !GENERIC_QUALIFIERS.contains(&t.as_str()))
        .collect();
    let mut seen = std::collections::HashSet::new();
    terms.retain(|t| seen.insert(t.clone()));
    if terms.len() <= 3 {
        return None;
    }
    let mut rest: Vec<(usize, usize)> = terms.iter().enumerate().skip(1).map(|(i, t)| (i, t.chars().count())).collect();
    rest.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut keep: Vec<usize> = vec![0];
    keep.extend(rest.into_iter().take(2).map(|(i, _)| i));
    keep.sort_unstable();
    Some(keep.into_iter().map(|i| terms[i].as_str()).collect::<Vec<_>>().join(" "))
}

// ── Engine: Bing ──────────────────────────────────────────────────────────────
// Third independent opinion. Result links are usually direct; some are wrapped
// in a bing.com/ck/a tracking redirect whose real target is a base64url `u=a1…`
// parameter, which we decode.

fn parse_bing(html: &str) -> Result<Vec<Hit>, String> {
    let doc = Html::parse_document(html);
    let item_sel = Selector::parse("li.b_algo").map_err(|e| e.to_string())?;
    let title_sel = Selector::parse("h2 a").map_err(|e| e.to_string())?;
    let snip_sel = Selector::parse(".b_caption p, p").map_err(|e| e.to_string())?;

    let mut hits = Vec::new();
    for li in doc.select(&item_sel) {
        if hits.len() >= PER_ENGINE {
            break;
        }
        let Some(a) = li.select(&title_sel).next() else {
            continue;
        };
        let href = a.value().attr("href").unwrap_or("");
        let url = decode_bing_url(href);
        if url.is_empty() || !url.starts_with("http") || url.contains("bing.com") {
            continue;
        }
        let title = a.text().collect::<String>().trim().to_string();
        let snippet = li
            .select(&snip_sel)
            .next()
            .map(|s| s.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        hits.push(Hit { title, url, snippet });
    }
    Ok(hits)
}

/// Direct Bing hrefs pass through. A `bing.com/ck/a?...&u=a1<base64url>&...`
/// redirect is decoded by base64url-decoding the `u` value (minus its `a1`
/// prefix); if that fails we drop the link rather than emit the tracker.
fn decode_bing_url(href: &str) -> String {
    if href.starts_with("http") && !href.contains("bing.com/ck/") {
        return href.to_string();
    }
    let Some(pos) = href.find("u=a1") else {
        return String::new();
    };
    let raw = &href[pos + 4..];
    let raw = raw.split('&').next().unwrap_or(raw);
    use base64::Engine;
    match base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(raw) {
        Ok(bytes) => String::from_utf8(bytes).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// `MULTIZONE_SEARCH_STUB`: one "engine" that is a local test server.
async fn stub_search(base: &str, query: &str, n: usize) -> AppResult<String> {
    let v: Value = reqwest::Client::new()
        .get(base)
        .query(&[("q", query), ("n", &n.to_string())])
        .send()
        .await
        .map_err(|e| crate::error::AppError::Other(format!("search stub: {e}")))?
        .json()
        .await
        .map_err(|e| crate::error::AppError::Other(format!("search stub: {e}")))?;
    // A stub can also play an outage.
    if v.get("web_search").is_some() {
        return Ok(v.to_string());
    }
    let results: Vec<Value> = v["results"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .take(n)
        .enumerate()
        .map(|(i, r)| json!({ "ref": i + 1, "title": r["title"], "url": r["url"], "snippet": r["snippet"], "found_by": ["stub"] }))
        .collect();
    Ok(json!({ "query": query, "results": results, "engines_used": ["stub"] }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn norm_dedups_www_and_slash_and_frag() {
        assert_eq!(norm_url("https://www.Example.com/Path/"), norm_url("http://example.com/Path"));
        assert_eq!(norm_url("https://example.com/a#top"), "example.com/a");
    }

    #[test]
    fn fusion_rewards_agreement() {
        let a = vec![
            Hit { title: "A".into(), url: "https://x.com/1".into(), snippet: "".into() },
            Hit { title: "B".into(), url: "https://x.com/2".into(), snippet: "long snippet".into() },
        ];
        let b = vec![
            Hit { title: "B".into(), url: "https://x.com/2".into(), snippet: "".into() },
        ];
        // /2 is found by both engines, so it should rank first despite being #2 in A.
        let merged = fuse(&[("e1", a), ("e2", b)], 5);
        assert_eq!(merged[0].hit.url, "https://x.com/2");
        assert_eq!(merged[0].engines.len(), 2);
        assert_eq!(merged[0].hit.snippet, "long snippet");
    }

    #[test]
    fn ddg_url_decodes() {
        let href = "//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F&rut=abc";
        assert_eq!(decode_ddg_url(href), "https://rust-lang.org/");
    }

    #[test]
    fn bing_direct_url_passthrough() {
        assert_eq!(decode_bing_url("https://rust-lang.org/"), "https://rust-lang.org/");
        assert_eq!(decode_bing_url("/ck/a?u=a1garbage"), "");
    }

    #[test]
    fn yahoo_url_decodes() {
        let href = "https://r.search.yahoo.com/_ylt=Awr;_ylu=abc/RU=https%3A%2F%2Frust-lang.org%2F/RK=2/RS=xyz";
        assert_eq!(decode_yahoo_url(href), "https://rust-lang.org/");
        assert_eq!(decode_yahoo_url("https://example.com/x"), "https://example.com/x");
        assert_eq!(decode_yahoo_url("https://video.search.yahoo.com/search"), "");
    }

    #[test]
    fn direct_anchor_parser_dedupes_and_skips_self_and_relative() {
        let html = r#"<html><body>
            <a class="l1" href="https://rust-lang.org/">Rust</a>
            <a class="l1" href="https://rust-lang.org/">Rust dup</a>
            <a class="l1" href="https://search.brave.com/settings">self</a>
            <a class="l1" href="/relative">rel</a>
            <a class="l1" href="https://en.wikipedia.org/wiki/Rust">Wiki</a>
        </body></html>"#;
        let hits = parse_direct_anchors(html, "a.l1", "brave.com").unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].url, "https://rust-lang.org/");
        assert_eq!(hits[1].url, "https://en.wikipedia.org/wiki/Rust");
    }

    #[test]
    fn a_result_without_a_snippet_does_not_take_the_next_ones() {
        let result = |n: &str, snippet: &str| format!("<div class='result'><h2><a class='result__a' href='https://{n}.example/'>{n}</a></h2>{snippet}</div>");
        let html = format!("<div>{}{}</div>", result("one", ""), result("two", "<a class='result__snippet'>About two</a>"));
        let hits = parse_duckduckgo(&html).unwrap();
        assert_eq!(hits.iter().map(|h| h.snippet.as_str()).collect::<Vec<_>>(), ["", "About two"]);
    }

    const BING_DECOY: &str = include_str!("testdata/search/bing-decoy.html");
    const BRAVE_CLOAKED: &str = include_str!("testdata/search/brave-cloaked.html");
    const DDG_CHALLENGE: &str = include_str!("testdata/search/duckduckgo-challenge.html");
    const BICYCLE: &str = "history of the bicycle";

    /// The pages saved on 16 Dec 2026: each says what it is instead of "no results".
    #[test]
    fn real_refusals_are_told_apart() {
        let err = |e: &str, body: &str| parse(e, BICYCLE, body).err().unwrap_or_else(|| panic!("{e} read as results"));
        assert!(err("duckduckgo", DDG_CHALLENGE).contains("proof"));
        assert!(err("ecosia", include_str!("testdata/search/ecosia-challenge.html")).contains("proof"));
        assert!(err("yandex", include_str!("testdata/search/yandex-challenge.html")).contains("proof"));
        assert!(err("brave", BRAVE_CLOAKED).contains("hides"));
        assert_eq!(parse_bing(BING_DECOY).unwrap().len(), 6, "the decoys do parse");
        assert!(err("bing", BING_DECOY).contains("nothing to do with"));
        assert!(err("bing", "<html><body>A new design</body></html>").contains("can read"));
        assert!(parse("bing", BICYCLE, r#"<ol><li class="b_no">none</li></ol>"#).unwrap().is_empty());
    }

    #[test]
    fn related_allows_real_results_and_single_words() {
        let hit = |t: &str| Hit { title: t.into(), url: "https://e.com/".into(), snippet: "".into() };
        assert!(related("bicycles history", &[hit("The history of the bicycle"), hit("Bikes")]));
        assert!(!related("bicycles history", &[hit("Clear your browser history"), hit("HISTORY channel")]));
        assert!(related("rust", &[hit("Anything")]), "one word can't be told apart");
        assert!(related("自転車の歴史", &[hit("自転車")]), "no spaces to split on");
        // Two phrases, no words: pages that answer hold neither phrase whole.
        assert!(related("東京の天気 明日の予報は？", &[hit("東京 明日の天気 - 天気予報")]));
        assert!(related("서울의 날씨는 어떻습니까", &[hit("서울 날씨 예보")]));
        assert_eq!(filter_on_topic("北京今天的天气怎么样？明天呢", vec![hit("北京天气预报")]).len(), 1);
        // Bing decoy pages (English/Portuguese Canva or Google Chat logins) for CJK or mixed CJK+English queries are rejected.
        assert!(!related(
            "東京 京都 新幹線 のぞみ 所要時間 料金",
            &[hit("Login to your Canva account"), hit("Faça login na sua conta do Canva")]
        ));
        assert!(!related(
            "東京駅 Kyoto Shinkansen Nozomi travel time fare JR",
            &[hit("Google Chat - Sign In | Google Workspace"), hit("Google Chat")]
        ));
        assert!(related("東京", &[hit("東京都の観光ガイド")]));
        assert!(!related("東京", &[hit("Login to your Canva account")]));
        // Mixed Latin + CJK query returning Latin-only results for the product still passes.
        assert!(related("MacBook 価格", &[hit("MacBook Air - Apple")]));
        assert!(!related("MacBook 価格", &[hit("Login to your Canva account")]));
        // Generic qualifiers ("current", "price", "latest") don't falsely reject real results.
        assert!(related("current bitcoin price", &[hit("Bitcoin (BTC) live value $95,000 - CoinMarketCap")]));
        assert!(related("latest rust news", &[hit("Rust 1.101.0 released")]));
    }

    #[test]
    fn fusion_deduplicates_per_engine_and_breaks_ties_deterministically() {
        let hn = vec![
            Hit { title: "First".into(), url: "https://nasa.gov/roman".into(), snippet: "".into() },
            Hit { title: "Second".into(), url: "https://nasa.gov/roman/".into(), snippet: "longer".into() },
            Hit { title: "Other".into(), url: "https://other.org/a".into(), snippet: "".into() },
        ];
        let wiki = vec![
            Hit { title: "Wiki".into(), url: "https://en.wikipedia.org/wiki/Roman".into(), snippet: "".into() },
        ];
        let merged = fuse(&[("hackernews", hn), ("wikipedia", wiki)], 5);
        assert_eq!(merged[0].hit.url, "https://nasa.gov/roman");
        assert_eq!(merged[0].engines, vec!["hackernews"], "one engine must not vote twice");
        // Tie at rank 0 between hackernews #1 and wikipedia #1: first-seen order wins deterministically.
        assert_eq!(merged[1].hit.url, "https://en.wikipedia.org/wiki/Roman");
    }

    #[test]
    fn short_query_narrows_long_queries_for_stackoverflow() {
        assert_eq!(short_query("rust borrow error"), None);
        let q = short_query("sqlx SqliteConnectOptions busy_timeout journal_mode WAL rust").unwrap();
        assert_eq!(q, "sqlx sqliteconnectoptions timeout");
    }

    #[tokio::test]
    async fn degraded_open_source_fallback_is_cached_briefly_and_yields_to_recovered_web_engine() {
        let call = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c = call.clone();
        let (mut e, seen) = fake(move |engine, _| match engine {
            WIKIPEDIA => (200, "", wiki_page()),
            "yandex" if c.load(std::sync::atomic::Ordering::Relaxed) >= 1 => (200, "", yandex_page()),
            _ => refused(),
        })
        .await;
        e.first_rest = Duration::from_millis(40);
        e.keep = Duration::from_millis(50);
        let first = e.search(BICYCLE, 5, None).await;
        assert_eq!(first["engines_used"], json!(["wikipedia"]));
        assert_eq!(first["web_search"], "unavailable");
        let asked_before = seen.lock().unwrap().len();
        // Immediate repeat during outage hits the brief degraded cache instead of hammering open APIs.
        let repeat = e.search(BICYCLE, 5, None).await;
        assert_eq!(repeat["engines_used"], json!(["wikipedia"]));
        assert_eq!(seen.lock().unwrap().len(), asked_before, "degraded fallback is cached briefly");
        // Web engine recovers and brief TTL expires: repeating gets Yandex, not cached Wikipedia.
        call.store(1, std::sync::atomic::Ordering::Relaxed);
        tokio::time::sleep(Duration::from_millis(70)).await;
        let second = e.search(BICYCLE, 5, None).await;
        assert_eq!(second["engines_used"], json!(["yandex"]), "{second}");
        assert!(second.get("web_search").is_none(), "{second}");
    }

    #[tokio::test]
    async fn the_same_search_after_a_nights_sleep_is_asked_again() {
        let (e, seen) = fake(|engine, _| if engine == "yandex" { (200, "", yandex_page()) } else { refused() }).await;
        let asked = || seen.lock().unwrap().iter().filter(|s| s.contains("yandex")).count();
        e.search(BICYCLE, 5, None).await;
        e.search(BICYCLE, 5, None).await;
        assert_eq!(asked(), 1);
        crate::util::clock::test::sleep(Duration::from_secs(8 * 3600));
        e.search(BICYCLE, 5, None).await;
        assert_eq!(asked(), 2, "last night's results came back");
    }

    #[test]
    fn retry_after_reads_seconds_and_dates() {
        assert_eq!(retry_after("90"), Some(Duration::from_secs(90)));
        let at = (chrono::Utc::now() + chrono::Duration::seconds(600)).to_rfc2822();
        assert!(retry_after(&at).is_some_and(|d| (590..=600).contains(&d.as_secs())));
        assert_eq!(retry_after("soon"), None);
    }

    type Reply = (u16, &'static str, String);

    /// A local server standing in for every engine: `/<engine>?…`. Returns the
    /// engines asked so far, in order.
    async fn fake(reply: impl Fn(&str, usize) -> Reply + Send + Sync + 'static) -> (Engines, std::sync::Arc<Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let (log, reply) = (seen.clone(), std::sync::Arc::new(reply));
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let (log, reply) = (log.clone(), reply.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let engine = head.split('/').nth(1).unwrap_or("").split(['?', ' ']).next().unwrap_or("").to_string();
                    let nth = {
                        let mut l = log.lock().unwrap();
                        l.push(engine.clone());
                        l.iter().filter(|e| **e == engine).count()
                    };
                    let (status, header, body) = reply(&engine, nth);
                    if status == 0 {
                        tokio::time::sleep(Duration::from_secs(30)).await; // never answers
                    }
                    let _ = sock
                        .write_all(format!("HTTP/1.1 {status} X\r\n{header}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes())
                        .await;
                });
            }
        });
        let engines = Engines {
            base: Some(base),
            gap: Duration::from_millis(5),
            timeout: Duration::from_millis(700),
            ..Default::default()
        };
        (engines, seen)
    }

    fn yandex_page() -> String {
        r#"<li class="serp-item"><a class="OrganicTitle-Link" href="https://cycling.org/h">The history of the bicycle</a><div class="OrganicText">Early bicycle history.</div></li>"#.into()
    }
    fn bing_page() -> String {
        r#"<li class="b_algo"><h2><a href="https://cycling.org/h">The history of the bicycle</a></h2><p>Early bicycle history.</p></li>"#.into()
    }
    fn wiki_page() -> String {
        json!({ "query": { "search": [{ "title": "Why a bicycle?", "snippet": "a <span class=\"searchmatch\">bicycle</span> history &amp; more" }] } }).to_string()
    }
    fn refused() -> Reply {
        (429, "", "no".into())
    }

    #[test]
    fn yandex_results_and_snippets_are_parsed() {
        let html = r#"<ul>
            <li class="serp-item">
                <a class="OrganicTitle-Link" href="https://one.example/bicycle">One <b>Bicycle</b></a>
            </li>
            <li class="serp-item">
                <a class="OrganicTitle-Link" href="https://two.example/bicycle">Two Bicycle</a>
                <div class="OrganicText">About <b>two</b> bicycles.</div>
            </li>
            <li class="serp-item">
                <a class="OrganicTitle-Link" href="https://yandex.com/search/">Self link</a>
                <div class="OrganicText">Skip me.</div>
            </li>
        </ul>"#;
        let hits = parse_yandex(html).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "One Bicycle");
        assert_eq!(hits[0].snippet, "");
        assert_eq!(hits[1].title, "Two Bicycle");
        assert_eq!(hits[1].snippet, "About two bicycles.");
    }

    #[tokio::test]
    async fn asks_two_engines_and_reuses_the_answer() {
        let (e, seen) = fake(|engine, _| if engine == "yandex" { (200, "", yandex_page()) } else { (202, "", DDG_CHALLENGE.into()) }).await;
        let out = e.search(BICYCLE, 8, None).await;
        assert_eq!(out["engines_used"], json!(["yandex"]));
        assert_eq!(out["results"][0]["url"], "https://cycling.org/h");
        assert_eq!(out["results"][0]["snippet"], "Early bicycle history.");
        assert!(out["partial_engine_failures"][0].as_str().unwrap().contains("proof"));
        assert_eq!(seen.lock().unwrap().len(), 2);
        assert_eq!(e.search("History of the Bicycle", 3, None).await["results"][0]["url"], "https://cycling.org/h");
        assert_eq!(seen.lock().unwrap().len(), 2, "the same question is not asked again");
    }

    fn hn_page() -> String {
        json!({ "hits": [{ "objectID": "42", "title": "History of the bicycle", "url": "https://hn.example/bicycle", "created_at": "2026-12-01T00:00:00Z" }] }).to_string()
    }
    fn so_page() -> String {
        json!({ "items": [{ "title": "History of how bicycle gears work &amp; shift", "link": "https://stackoverflow.com/questions/1", "tags": ["bicycle", "gears"], "is_answered": true }] }).to_string()
    }

    #[test]
    fn open_source_filters_individual_off_topic_hits() {
        assert!(wants_latest("latest space telescope news"));
        assert!(!wants_latest("history of the bicycle") && !wants_latest("measure electric current"));
        assert!(wants_latest(&format!("best keyboard {}", chrono::Local::now().format("%Y"))));
        assert_eq!(strip_news_words("latest space telescope news"), "space telescope");

        let so = parse(STACKOVERFLOW, "best mechanical keyboard", &json!({
            "items": [
                { "title": "What mechanical keyboard for coding?", "link": "https://stackoverflow.com/questions/1", "tags": ["keyboard"], "is_answered": true },
                { "title": "Best keyboard discipline for TextInput?", "link": "https://stackoverflow.com/questions/2", "tags": ["react-native"], "is_answered": true }
            ]
        }).to_string()).unwrap();
        assert_eq!(so.len(), 1);
        assert!(so[0].title.contains("mechanical keyboard"));

        let wiki = parse(WIKIPEDIA, "wellington weather tomorrow", &json!({
            "query": { "search": [
                { "title": "Ottawa", "snippet": "Wellington Street, Rideau Street" },
                { "title": "List of folk songs by Roud number", "snippet": "The Down-Hill of Life, Tomorrow" },
                { "title": "Newtown Park", "snippet": "Wellington weather track" }
            ]}
        }).to_string()).unwrap();
        assert_eq!(wiki.len(), 1);
        assert_eq!(wiki[0].title, "Newtown Park");
    }

    #[tokio::test]
    async fn pick_prefers_proven_engine_beside_one_unproven() {
        let (e, seen) = fake(|engine, _| if engine == "yandex" { (200, "", yandex_page()) } else { refused() }).await;
        e.search("history of the bicycle one", 5, None).await;
        assert_eq!(*seen.lock().unwrap(), ["yandex", "duckduckgo"]);
        seen.lock().unwrap().clear();
        // Second search keeps Yandex in round 1 beside only one untried engine (bing).
        e.search("history of the bicycle two", 5, None).await;
        let round2 = seen.lock().unwrap().clone();
        assert_eq!(round2.len(), 2, "{round2:?}");
        assert!(round2.contains(&"yandex".to_string()) && round2.contains(&"bing".to_string()), "{round2:?}");

        // When two engines are proven and no unproven engine is ready, both proven are asked.
        let e2 = Engines::default();
        let now = Instant::now();
        {
            let mut st = e2.state();
            st.engines.insert("yandex", Engine { last_ok: Some(now), last: Some(now), ..Default::default() });
            st.engines.insert("bing", Engine { last_ok: Some(now), last: Some(now - Duration::from_secs(10)), ..Default::default() });
            for name in ["duckduckgo", "brave", "yahoo", "ecosia"] {
                st.engines.insert(name, Engine { rest_until: Some(now + Duration::from_secs(60)), ..Default::default() });
            }
        }
        let picked: Vec<&str> = e2.pick(&[], false).into_iter().map(|(n, _)| n).collect();
        assert_eq!(picked, ["bing", "yandex"], "longest-unused proven engine goes first");
    }

    #[test]
    fn snapshot_and_restore_survive_clock_jumps() {
        let e = Engines::default();
        let now_mono = Instant::now();
        let now_wall = 2_000_000_000u64;
        {
            let mut st = e.state();
            st.engines.insert("yandex", Engine { last_ok: Some(now_mono), ..Default::default() });
            st.engines.insert("duckduckgo", Engine {
                strikes: 2,
                rest_until: Some(now_mono + Duration::from_secs(300)),
                why: "asked for proof".into(),
                ..Default::default()
            });
        }
        let snap = e.snapshot(now_wall, now_mono);
        assert!(snap["yandex"]["last_ok_at"].as_u64().unwrap() == now_wall);
        assert!(snap["duckduckgo"]["rest_until"].as_u64().unwrap() >= now_wall + 299);
        assert!(!snap.to_string().contains("bicycle"));

        let e2 = Engines::default();
        e2.restore(&snap, now_wall, now_mono);
        let st2 = e2.state();
        assert!(st2.engines["yandex"].last_ok.is_some());
        assert!(st2.engines["duckduckgo"].rest_left(now_mono).is_some_and(|d| d >= Duration::from_secs(299)));
        assert_eq!(st2.engines["duckduckgo"].strikes, 2);

        // Clock jumped backward: future last_ok is ignored and a rest is no longer than it was.
        let e3 = Engines::default();
        e3.restore(&snap, now_wall - 100_000, now_mono);
        let st3 = e3.state();
        assert!(st3.engines.get("yandex").is_none_or(|e| e.last_ok.is_none()));
        assert!(st3.engines["duckduckgo"].rest_left(now_mono).unwrap() <= MAX_REST);

        // An engine that asked for a day gets it, over a restart too, and no more than what was left when the clock jumps back.
        let day = Engines::default();
        day.state().engines.insert("bing", Engine { rest_until: Some(now_mono + MAX_RETRY_AFTER), ..Default::default() });
        let snap_day = day.snapshot(now_wall, now_mono);
        for (at, hours) in [(now_wall + 3600, 23), (now_wall - 100_000, 24)] {
            let e = Engines::default();
            e.restore(&snap_day, at, now_mono);
            assert_eq!(e.state().engines["bing"].rest_left(now_mono), Some(Duration::from_secs(hours * 3600)));
        }

        // A damaged row: nothing breaks, and no rest is longer than a day.
        for bad in [json!([1]), json!("x"), json!({ "yandex": 5 }), json!({ "yandex": { "strikes": -1, "rest_until": u64::MAX, "rest_left": u64::MAX, "last_ok_at": u64::MAX, "why": [] } })] {
            let e = Engines::default();
            e.restore(&bad, now_wall, now_mono);
            assert!(e.state().engines.values().all(|s| s.rest_left(now_mono).is_none_or(|d| d <= MAX_RETRY_AFTER)), "{bad}");
        }

        // Clock jumped far forward: rest has expired.
        let e4 = Engines::default();
        e4.restore(&snap, now_wall + 100_000, now_mono);
        assert!(e4.state().engines["duckduckgo"].rest_left(now_mono).is_none());
    }

    #[test]
    fn open_source_parsers_and_relevance() {
        let hn = parse(HACKERNEWS, BICYCLE, &json!({
            "hits": [
                { "objectID": "1", "title": "History of the bicycle", "url": "https://news.example/bike", "created_at": "2026-12-10T12:00:00Z" },
                { "objectID": "2", "title": "Ask HN: Best bicycle history book?", "story_text": "Looking for <b>bicycle</b> history." }
            ]
        }).to_string()).unwrap();
        assert_eq!(hn.len(), 2);
        assert_eq!(hn[0].snippet, "Hacker News, 2026-12-10");
        assert_eq!(hn[1].url, "https://news.ycombinator.com/item?id=2");
        assert_eq!(hn[1].snippet, "Looking for bicycle history.");
        assert!(parse(HACKERNEWS, BICYCLE, r#"{"hits":[]}"#).unwrap().is_empty());

        let so = parse(STACKOVERFLOW, "rust borrow checker error", &json!({
            "items": [{ "title": "Rust &amp; borrow checker error", "link": "https://stackoverflow.com/questions/9", "tags": ["rust"], "is_answered": true }]
        }).to_string()).unwrap();
        assert_eq!(so.len(), 1);
        assert_eq!(so[0].title, "Rust & borrow checker error");
        assert!(so[0].snippet.contains("answered") && so[0].snippet.contains("rust"));
        assert!(parse(STACKOVERFLOW, BICYCLE, r#"{"items":[]}"#).unwrap().is_empty());
        assert!(parse(STACKOVERFLOW, "how to make sourdough bread", &json!({
            "items": [{ "title": "Dynamic variables in R dataframe", "link": "https://stackoverflow.com/questions/2", "tags": ["r"], "is_answered": true }]
        }).to_string()).unwrap().is_empty(), "off the subject is nothing found, not a refusal");
    }

    /// The user's run: every web engine refuses. Twenty searches still get
    /// something, and each engine is asked once, not twenty times.
    #[tokio::test]
    async fn twenty_searches_with_the_web_engines_down() {
        let (e, seen) = fake(|engine, _| match engine {
            WIKIPEDIA => (200, "", wiki_page()),
            HACKERNEWS => (200, "", hn_page()),
            STACKOVERFLOW => (200, "", so_page()),
            "bing" => (200, "", BING_DECOY.into()),
            "brave" => (200, "", BRAVE_CLOAKED.into()),
            "yahoo" => (500, "", String::new()),
            _ => refused(),
        })
        .await;
        for i in 0..20 {
            let out = e.search(&format!("{BICYCLE} {i}"), 8, None).await;
            let results = out["results"].as_array().unwrap();
            assert!(!results.is_empty(), "search {i}: {out}");
            assert_eq!(out["web_search"], "unavailable");
            assert!(out["for_the_user"].as_str().unwrap().contains("SearXNG"));
            let note = out["note"].as_str().unwrap();
            assert!(note.starts_with("Only ") && note.contains("Wikipedia"), "{note}");
            assert!(!note.contains("Only Wikipedia answered"), "note must name the open sources that answered: {note}");
        }
        let seen = seen.lock().unwrap();
        for engine in WEB {
            assert_eq!(seen.iter().filter(|s| *s == engine).count(), 1, "{engine}");
        }
    }

    /// Small sources with nothing to say don't turn an outage into "nothing matches", and a pause one asks for is kept.
    #[tokio::test]
    async fn quiet_open_sources_and_a_backoff() {
        let (e, seen) = fake(|engine, _| match engine {
            HACKERNEWS => (200, "", r#"{"hits":[]}"#.into()),
            STACKOVERFLOW => (200, "", r#"{"items":[],"backoff":60}"#.into()),
            WIKIPEDIA => (200, "", json!({ "query": { "search": [{ "title": "Ottawa", "snippet": "a city" }] } }).to_string()),
            _ => refused(),
        })
        .await;
        let out = e.search(BICYCLE, 8, None).await;
        assert!(out.get("error").is_some() && out.get("for_the_user").is_some(), "{out}");
        e.search("another bicycle question", 8, None).await;
        assert!(out["error"].as_str().unwrap().contains("about 2 min"), "the web engines' rest, not the minute Stack Overflow asked for: {out}");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.iter().filter(|s| *s == STACKOVERFLOW).count(), 1);
        assert_eq!(seen.iter().filter(|s| *s == HACKERNEWS).count(), 2);
    }

    /// Two searches started together from a fresh state both get results when only one web engine answers.
    #[tokio::test]
    async fn two_fresh_searches_at_once_both_get_results() {
        let (e, _) = fake(|engine, _| if engine == "yandex" { (200, "", yandex_page()) } else { refused() }).await;
        let (a, b) = tokio::join!(e.search("history of the bicycle one", 5, None), e.search("history of the bicycle two", 5, None));
        assert_eq!(a["engines_used"], json!(["yandex"]), "{a}");
        assert_eq!(b["engines_used"], json!(["yandex"]), "{b}");
        assert!(!a["results"].as_array().unwrap().is_empty());
        assert!(!b["results"].as_array().unwrap().is_empty());
    }

    /// Nothing answers: the model is told when to come back and what to do, and nobody is asked again.
    #[tokio::test]
    async fn all_refusing_says_when_they_are_ready() {
        let (e, seen) = fake(|engine, _| if engine == "bing" { (429, "Retry-After: 900\r\n", String::new()) } else { refused() }).await;
        let out = e.search(BICYCLE, 8, None).await;
        let error = out["error"].as_str().unwrap();
        assert!(error.contains("about 2 min") && error.contains("smart_fetch"), "{error}");
        assert!(out["for_the_user"].as_str().unwrap().contains("SearXNG"));
        let why: Vec<&str> = out["engine_failures"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(why.len(), 9);
        assert!(why[8].contains("bing: HTTP 429, ready again in about 15 min"), "its Retry-After is honoured: {why:?}");
        e.search("another bicycle question", 8, None).await;
        assert_eq!(seen.lock().unwrap().len(), 9);
    }

    #[tokio::test]
    async fn a_rest_grows_and_ends_with_an_answer() {
        let (mut e, _) = fake(|engine, nth| if engine == "bing" && nth == 3 { (200, "", bing_page()) } else { refused() }).await;
        e.first_rest = Duration::from_millis(60);
        let rest = |e: &Engines| e.state().engines["bing"].rest_left(Instant::now()).unwrap_or_default();
        e.search("bicycle history one", 8, None).await;
        assert!(rest(&e) <= Duration::from_millis(60));
        tokio::time::sleep(Duration::from_millis(80)).await;
        e.search("bicycle history two", 8, None).await;
        assert!(rest(&e) > Duration::from_millis(100), "four times as long after a second refusal");
        tokio::time::sleep(Duration::from_millis(300)).await;
        let out = e.search("bicycle history three", 8, None).await;
        assert_eq!(out["engines_used"], json!(["bing"]), "{out}");
        assert_eq!(e.state().engines["bing"].strikes, 0);
    }

    #[tokio::test]
    async fn slow_empty_and_unreachable() {
        // A slow engine doesn't hold up one that answered.
        let (e, _) = fake(|engine, _| if engine == "yandex" { (200, "", yandex_page()) } else { (0, "", String::new()) }).await;
        let t = Instant::now();
        assert_eq!(e.search(BICYCLE, 8, None).await["engines_used"], json!(["yandex"]));
        assert!(t.elapsed() < Duration::from_secs(2));

        // Everyone answers "nothing": that is not an outage, and no engine rests for it.
        let nothing = r#"<li class="b_no"></li><div class="no-results"></div>"#;
        let (e, _) = fake(move |engine, _| {
            let body = match engine {
                WIKIPEDIA => r#"{"query":{"search":[]}}"#,
                HACKERNEWS => r#"{"hits":[]}"#,
                STACKOVERFLOW => r#"{"items":[]}"#,
                _ => nothing,
            };
            (200, "", body.into())
        }).await;
        let out = e.search(BICYCLE, 8, None).await;
        assert!(out.get("error").is_none() && out["note"].as_str().unwrap().contains("different"), "{out}");
        assert!(e.state().engines.values().all(|s| s.rest_until.is_none()));

        // Offline: no engine is blamed, so search works as soon as the network is back.
        let e = Engines { base: Some("http://127.0.0.1:9".into()), ..Default::default() };
        let out = e.search(BICYCLE, 8, None).await;
        assert!(out["error"].as_str().unwrap().contains("offline"), "{out}");
        assert!(e.state().engines.values().all(|s| s.rest_until.is_none()));
    }

    #[test]
    fn only_a_web_search_counts_as_one() {
        let tool = |name: &str, description: &str, arg: &str| {
            let mut t = definition();
            t.function.name = name.into();
            t.function.description = description.into();
            t.function.parameters = json!({ "properties": { arg: { "type": "string" } } });
            is_web_search(&t)
        };
        assert!(tool("mcp__0a1b2c3d__web_search_exa", "Search for any topic", "query"));
        assert!(tool("mcp__0a1b2c3d__tavily_search", "Search the web for current information.", "query"));
        assert!(!tool("mcp__0a1b2c3d__search_threads", "Search the user's mailbox", "query"));
        assert!(!tool("mcp__0a1b2c3d__search_hooks", "Find webhooks", "query"));
        assert!(!tool("mcp__0a1b2c3d__web_search_status", "Status of a web search", "id"));
        assert!(!tool("web_search", "Search the web", "query"), "built-in, not a server's");
    }

    #[tokio::test]
    async fn a_zones_own_web_search_is_named_when_the_engines_refuse() {
        let (e, _) = fake(|_, _| refused()).await;
        let out = e.search(BICYCLE, 8, None).await;
        assert!(out["for_the_user"].as_str().unwrap().contains("SearXNG"));
        assert_eq!(point_to(out.to_string(), &[]), out.to_string(), "a zone without one is told of none");
        let v: Value = serde_json::from_str(&point_to(out.to_string(), &["mcp__0a1b2c3d__web_search".into()])).unwrap();
        assert!(v["error"].as_str().unwrap().contains("`mcp__0a1b2c3d__web_search` instead"));
        assert!(v.get("for_the_user").is_none());
        let fine = r#"{"results":[{}]}"#.to_string();
        assert_eq!(point_to(fine.clone(), &["x".into()]), fine);
    }

    #[test]
    fn a_searxng_address_is_taken_as_typed() {
        for typed in ["http://192.168.1.9:8080", "http://192.168.1.9:8080/", "http://192.168.1.9:8080/search", "http://192.168.1.9:8080/search?q=x"] {
            assert_eq!(searxng_search(typed).unwrap(), "http://192.168.1.9:8080/search");
        }
        assert_eq!(searxng_search("https://box.ts.net/searx/").unwrap(), "https://box.ts.net/searx/search");
        assert!(searxng_search("192.168.1.9:8080").is_err());
        assert!(searxng_search("http://me:secret@box/").is_err());
    }

    #[tokio::test]
    async fn the_address_is_read_from_the_settings() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        assert_eq!(searxng_url(&db).await, None);
        for (typed, read) in [("", None), ("  ", None), (" http://box:8080 ", Some("http://box:8080"))] {
            sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('app_settings', ?1)")
                .bind(json!({ "searxngUrl": typed }).to_string()).execute(&db).await.unwrap();
            assert_eq!(searxng_url(&db).await.as_deref(), read);
        }
    }

    #[tokio::test]
    async fn the_users_searxng_is_asked_first_and_the_engines_when_it_fails() {
        let ok = r#"{"results":[{"title":"Bicycle","url":"https://cycling.org/h","content":"history"},{"title":"odd","url":"javascript:x"}]}"#;
        let (e, seen) = fake(move |_, nth| if nth == 1 { (200, "", ok.into()) } else { (200, "", r#"{"results":[],"unresponsive_engines":[["google","CAPTCHA"]]}"#.into()) }).await;
        let server = format!("{}/searxng", e.base.clone().unwrap());
        let out = e.search(BICYCLE, 8, Some(&server)).await;
        assert_eq!(out["engines_used"], json!(["searxng"]));
        assert_eq!(out["results"].as_array().unwrap().len(), 1);
        assert_eq!(*seen.lock().unwrap(), ["searxng"], "nobody else is asked");

        let out = e.search("another bicycle question", 8, Some(&server)).await;
        assert!(out["engine_failures"].to_string().contains("not answering it (google)"), "{out}");
        assert_eq!(seen.lock().unwrap().len(), 11, "the six engines and three open sources are asked after it");
    }

    /// An address put right is asked at the next search: the wrong one's minute of rest would send the words to the public engines.
    #[tokio::test]
    async fn a_corrected_searxng_address_is_asked_at_once() {
        let ok = r#"{"results":[{"title":"Bicycle","url":"https://cycling.org/h","content":"history"}]}"#;
        let (e, seen) = fake(move |engine, _| match engine { "right" => (200, "", ok.into()), "yandex" => (200, "", yandex_page()), _ => refused() }).await;
        let at = |name: &str| format!("{}/{name}", e.base.clone().unwrap());
        assert_eq!(e.search("bicycle history one", 8, Some(&at("wrong"))).await["engines_used"], json!(["yandex"]));
        assert_eq!(e.search("bicycle history two", 8, Some(&at("right"))).await["engines_used"], json!(["searxng"]));
        assert_eq!(seen.lock().unwrap().last().unwrap(), "right");
        // Taken away, then put back: the public engines, then the server again.
        assert_eq!(e.search("bicycle history three", 8, None).await["engines_used"], json!(["yandex"]));
        assert_eq!(e.search("bicycle history four", 8, Some(&at("right"))).await["engines_used"], json!(["searxng"]));
        assert!(e.snapshot(2_000_000_000, Instant::now()).get(SEARXNG).is_none(), "nothing about the user's own server is kept");
    }

    #[tokio::test]
    async fn a_searxng_that_moves_elsewhere_or_refuses_json_is_not_followed() {
        let (other, other_seen) = fake(|_, _| (200, "", r#"{"results":[]}"#.into())).await;
        let there: &'static str = Box::leak(format!("Location: {}/searxng\r\n", other.base.clone().unwrap().replace("127.0.0.1", "localhost")).into_boxed_str());
        let (e, _) = fake(move |engine, _| if engine == "searxng" { (302, there, String::new()) } else { refused() }).await;
        let server = format!("{}/searxng", e.base.clone().unwrap());
        let out = e.search(BICYCLE, 8, Some(&server)).await;
        assert!(out["engine_failures"].to_string().contains("searxng: HTTP 302"), "{out}");
        assert!(other_seen.lock().unwrap().is_empty());

        let (e, _) = fake(|_, _| (403, "", String::new())).await;
        let server = format!("{}/searxng", e.base.clone().unwrap());
        let out = e.search(BICYCLE, 8, Some(&server)).await;
        assert!(out["engine_failures"].to_string().contains("search.formats"), "{out}");
    }

    /// Agents searching at once share the engines out, and no engine is asked faster than its gap.
    #[tokio::test]
    async fn parallel_searches_are_spaced_out() {
        let (mut e, seen) = fake(|_, _| (200, "", bing_page())).await;
        e.gap = Duration::from_millis(100);
        let qs: Vec<String> = (0..9).map(|i| format!("bicycle history {i}")).collect();
        let t = Instant::now();
        // Only bing's page parses as bing's; the others read it as a changed page, so all end at bing.
        futures_util::future::join_all(qs.iter().map(|q| e.search(q, 8, None))).await;
        let asked = seen.lock().unwrap().iter().filter(|s| *s == "bing").count() as u32;
        assert!(asked >= 2 && t.elapsed() >= e.gap * (asked - 1), "{asked} in {:?}", t.elapsed());
    }

    /// A few real searches through the real engines, spaced as the app spaces them; `SEARCH_QUERIES="a|b"` for your own,
    /// `SEARCH_OPEN_ONLY=1` for what is left when every web engine refuses.
    ///   cargo test --lib smart_search::tests::live -- --ignored --nocapture
    #[tokio::test]
    #[ignore = "hits the live network"]
    async fn live() {
        let e = Engines::default();
        // As when every web engine refuses.
        if std::env::var("SEARCH_OPEN_ONLY").is_ok() {
            for w in WEB {
                e.state().engines.entry(w).or_default().rest_until = Some(Instant::now() + MAX_REST);
            }
        }
        let ask = std::env::var("SEARCH_QUERIES")
            .unwrap_or_else(|_| "history of the bicycle|how do heat pump water heaters compare with gas|best materials for a touring bicycle frame".into());
        for q in ask.split('|') {
            let t = Instant::now();
            let out = e.search(q, 5, None).await;
            println!("{q} ({:?}): {}", t.elapsed(), serde_json::to_string_pretty(&out).unwrap());
            assert!(!out["results"].as_array().unwrap().is_empty() || out.get("error").is_some());
        }
    }

    /// Saves what each engine really sends, to build fixtures from. One request an engine.
    ///   SEARCH_PROBE_DIR=/some/dir cargo test --lib smart_search::tests::probe -- --ignored
    #[tokio::test]
    #[ignore = "hits the live network"]
    async fn probe() {
        let dir = std::env::var("SEARCH_PROBE_DIR").expect("SEARCH_PROBE_DIR");
        let q = std::env::var("SEARCH_PROBE_QUERY").unwrap_or_else(|_| "history of the bicycle".into());
        for (name, url, args) in [
            ("duckduckgo", "https://html.duckduckgo.com/html/", vec![("q", q.as_str()), ("kl", "en-us")]),
            ("bing", "https://www.bing.com/search", vec![("q", &q), ("setlang", "en-us")]),
            ("brave", "https://search.brave.com/search", vec![("q", &q), ("source", "web")]),
            ("yandex", "https://yandex.com/search/", vec![("text", &q)]),
            ("ecosia", "https://www.ecosia.org/search", vec![("q", &q)]),
            ("yahoo", "https://search.yahoo.com/search", vec![("p", &q)]),
        ] {
            match client().get(url).query(&args).timeout(std::time::Duration::from_secs(15)).send().await {
                Ok(r) => {
                    let (status, retry) = (r.status(), r.headers().get("retry-after").cloned());
                    let body = r.text().await.unwrap_or_default();
                    println!("{name}: {status} retry-after={retry:?} {} bytes", body.len());
                    std::fs::write(format!("{dir}/{name}.html"), body).unwrap();
                }
                Err(e) => println!("{name}: {e}"),
            }
        }
    }
}
