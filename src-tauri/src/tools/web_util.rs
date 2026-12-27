//! Shared plumbing for the "smart" web tools (`smart_search`, `smart_fetch`,
//! `smart_crawl`).
//!
//! These tools are a from-scratch, dependency-light reimplementation of the
//! ideas in **Hound** — the keyless, host-driven web research MCP server:
//! <https://github.com/dondai1234/master-fetch>. Hound's design is the better
//! one; this is a deliberately simplified take that fits MultiZone's
//! native-dependency-avoidance stance. The single biggest divergence: Hound
//! escalates to a stealth headless browser (Patchright) to defeat Cloudflare /
//! Turnstile, whereas everything here is **HTTP-only, pure Rust**. That means we
//! cannot solve interactive bot challenges or read JS-only pages — so instead of
//! faking content we report those cases honestly (the same ethic Hound follows
//! for its own out-of-scope limits).
//!
//! This module holds the pieces the three tools share: a rotating user-agent
//! pool, small URL helpers (no `url` crate), HTML → lightweight-markdown
//! extraction that also harvests links and images, PDF text extraction, a
//! keyword relevance reranker, and `fetch_and_render` — the one function that
//! turns a URL into clean text (HTML or PDF), with HTTP status mapped to a
//! human-readable reason rather than a silent empty.

use scraper::{ElementRef, Html, Selector};
use std::sync::OnceLock;

// ── Browser-emulating HTTP client ─────────────────────────────────────────────
// One shared `wreq` client carrying a real Chrome fingerprint (JA3/JA4 TLS +
// HTTP/2 settings + header order). This is what lets the keyless engines and
// page fetches get through: `reqwest`'s rustls fingerprint is trivially
// detectable as "not a browser" and the engines answer it with an anti-bot
// challenge instead of results. wreq owns the browser-consistent header set —
// crucially the User-Agent — so callers here deliberately do NOT set User-Agent
// (an emulated TLS handshake paired with a hand-typed UA is an inconsistent,
// more-suspicious fingerprint than either alone). The rest of the app keeps
// using the plain reqwest client; only the smart web tools use this one.
//
// A phone has no BoringSSL (wreq), so there it is reqwest with a browser's
// User-Agent: some keyless engines will refuse it, the API-key ones won't.
#[cfg(mobile)]
use reqwest as wreq;

static SMART_CLIENT: OnceLock<wreq::Client> = OnceLock::new();

pub fn client() -> &'static wreq::Client {
    SMART_CLIENT.get_or_init(|| {
        let builder = wreq::Client::builder();
        #[cfg(desktop)]
        let builder = builder.emulation(wreq_util::Emulation::Chrome137);
        #[cfg(mobile)]
        let builder = builder.user_agent(
            "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/137.0 Mobile Safari/537.36",
        );
        builder
            // wreq, unlike reqwest, does NOT follow redirects by default. A bare
            // `https://site/` answering 301 → `https://site/en-US/` would surface
            // as an error otherwise; follow up to 10 hops like a browser does.
            .redirect(wreq::redirect::Policy::limited(10))
            .build()
            .expect("build wreq browser-emulation client")
    })
}

// ── URL helpers (no `url` crate — keep the dependency tree lean) ───────────────

/// Lowercased host of an absolute URL, userinfo and port stripped.
/// `https://user@Docs.Example.com:8443/x` → `docs.example.com`.
pub fn host_of(url: &str) -> Option<String> {
    let after = url.split("://").nth(1)?;
    let authority = after.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let host = hostport.split(':').next().unwrap_or(hostport);
    if host.is_empty() {
        None
    } else {
        Some(host.to_lowercase())
    }
}

/// Registrable-domain approximation: the last two labels of a host, or the
/// last three under common two-level public suffixes (`.co.uk`, `.co.nz`,
/// `.com.au`, `.github.io`, etc.) so a same-site crawl on `bbc.co.uk` does not
/// wander onto `amazon.co.uk`.
fn registrable(host: &str) -> String {
    const TWO_LEVEL: &[&str] = &[
        "co.uk", "org.uk", "ac.uk", "gov.uk",
        "co.nz", "org.nz", "govt.nz",
        "com.au", "org.au", "gov.au",
        "co.jp", "or.jp", "ne.jp",
        "com.br", "co.za", "co.in", "com.cn", "com.tw", "com.hk", "com.sg", "co.kr",
        "github.io", "gitlab.io", "pages.dev", "vercel.app", "netlify.app", "readthedocs.io",
    ];
    let labels: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
    let n = labels.len();
    if n <= 2 {
        return host.to_string();
    }
    let tail2 = labels[n - 2..].join(".");
    if n >= 3 && TWO_LEVEL.contains(&tail2.as_str()) {
        labels[n - 3..].join(".")
    } else {
        tail2
    }
}

/// True when `candidate` belongs to the same site as `seed_host`.
/// With `include_subdomains`, `docs.example.com` counts as same-site as
/// `example.com`; without it, only an exact host match does.
pub fn same_site(seed_host: &str, candidate: &str, include_subdomains: bool) -> bool {
    if include_subdomains {
        registrable(seed_host) == registrable(candidate)
    } else {
        seed_host == candidate
    }
}

/// True for an absolute http(s) link. The scheme is case-insensitive, so
/// "HTTP://Example.com" counts.
pub fn is_http_link(s: &str) -> bool {
    let lower = s.get(..8).unwrap_or(s).to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Drop a `#fragment` so `page` and `page#section` are treated as one URL.
pub fn strip_fragment(url: &str) -> String {
    url.split('#').next().unwrap_or(url).to_string()
}

/// One key per page: no fragment, scheme and host lowercased, and `/dir/`,
/// `/dir/index.html` (`.htm`) and `/dir` the same (sweep 34).
pub fn page_key(url: &str) -> String {
    let url = lower_origin(&strip_fragment(url));
    let url = ["index.html", "index.htm"].iter().find_map(|i| url.strip_suffix(i).filter(|u| u.ends_with('/'))).unwrap_or(&url);
    url.trim_end_matches('/').to_string()
}

/// Resolve a possibly-relative href against the page URL. Handles the common
/// forms (absolute, protocol-relative, root-relative, path-relative) without an
/// external URL parser. Returns an empty string for non-navigable schemes
/// (`javascript:`, `mailto:`, `tel:`, `data:`) so callers can drop them.
pub fn resolve_url(base: &str, href: &str) -> String {
    let abs = resolve_raw(base, href);
    if abs.is_empty() {
        abs
    } else {
        remove_dot_segments(&lower_origin(&abs))
    }
}

/// The scheme and host lowercased, as they compare: `HTTP://Example.com/A` → `http://example.com/A`.
pub fn lower_origin(url: &str) -> String {
    let Some(i) = url.find("://") else { return url.to_string() };
    let end = url[i + 3..].find(['/', '?', '#']).map_or(url.len(), |j| i + 3 + j);
    format!("{}{}", url[..end].to_ascii_lowercase(), &url[end..])
}

/// `a/./b/../c` → `a/c` in the path, as a browser resolves it (RFC 3986 5.2.4).
fn remove_dot_segments(url: &str) -> String {
    let Some(i) = url.find("://") else { return url.to_string() };
    let Some(ps) = url[i + 3..].find('/').map(|j| i + 3 + j) else { return url.to_string() };
    let pe = url[ps..].find(['?', '#']).map_or(url.len(), |k| ps + k);
    let segs: Vec<&str> = url[ps + 1..pe].split('/').collect();
    if !segs.iter().any(|s| *s == "." || *s == "..") {
        return url.to_string();
    }
    let mut out: Vec<&str> = Vec::new();
    for (k, s) in segs.iter().enumerate() {
        let last = k + 1 == segs.len();
        match *s {
            "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
        // `a/..` and `a/.` end on a folder.
        if last && (*s == "." || *s == "..") {
            out.push("");
        }
    }
    format!("{}/{}{}", &url[..ps], out.join("/"), &url[pe..])
}

fn resolve_raw(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.is_empty() {
        return String::new();
    }
    if is_http_link(href) {
        return href.to_string();
    }
    // Any other scheme (`mailto:`, `whatsapp:`): a colon before the path begins.
    if href.starts_with('#') || href.split(['/', '?', '#']).next().is_some_and(|s| s.contains(':')) {
        return String::new();
    }
    if let Some(rest) = href.strip_prefix("//") {
        let scheme = base.split(':').next().unwrap_or("https");
        return format!("{scheme}://{rest}");
    }
    // origin = scheme://host (up to the third '/')
    let origin_end = base
        .char_indices()
        .filter(|(_, c)| *c == '/')
        .nth(2)
        .map(|(i, _)| i)
        .unwrap_or(base.len());
    let origin = &base[..origin_end];
    if href.starts_with('/') {
        return format!("{origin}{href}");
    }
    // path-relative: drop the base's last segment (and any query) first
    let base_path = base.split(['?', '#']).next().unwrap_or(base);
    if href.starts_with('?') {
        return format!("{base_path}{href}");
    }
    let path_base = base_path.rsplit_once('/').map(|(a, _)| a).filter(|a| a.len() >= origin.len()).unwrap_or(origin);
    format!("{path_base}/{href}")
}

/// Minimal percent-decoder for the subset search engines actually emit in their
/// redirect links (`%3A`, `%2F`, `+` → space).
/// Bytes are gathered and read as UTF-8, so `%C3%A9` (and a literal "é") stay "é".
pub fn percent_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ── Relevance scoring ─────────────────────────────────────────────────────────

/// Words too common to say what a passage is about: left in, "the" and "what"
/// outscore the words that matter, and the longest paragraph wins.
const STOPWORDS: &[&str] = &[
    "the", "and", "for", "are", "was", "were", "with", "that", "this", "from", "what", "which", "who", "whom",
    "when", "where", "why", "how", "did", "does", "has", "have", "had", "its", "his", "her", "their", "our",
    "you", "your", "not", "but", "can", "into", "about", "than", "then", "there", "these", "those", "been",
    "being", "will", "would", "should", "could", "also", "any", "all", "out", "use", "using",
];

/// Split a query into lowercased alphanumeric terms of length ≥ 3, common words dropped.
pub fn query_terms(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 3 && !STOPWORDS.contains(t))
        .map(|t| t.to_string())
        .collect()
}

/// Cut a long paragraph into passages of a few sentences, so one fact in a
/// long paragraph can be kept without the rest of it.
fn passages(text: &str, target: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_chars = 0usize;
    let mut rest = text;
    while !rest.is_empty() {
        // A sentence ends at ". ", "! " or "? " before a capital or a digit.
        let end = rest
            .char_indices()
            .find(|&(i, c)| {
                matches!(c, '.' | '!' | '?')
                    && rest[i + 1..].starts_with(' ')
                    && rest[i + 2..].chars().next().is_some_and(|n| n.is_uppercase() || n.is_ascii_digit())
            })
            .map(|(i, _)| i + 1)
            .unwrap_or(rest.len());
        let sentence = rest[..end].trim();
        let sent_chars = sentence.chars().count();
        if !cur.is_empty() && cur_chars + sent_chars + 1 > target {
            out.push(std::mem::take(&mut cur));
            cur_chars = 0;
        }
        if !cur.is_empty() {
            cur.push(' ');
            cur_chars += 1;
        }
        cur.push_str(sentence);
        cur_chars += sent_chars;
        rest = rest[end..].trim_start();
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Rank a page's passages against the query's terms. A term counts by how
/// rare it is on the page (IDF): on a page about the Webb telescope, "webb" is
/// in every passage and says nothing, while "launch" or "mirror" picks out the
/// few that answer. Ties go to density, so a short passage naming the thing
/// beats a long one repeating one word. A heading holds no facts, so it scores
/// nothing and is kept only if there is room to spare.
///
/// `wants_number`: the query asks when, how many or how big (see `asks_number`).
fn passage_scores(pieces: &[String], terms: &[String], wants_number: bool) -> Vec<f64> {
    let lower: Vec<String> = pieces.iter().map(|p| p.to_lowercase()).collect();
    let mut uniq: Vec<&String> = terms.iter().collect();
    uniq.sort();
    uniq.dedup();
    let n = pieces.len() as f64;
    let idf: Vec<f64> = uniq
        .iter()
        .map(|t| {
            let df = lower.iter().filter(|p| p.contains(t.as_str())).count() as f64;
            (n / (1.0 + df)).ln().max(0.1)
        })
        .collect();
    lower
        .iter()
        .zip(pieces)
        .map(|(l, p)| {
            if p.starts_with('#') {
                return 0.0;
            }
            let weight: f64 = uniq.iter().zip(&idf).filter(|(t, _)| l.contains(t.as_str())).map(|(_, w)| w).sum();
            let hits = score_text(l, terms) as f64;
            // A question after a date or a size is answered by a passage with a number in it.
            let number = if wants_number && p.chars().any(|c| c.is_ascii_digit()) { 1.0 } else { 0.0 };
            weight + number + 0.01 * hits * 100.0 / (p.len() as f64 + 100.0)
        })
        .collect()
}

/// Count how many query terms (with multiplicity) appear in `text`.
pub fn score_text(text: &str, terms: &[String]) -> i64 {
    if terms.is_empty() {
        return 0;
    }
    let lower = text.to_lowercase();
    terms.iter().map(|t| lower.matches(t.as_str()).count() as i64).sum()
}

/// Whether a query asks for a date, a count or a measure.
fn asks_number(query: &str) -> bool {
    const CUES: &[&str] = &[
        "when", "year", "date", "how many", "how much", "how big", "how long", "how far", "how old", "size",
        "diameter", "length", "width", "height", "weight", "mass", "cost", "price", "number", "population",
    ];
    let q = format!(" {} ", query.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " "));
    CUES.iter().any(|c| q.contains(&format!(" {c} ")))
}

// ── Page extraction ───────────────────────────────────────────────────────────

#[derive(Clone)]
pub struct Link {
    pub url: String,
    pub anchor: String,
}

/// What a page with no readable text renders as.
pub const NO_TEXT: &str = "(no readable text extracted — the page likely renders its content with JavaScript, which this HTTP-only reader cannot execute)";

pub struct RenderedPage {
    pub title: String,
    pub content: String,
    pub truncated: bool,
    /// "html" | "pdf" | "text" | "json"
    pub kind: &'static str,
    /// ISO date (`YYYY-MM-DD`) when the page declares a publication date in meta/time tags.
    pub published: Option<String>,
    /// Same-document absolute links with anchor text (HTML only).
    pub links: Vec<Link>,
    pub images: Vec<String>,
    /// Where the redirects ended (the URL asked for when there were none).
    pub final_url: String,
}

#[derive(Clone)]
struct Para {
    text: String,
    rendered: String,
}

/// Fetch a URL over HTTP and render it to clean text. Routes HTML → markdown and
/// PDF → extracted text; anything else is refused. On a non-success status the
/// error string explains *why* (blocked, auth-required, not-found, rate-limited)
/// rather than returning blank — we have no headless browser to solve an
/// interactive challenge, so the honest report is the useful output.
///
/// `want_links` controls whether same-document links are harvested (crawl needs
/// them; fetch does not). Parsing uses `scraper`, whose types are not `Send`, so
/// all parsing happens in the synchronous `render_html` after the last `.await`
/// — nothing non-`Send` is ever held across an await point.
/// True when a host is localhost, a private/link-local/ULA IP, or `.local` —
/// addresses where reading structured API responses (JSON/Markdown/CSV/YAML)
/// belongs to `http_request` (which prompts the user per call), not `smart_fetch`.
pub(crate) fn is_local_or_private_host(host: &str) -> bool {
    let h = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if h.is_empty() || h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                let [a, b, ..] = v4.octets();
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || (a == 100 && (64..=127).contains(&b))
            }
            std::net::IpAddr::V6(v6) => {
                if let Some(v4) = v6.to_ipv4_mapped() {
                    return is_local_or_private_host(&v4.to_string());
                }
                let seg0 = v6.segments()[0];
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (seg0 & 0xfe00) == 0xfc00 // fc00::/7 ULA
                    || (seg0 & 0xffc0) == 0xfe80 // fe80::/10 link-local
            }
        };
    }
    false
}

fn is_local_or_private_url(url: &str) -> bool {
    host_of(url).is_some_and(|h| is_local_or_private_host(&h))
}

pub async fn fetch_and_render(
    url: &str,
    query: Option<&str>,
    max_chars: usize,
    include_images: bool,
    want_links: bool,
) -> Result<RenderedPage, String> {
    fetch_and_render_with_policy(url, query, max_chars, include_images, want_links, false).await
}

async fn fetch_and_render_with_policy(
    url: &str,
    query: Option<&str>,
    max_chars: usize,
    include_images: bool,
    want_links: bool,
    allow_local_structured: bool,
) -> Result<RenderedPage, String> {
    // No User-Agent / Accept overrides: the emulated client supplies a
    // browser-consistent header set (see `client()`).
    let mut resp = client()
        .get(url)
        .timeout(std::time::Duration::from_secs(FETCH_SECS))
        .send()
        .await
        .map_err(|e| net_err(&e, "request failed"))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(explain_status(status.as_u16()));
    }
    // Relative links resolve against where the redirects ended, not the URL asked for.
    let final_url = resp.url().to_string();

    let content_type = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();
    let looks_pdf = content_type.contains("pdf")
        || (content_type.contains("octet-stream") && url.to_lowercase().ends_with(".pdf"));

    if looks_pdf {
        let (bytes, cut) = read_capped(&mut resp, MAX_PDF_BYTES).await?;
        if cut {
            return Err(format!("PDF too large to read here (over {} MB)", MAX_PDF_BYTES >> 20));
        }
        // pdf_extract is CPU-bound and blocking — keep it off the async runtime.
        let text = tokio::task::spawn_blocking(move || pdf_text(&bytes)).await.map_err(|e| format!("pdf task failed: {e}"))??;
        let text = collapse_blank_lines(&text);
        if text.trim().is_empty() {
            return Err("PDF contained no extractable text (it may be a scanned image — OCR is not applied here)".into());
        }
        let (content, truncated) = trim_or_rerank(&text, query, max_chars);
        return Ok(RenderedPage {
            title: String::new(),
            content,
            truncated,
            kind: "pdf",
            published: None,
            links: Vec::new(),
            images: Vec::new(),
            final_url,
        });
    }

    let is_json = content_type.contains("json");
    let is_plain = content_type.contains("text/plain");
    let is_structured_text = content_type.contains("text/markdown")
        || content_type.contains("text/csv")
        || content_type.contains("text/yaml")
        || content_type.contains("text/tab-separated-values");
    let is_new_type = is_json || is_structured_text;
    let is_texty = content_type.is_empty()
        || content_type.contains("html")
        || content_type.contains("xml")
        || is_plain
        || is_new_type;
    if !is_texty {
        return Err(format!(
            "unsupported content-type '{content_type}' — smart_fetch reads HTML, JSON, Markdown, plain text, and PDF"
        ));
    }
    if is_new_type
        && !allow_local_structured
        && (is_local_or_private_url(url) || is_local_or_private_url(&final_url))
    {
        return Err(format!(
            "refused '{content_type}' from a local or private network address — use `http_request` instead, which asks the user before calling local/network APIs"
        ));
    }

    // A page past the cap is read up to it: what a reader needs is near the top,
    // and the whole of a 60 MB page would be parsed into memory otherwise.
    let (bytes, cut) = read_capped(&mut resp, MAX_PAGE_BYTES).await?;
    let body = decode_text(&bytes, &content_type);
    if looks_binary(&body) {
        return Err(format!("the page is binary data, not text (served as '{content_type}')"));
    }

    // Plain text, JSON, Markdown, CSV, YAML (not HTML markup): trim or rerank by query.
    if (is_plain || is_new_type) && !body.trim_start().starts_with('<') {
        let (content, truncated) = trim_or_rerank(&body, query, max_chars);
        return Ok(RenderedPage {
            title: String::new(),
            content,
            truncated: truncated || cut,
            kind: if is_json { "json" } else { "text" },
            published: None,
            links: Vec::new(),
            images: Vec::new(),
            final_url,
        });
    }

    // Reading a page is work of its own, off the async runtime; its time limit is `PARSE_LIMIT`.
    let query = query.map(String::from);
    let mut page = tokio::task::spawn_blocking(move || render_html(&body, &final_url, query.as_deref(), max_chars, include_images, want_links))
        .await
        .map_err(|e| format!("reading the page failed: {e}"))?;
    page.truncated |= cut;
    Ok(page)
}

/// How long one page may take, to its last byte.
const FETCH_SECS: u64 = 20;
/// Bytes read from an HTML or text page at most; the rest is left unread.
const MAX_PAGE_BYTES: usize = 8 << 20;
/// A PDF is read whole or not at all.
const MAX_PDF_BYTES: usize = 32 << 20;

fn net_err(e: &wreq::Error, what: &str) -> String {
    if e.is_timeout() {
        format!("timed out after {FETCH_SECS} s: the site didn't answer, or didn't finish the page, in time")
    } else {
        format!("{what}: {e}")
    }
}

/// The body up to `cap` bytes, and whether there was more.
async fn read_capped(resp: &mut wreq::Response, cap: usize) -> Result<(Vec<u8>, bool), String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| net_err(&e, "read failed"))? {
        let room = cap - buf.len();
        if chunk.len() > room {
            buf.extend_from_slice(&chunk[..room]);
            return Ok((buf, true));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok((buf, false))
}

/// [`read_capped`] for the app's plain client: what comes after `cap` is never read.
pub async fn read_up_to(resp: &mut reqwest::Response, cap: usize) -> reqwest::Result<(Vec<u8>, bool)> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        let room = cap - buf.len();
        if chunk.len() > room {
            buf.extend_from_slice(&chunk[..room]);
            return Ok((buf, true));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok((buf, false))
}

/// Text in the charset the header names, else the one a `<meta>` names near the
/// top (old pages declare it only there), else UTF-8; a byte-order mark wins.
fn decode_text(bytes: &[u8], content_type: &str) -> String {
    let label = charset_param(content_type).or_else(|| meta_charset(&bytes[..bytes.len().min(4096)]));
    let enc = label
        .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    enc.decode(bytes).0.into_owned()
}

fn charset_param(s: &str) -> Option<String> {
    let at = s.find("charset=")? + "charset=".len();
    let v: String = s[at..]
        .trim_start_matches(['"', '\''])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || "-_.:".contains(*c))
        .collect();
    (!v.is_empty()).then_some(v)
}

/// `<meta charset="x">` or `<meta http-equiv="Content-Type" content="…; charset=x">`.
fn meta_charset(head: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    head.match_indices("<meta").find_map(|(i, _)| {
        let tag = &head[i..head[i..].find('>').map_or(head.len(), |j| i + j)];
        charset_param(&tag.replace(' ', ""))
    })
}

/// Bytes that decoded to text no one wrote: NULs, control characters or
/// replacement characters in more than a tenth of the first 4,000.
fn looks_binary(text: &str) -> bool {
    let sample: Vec<char> = text.chars().take(4000).collect();
    let odd = sample
        .iter()
        .filter(|&&c| c == '\u{FFFD}' || (c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}')))
        .count();
    !sample.is_empty() && odd * 10 > sample.len()
}

/// Map an HTTP status to an honest, actionable reason.
fn explain_status(code: u16) -> String {
    match code {
        401 | 403 => format!(
            "HTTP {code} — the page refused the request (login required, or an anti-bot block). \
             There is no headless browser here to solve an interactive challenge, so this page \
             cannot be read automatically."
        ),
        404 | 410 => format!("HTTP {code} — page not found."),
        429 => "HTTP 429 — the site is rate-limiting this IP. Wait before retrying; do not hammer it.".into(),
        500..=599 => format!("HTTP {code} — the site's server errored (their side, not ours)."),
        other => format!("HTTP {other}."),
    }
}

/// How long reading one page's HTML may take. Tags nested thousands deep cost their depth again for every one more.
const PARSE_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// The page, as far as it could be parsed by `until`, and whether that is not all of it.
fn parse_until(html: &str, until: std::time::Instant) -> (Html, bool) {
    use html5ever::tendril::TendrilSink;
    let mut parser = html5ever::driver::parse_document(Html::new_document(), Default::default());
    let mut rest = html;
    while !rest.is_empty() && std::time::Instant::now() < until {
        let mut at = rest.len().min(4096);
        while !rest.is_char_boundary(at) {
            at += 1;
        }
        parser.process(rest[..at].into());
        rest = &rest[at..];
    }
    (parser.finish(), !rest.is_empty())
}

const ODD_PDF: &str = "could not read this PDF: its parts lead back to each other or go too deep";

/// A PDF's text. `pdf_extract` follows whatever a file says, without end, and a stack that runs out takes the whole app
/// with it: a file that goes round in circles or absurdly deep is refused first.
/// shortcut: what is packed inside a compressed part is not measured, only given a big stack; read PDFs in a process of their own if that is not enough.
fn pdf_read<T: Send>(bytes: &[u8], get: impl FnOnce(&pdf_extract::Document) -> Result<T, String> + Send) -> Result<T, String> {
    let (mut deep, mut deepest) = (0i64, 0);
    for b in bytes {
        match b {
            b'[' | b'<' => deep += 1,
            b']' | b'>' => deep = (deep - 1).max(0),
            _ => {}
        }
        deepest = deepest.max(deep);
    }
    if deepest > 5_000 {
        return Err(ODD_PDF.into());
    }
    let read = || {
        let failed = |e: &dyn std::fmt::Display| format!("could not parse PDF: {e}");
        let mut doc = pdf_extract::Document::load_mem(bytes).map_err(|e| failed(&e))?;
        if doc.is_encrypted() {
            doc.decrypt("").map_err(|e| failed(&e))?;
        }
        if !pdf_ends(&doc) {
            return Err(ODD_PDF.into());
        }
        get(&doc)
    };
    std::thread::scope(|s| {
        let reader = std::thread::Builder::new().stack_size(128 << 20).spawn_scoped(s, read).map_err(|e| format!("could not read the PDF: {e}"))?;
        reader.join().unwrap_or_else(|_| Err("could not parse PDF: it is damaged".into()))
    })
}

pub(crate) fn pdf_text(bytes: &[u8]) -> Result<String, String> {
    pdf_read(bytes, |doc| {
        let mut text = String::new();
        pdf_extract::output_doc(doc, &mut pdf_extract::PlainTextOutput::new(&mut text)).map_err(|e| format!("could not parse PDF: {e}"))?;
        Ok(text)
    })
}

/// The text of each page, up to the first that can't be read.
pub(crate) fn pdf_pages(bytes: &[u8]) -> Result<Vec<String>, String> {
    pdf_read(bytes, |doc| {
        let page = |n| {
            let mut text = String::new();
            pdf_extract::output_doc_page(doc, &mut pdf_extract::PlainTextOutput::new(&mut text), n).ok().map(|()| text)
        };
        Ok((1..).map_while(page).collect())
    })
}

/// Does drawing its pages come to an end, and soon: each part may draw others, and a page asks the folders above it.
fn pdf_ends(doc: &pdf_extract::Document) -> bool {
    use pdf_extract::{content::Content, Dictionary, Document, Object, ObjectId};
    use std::collections::HashMap;
    const MOST: u64 = 200_000;
    fn dict<'a>(doc: &'a Document, of: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
        doc.dereference(of.get(key).ok()?).ok()?.1.as_dict().ok()
    }
    /// How many parts are drawn in all; `None` for too many or a circle. A part without resources uses those of what draws it.
    fn drawn(doc: &Document, content: &[u8], resources: &Dictionary, depth: usize, seen: &mut HashMap<(ObjectId, usize), Option<u64>>) -> Option<u64> {
        let mut all = 1;
        // What doesn't decode is not drawn either.
        for op in Content::decode(content).map(|c| c.operations).unwrap_or_default().iter().filter(|o| o.operator == "Do") {
            let name = op.operands.first().and_then(|n| n.as_name().ok()).unwrap_or_default();
            let Some(Ok(id)) = dict(doc, resources, b"XObject").and_then(|x| x.get(name).ok()).map(Object::as_reference) else { continue };
            let Ok(part) = doc.get_object(id).and_then(Object::as_stream) else { continue };
            let resources = dict(doc, &part.dict, b"Resources").unwrap_or(resources);
            let key = (id, std::ptr::from_ref(resources) as usize);
            let n = match seen.get(&key) {
                Some(n) => (*n)?,
                None if depth > 50 => return None,
                None => {
                    seen.insert(key, None);
                    let n = drawn(doc, &part.decompressed_content().unwrap_or_else(|_| part.content.clone()), resources, depth + 1, seen)?;
                    seen.insert(key, Some(n));
                    n
                }
            };
            all += n;
            if all > MOST {
                return None;
            }
        }
        Some(all)
    }
    let (none, mut seen, mut all) = (Dictionary::new(), HashMap::new(), 0);
    doc.get_pages().into_values().all(|page| {
        let Ok(page_dict) = doc.get_object(page).and_then(Object::as_dict) else { return true };
        let up: Vec<&Dictionary> = std::iter::successors(Some(page_dict), |d| dict(doc, d, b"Parent")).take(100).collect();
        let resources = up.iter().find_map(|d| dict(doc, d, b"Resources")).unwrap_or(&none);
        // A thousand a page is nothing odd, however many pages there are.
        all += drawn(doc, &doc.get_page_content(page).unwrap_or_default(), resources, 0, &mut seen).map_or(MOST, |n| n.saturating_sub(1_000));
        up.len() < 100 && all < MOST
    })
}

/// Fewer bytes than this in a page's paragraphs and lists, and its text is looked for elsewhere.
const BARE_PAGE: usize = 100;

/// Parse HTML into markdown, harvesting links and images. Fully synchronous so
/// no `scraper` (non-`Send`) value is ever held across an await.
fn render_html(
    html: &str,
    base_url: &str,
    query: Option<&str>,
    max_chars: usize,
    include_images: bool,
    want_links: bool,
) -> RenderedPage {
    let (doc, mut truncated) = parse_until(html, std::time::Instant::now() + PARSE_LIMIT);
    let until = std::time::Instant::now() + PARSE_LIMIT;

    let title = Selector::parse("title")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .map(|t| collapse_ws(&t.text().collect::<String>()))
        .unwrap_or_default();
    let published = extract_published(&doc);

    // Prefer a semantic content root so site chrome is skipped, but only use
    // `<main>` when it holds meaningful text and `<article>` when there is a
    // single article (multi-article pages like blogs/forums/listings would
    // otherwise lose every article after the first).
    let has_text = |el: &ElementRef| el.text().map(str::trim).map(|s| s.chars().count()).sum::<usize>() >= BARE_PAGE;
    let main_root = Selector::parse("main").ok().and_then(|sel| doc.select(&sel).find(has_text));
    let single_article = Selector::parse("article").ok().and_then(|sel| {
        let mut iter = doc.select(&sel);
        let first = iter.next()?;
        if iter.next().is_none() && has_text(&first) { Some(first) } else { None }
    });
    let body_root = Selector::parse("body").ok().and_then(|sel| doc.select(&sel).next());
    let root = main_root.or(single_article).or(body_root).unwrap_or_else(|| doc.root_element());

    let mut paragraphs: Vec<Para> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    collect_blocks(&root, &mut paragraphs, &mut seen, &mut truncated, until);

    // A page laid out in plain `<div>`s has (nearly) all its text outside those blocks.
    if paragraphs.iter().map(|p| p.text.chars().count()).sum::<usize>() < BARE_PAGE {
        let mut text = String::new();
        for node in root.descendants().take_while(|_| std::time::Instant::now() < until) {
            if let Some(t) = node.value().as_text().filter(|t| !t.trim().is_empty() && !node.parent().and_then(ElementRef::wrap).is_some_and(|p| is_in_chrome(&p))) {
                text.push_str(t);
                text.push(' ');
            }
        }
        let text = collapse_ws(&text);
        // Shorter, it is a page's "Loading…".
        if text.chars().count() >= 4 * BARE_PAGE {
            paragraphs = vec![Para { rendered: text.clone(), text }];
        }
    }

    // With a query, keep the passages most relevant to it, then show them in
    // the page's own order so they still read as the page. Without one, the
    // page's opening up to the cap. Character-counted so CJK/Arabic get the
    // same budget as English.
    let terms = query.map(query_terms).unwrap_or_default();
    let mut content = String::new();
    if terms.is_empty() {
        let mut used = 0usize;
        for p in &paragraphs {
            let plen = p.rendered.chars().count();
            let sep = if content.is_empty() { 0 } else { 2 };
            if used + sep + plen > max_chars {
                truncated = true;
                break;
            }
            if !content.is_empty() {
                content.push_str("\n\n");
                used += 2;
            }
            content.push_str(&p.rendered);
            used += plen;
        }
    } else {
        let target = (max_chars / 4).max(200);
        let pieces: Vec<String> = paragraphs
            .iter()
            .flat_map(|p| {
                if p.rendered.chars().count() > target && p.rendered == p.text {
                    passages(&p.text, target)
                } else {
                    vec![p.rendered.clone()]
                }
            })
            .collect();
        let mut ranked: Vec<(usize, f64)> = passage_scores(&pieces, &terms, query.is_some_and(asks_number)).into_iter().enumerate().collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut kept: Vec<usize> = Vec::new();
        let mut used = 0usize;
        for (i, _) in ranked {
            let plen = pieces[i].chars().count();
            if used + plen + 2 > max_chars {
                truncated = true;
                continue; // a smaller passage further down may still fit
            }
            used += plen + 2;
            kept.push(i);
        }
        kept.sort_unstable();
        content = kept.iter().map(|&i| pieces[i].as_str()).collect::<Vec<_>>().join("\n\n");
    }
    if content.is_empty() {
        // Not even one passage fits: the start of the first.
        content = match paragraphs.first() {
            Some(p) if truncated => trim_to(&p.rendered, max_chars).0,
            _ => NO_TEXT.to_string(),
        };
    }

    let base = Selector::parse("base[href]")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .map(|b| resolve_url(base_url, b.value().attr("href").unwrap_or("")))
        .filter(|b| is_http_link(b));
    let page_url = base_url;
    let base_url = base.as_deref().unwrap_or(base_url);
    let links = if want_links {
        collect_links(&doc, base_url)
    } else {
        Vec::new()
    };
    let images = if include_images {
        collect_images(&doc, base_url)
    } else {
        Vec::new()
    };

    RenderedPage {
        title,
        content,
        truncated,
        kind: "html",
        published,
        links,
        images,
        final_url: page_url.to_string(),
    }
}

/// Walk `root` iteratively in document order (no recursion, O(N) time), emitting
/// each leaf block once and flushing any loose inline text inside a container
/// block (`<li>`, `<blockquote>`)—including text wrapped in `<div>`/`<span>`/etc.—
/// before, between, and after nested block children.
fn collect_blocks(
    root: &ElementRef,
    paragraphs: &mut Vec<Para>,
    seen: &mut std::collections::HashSet<String>,
    truncated: &mut bool,
    until: std::time::Instant,
) {
    struct ContainerFrame {
        tag: &'static str,
        buf: String,
        used_prefix: bool,
    }
    enum Step<N> {
        Enter(N),
        ExitContainer,
        SpaceAfter,
    }

    let cell_sel = Selector::parse("th, td").expect("valid selector");
    let push_para = |paragraphs: &mut Vec<Para>, seen: &mut std::collections::HashSet<String>, tag: &str, text: String| {
        if text.chars().count() < 2 {
            return;
        }
        if !seen.insert(text.clone()) {
            return;
        }
        let rendered = render_block(tag, &text);
        paragraphs.push(Para { text, rendered });
    };
    let flush_frame = |frame: &mut ContainerFrame, paragraphs: &mut Vec<Para>, seen: &mut std::collections::HashSet<String>| {
        let text = collapse_ws(&frame.buf);
        frame.buf.clear();
        if text.chars().count() >= 2 {
            let emit_tag = if !frame.used_prefix {
                frame.used_prefix = true;
                frame.tag
            } else {
                "p"
            };
            push_para(paragraphs, seen, emit_tag, text);
        }
    };
    let is_space_wrapper = |name: &str| {
        matches!(
            name,
            "div" | "section" | "article" | "aside" | "figure" | "figcaption" | "details" | "summary" | "address" | "br" | "hr"
        )
    };

    let mut containers: Vec<ContainerFrame> = Vec::new();
    let mut stack = vec![Step::Enter(**root)];
    let mut visited: usize = 0;

    while let Some(step) = stack.pop() {
        visited += 1;
        if visited & 255 == 0 && std::time::Instant::now() > until {
            *truncated = true;
            break;
        }
        match step {
            Step::ExitContainer => {
                if let Some(mut frame) = containers.pop() {
                    flush_frame(&mut frame, paragraphs, seen);
                }
            }
            Step::SpaceAfter => {
                if let Some(frame) = containers.last_mut() {
                    if !frame.buf.is_empty() && !frame.buf.ends_with(char::is_whitespace) {
                        frame.buf.push(' ');
                    }
                }
            }
            Step::Enter(node) => {
                if let Some(t) = node.value().as_text() {
                    if let Some(frame) = containers.last_mut() {
                        frame.buf.push_str(t);
                    }
                    continue;
                }
                let Some(el) = ElementRef::wrap(node) else { continue };
                let tag = el.value().name();
                if is_chrome_tag(tag) {
                    continue;
                }
                match tag {
                    "tr" => {
                        if let Some(frame) = containers.last_mut() {
                            flush_frame(frame, paragraphs, seen);
                        }
                        let text = el
                            .select(&cell_sel)
                            .map(|c| collapse_ws(&c.text().collect::<String>()))
                            .filter(|c| !c.is_empty())
                            .collect::<Vec<_>>()
                            .join(" | ");
                        push_para(paragraphs, seen, tag, text);
                    }
                    "dd" => {
                        if let Some(frame) = containers.last_mut() {
                            flush_frame(frame, paragraphs, seen);
                        }
                        let def = collapse_ws(&el.text().collect::<String>());
                        let term = el
                            .prev_siblings()
                            .filter_map(ElementRef::wrap)
                            .find(|s| s.value().name() == "dt")
                            .map(|t| collapse_ws(&t.text().collect::<String>()));
                        let text = match term {
                            Some(t) if !t.is_empty() => format!("{t} | {def}"),
                            _ => def,
                        };
                        push_para(paragraphs, seen, tag, text);
                    }
                    "pre" => {
                        if let Some(frame) = containers.last_mut() {
                            flush_frame(frame, paragraphs, seen);
                        }
                        let text = el.text().collect::<String>().trim_matches(['\r', '\n']).trim_end().to_string();
                        push_para(paragraphs, seen, tag, text);
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" => {
                        if let Some(frame) = containers.last_mut() {
                            flush_frame(frame, paragraphs, seen);
                        }
                        let text = collapse_ws(&el.text().collect::<String>());
                        push_para(paragraphs, seen, tag, text);
                    }
                    "li" | "blockquote" => {
                        if let Some(frame) = containers.last_mut() {
                            flush_frame(frame, paragraphs, seen);
                        }
                        containers.push(ContainerFrame {
                            tag: if tag == "li" { "li" } else { "blockquote" },
                            buf: String::new(),
                            used_prefix: false,
                        });
                        stack.push(Step::ExitContainer);
                        let start = stack.len();
                        for child in el.children() {
                            stack.push(Step::Enter(child));
                        }
                        stack[start..].reverse();
                    }
                    "ul" | "ol" | "table" | "dl" => {
                        if let Some(frame) = containers.last_mut() {
                            flush_frame(frame, paragraphs, seen);
                        }
                        let start = stack.len();
                        for child in el.children() {
                            stack.push(Step::Enter(child));
                        }
                        stack[start..].reverse();
                    }
                    _ => {
                        if is_space_wrapper(tag) {
                            if let Some(frame) = containers.last_mut() {
                                if !frame.buf.is_empty() && !frame.buf.ends_with(char::is_whitespace) {
                                    frame.buf.push(' ');
                                }
                            }
                            if matches!(tag, "br" | "hr") {
                                continue;
                            }
                            if !containers.is_empty() {
                                stack.push(Step::SpaceAfter);
                            }
                        }
                        let start = stack.len();
                        for child in el.children() {
                            stack.push(Step::Enter(child));
                        }
                        stack[start..].reverse();
                    }
                }
            }
        }
    }
    // If we stopped early due to the time budget, flush any open containers cleanly.
    while let Some(mut frame) = containers.pop() {
        flush_frame(&mut frame, paragraphs, seen);
    }
}

/// Extract an ISO `YYYY-MM-DD` publication date only from explicit publication-date
/// signals: standard `<meta>` tags, JSON-LD `datePublished`, `[itemprop="datePublished"]`,
/// `<time pubdate>`, or a `<time>` inside the `<header>` of a single `<article>`.
fn extract_published(doc: &Html) -> Option<String> {
    let iso_date = |raw: &str| -> Option<String> {
        let s = raw.trim();
        let bytes = s.as_bytes();
        if bytes.len() >= 10
            && bytes[0..4].iter().all(u8::is_ascii_digit)
            && bytes[4] == b'-'
            && bytes[5..7].iter().all(u8::is_ascii_digit)
            && bytes[7] == b'-'
            && bytes[8..10].iter().all(u8::is_ascii_digit)
        {
            return Some(s[..10].to_string());
        }
        None
    };
    if let Ok(sel) = Selector::parse("meta[content]") {
        for m in doc.select(&sel) {
            let key = m
                .value()
                .attr("property")
                .or_else(|| m.value().attr("name"))
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(
                key.as_str(),
                "article:published_time" | "og:published_time" | "pubdate" | "publish_date" | "datepublished" | "dc.date.issued" | "date"
            ) {
                if let Some(d) = m.value().attr("content").and_then(iso_date) {
                    return Some(d);
                }
            }
        }
    }
    // JSON-LD `datePublished`
    if let Ok(sel) = Selector::parse(r#"script[type="application/ld+json"]"#) {
        fn find_ld_date(v: &serde_json::Value) -> Option<&str> {
            match v {
                serde_json::Value::Object(m) => m
                    .get("datePublished")
                    .and_then(serde_json::Value::as_str)
                    .or_else(|| m.get("@graph").and_then(find_ld_date)),
                serde_json::Value::Array(a) => a.iter().find_map(find_ld_date),
                _ => None,
            }
        }
        for s in doc.select(&sel) {
            let raw: String = s.text().collect();
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(d) = find_ld_date(&v).and_then(iso_date) {
                    return Some(d);
                }
            }
        }
    }
    // Microdata `[itemprop="datePublished"]` and `<time pubdate>`
    if let Ok(sel) = Selector::parse(r#"[itemprop="datePublished"], time[pubdate][datetime]"#) {
        for el in doc.select(&sel) {
            let raw = el.value().attr("content").or_else(|| el.value().attr("datetime"));
            if let Some(d) = raw.and_then(iso_date) {
                return Some(d);
            }
        }
    }
    // `<time datetime>` inside the `<header>` of the single `<article>` (never inside `<aside>`/`<nav>`/`<footer>`).
    if let (Ok(art_sel), Ok(time_sel)) = (Selector::parse("article"), Selector::parse("header time[datetime]")) {
        let mut arts = doc.select(&art_sel);
        if let (Some(only_art), None) = (arts.next(), arts.next()) {
            for t in only_art.select(&time_sel) {
                let in_non_article_chrome = t
                    .ancestors()
                    .filter_map(ElementRef::wrap)
                    .any(|a| matches!(a.value().name(), "aside" | "nav" | "footer"));
                if !in_non_article_chrome {
                    if let Some(d) = t.value().attr("datetime").and_then(iso_date) {
                        return Some(d);
                    }
                }
            }
        }
    }
    None
}

/// Trim plain text / PDF / JSON to `max_chars` (in characters), or rerank its chunks against `query`
/// when `query` has searchable terms and the text exceeds `max_chars`. Non-contiguous chunks are
/// separated by `[… omitted …]` so a model never reads two halves as one object or function.
fn trim_or_rerank(text: &str, query: Option<&str>, max_chars: usize) -> (String, bool) {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return (trimmed.to_string(), false);
    }
    let terms = query.map(query_terms).unwrap_or_default();
    if terms.is_empty() {
        return trim_to(trimmed, max_chars);
    }
    let target = (max_chars / 4).max(200);
    let mut pieces: Vec<String> = Vec::new();
    for block in trimmed.split("\n\n").map(str::trim).filter(|b| !b.is_empty()) {
        if block.chars().count() <= target {
            pieces.push(block.to_string());
        } else {
            // Split long blocks (e.g. source files or JSON without blank lines) by lines into target-sized chunks.
            let mut cur = String::new();
            let mut cur_chars = 0usize;
            for line in block.lines() {
                let lchars = line.chars().count();
                if !cur.is_empty() && cur_chars + lchars + 1 > target {
                    pieces.push(std::mem::take(&mut cur));
                    cur_chars = 0;
                }
                if !cur.is_empty() {
                    cur.push('\n');
                    cur_chars += 1;
                }
                cur.push_str(line);
                cur_chars += lchars;
            }
            if !cur.is_empty() {
                pieces.push(cur);
            }
        }
    }
    if pieces.len() <= 1 {
        return trim_to(trimmed, max_chars);
    }
    let mut ranked: Vec<(usize, f64)> = passage_scores(&pieces, &terms, query.is_some_and(asks_number))
        .into_iter()
        .enumerate()
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut kept: Vec<usize> = Vec::new();
    let mut used = 0usize;
    let mut truncated = false;
    const GAP_COST: usize = 18; // "\n\n[… omitted …]\n\n"
    for (i, _) in ranked {
        let plen = pieces[i].chars().count();
        if used + plen + GAP_COST > max_chars {
            truncated = true;
            continue;
        }
        used += plen + GAP_COST;
        kept.push(i);
    }
    if kept.is_empty() {
        return trim_to(trimmed, max_chars);
    }
    kept.sort_unstable();
    let mut content = String::new();
    for (pos, &idx) in kept.iter().enumerate() {
        if pos > 0 {
            if idx > kept[pos - 1] + 1 {
                content.push_str("\n\n[… omitted …]\n\n");
            } else {
                content.push_str("\n\n");
            }
        }
        content.push_str(&pieces[idx]);
    }
    (content, truncated)
}

fn is_chrome_tag(name: &str) -> bool {
    matches!(
        name,
        "nav" | "header" | "footer" | "aside" | "form" | "script" | "style" | "noscript"
            | "template" | "svg" | "button"
    )
}

fn is_in_chrome(el: &ElementRef) -> bool {
    let mut cur = Some(*el);
    while let Some(node) = cur {
        if is_chrome_tag(node.value().name()) {
            return true;
        }
        cur = node.parent().and_then(ElementRef::wrap);
    }
    false
}

fn render_block(tag: &str, text: &str) -> String {
    match tag {
        "h1" => format!("# {text}"),
        "h2" => format!("## {text}"),
        "h3" => format!("### {text}"),
        "h4" | "h5" | "h6" => format!("#### {text}"),
        "li" => format!("- {text}"),
        "blockquote" => format!("> {text}"),
        "pre" => format!("```\n{text}\n```"),
        _ => text.to_string(),
    }
}

fn collect_links(doc: &Html, base_url: &str) -> Vec<Link> {
    let Ok(sel) = Selector::parse("a[href]") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for a in doc.select(&sel) {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let abs = resolve_url(base_url, href);
        if !is_http_link(&abs) {
            continue;
        }
        let key = strip_fragment(&abs);
        if !seen.insert(key.clone()) {
            continue;
        }
        let anchor = collapse_ws(&a.text().collect::<String>());
        out.push(Link { url: key, anchor });
        if out.len() >= 300 {
            break;
        }
    }
    out
}

fn collect_images(doc: &Html, base_url: &str) -> Vec<String> {
    let Ok(sel) = Selector::parse("img") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for img in doc.select(&sel) {
        if let Some(src) = img.value().attr("src") {
            let abs = resolve_url(base_url, src);
            if abs.starts_with("http") && seen.insert(abs.clone()) {
                out.push(abs);
                if out.len() >= 30 {
                    break;
                }
            }
        }
    }
    out
}

/// Trim a body of text to a character budget (counting Unicode chars, not bytes),
/// breaking on a whitespace boundary when possible. Returns (text, truncated?).
fn trim_to(s: &str, max_chars: usize) -> (String, bool) {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        return (trimmed.to_string(), false);
    }
    let cut = trimmed
        .char_indices()
        .nth(max_chars)
        .map(|(i, _)| i)
        .unwrap_or(trimmed.len());
    let slice = &trimmed[..cut];
    let end = slice.rfind(char::is_whitespace).unwrap_or(cut);
    (slice[..end].trim().to_string(), true)
}

/// Collapse runs of 3+ newlines (common in PDF text extraction) to a blank line.
fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut newlines = 0;
    for ch in s.chars() {
        if ch == '\n' {
            newlines += 1;
            if newlines <= 2 {
                out.push('\n');
            }
        } else {
            newlines = 0;
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_scheme_is_case_insensitive() {
        for ok in ["http://a.b", "https://a.b/x", "HTTP://A.B", "Https://a.b"] {
            assert!(is_http_link(ok), "{ok}");
        }
        for no in ["", "http:/a", "ftp://a.b", "httpx://a", "mailto:a@b", "/x", "é"] {
            assert!(!is_http_link(no), "{no}");
        }
        assert_eq!(resolve_url("https://a.b/c", "HTTPS://x.y/z"), "https://x.y/z");
    }

    /// Bug sweep 34: a link as a browser resolves it, so a crawl doesn't read `/../up.html` or
    /// `HTTP://A.B/x` as pages of their own.
    #[test]
    fn links_resolve_dots_and_lowercase_the_origin() {
        let base = "http://h.test/landing/deep/page.html";
        assert_eq!(resolve_url(base, "next.html"), "http://h.test/landing/deep/next.html");
        assert_eq!(resolve_url(base, "../up.html"), "http://h.test/landing/up.html");
        assert_eq!(resolve_url(base, "./a/../b.html?x=1#f"), "http://h.test/landing/deep/b.html?x=1#f");
        assert_eq!(resolve_url(base, "/a/b/.."), "http://h.test/a/");
        assert_eq!(resolve_url(base, "../../../../x"), "http://h.test/x");
        assert_eq!(resolve_url(base, "HTTP://H.Test/Site/A.html"), "http://h.test/Site/A.html");
        assert_eq!(lower_origin("HTTPS://Ex.COM"), "https://ex.com");
    }

    /// Bug sweep 34: a page that names its charset only in a `<meta>`, and binary bytes served as HTML.
    #[test]
    fn text_is_decoded_by_its_charset_and_binary_is_not_text() {
        let cafe = [b'C', b'a', b'f', 0xe9, b' ', 0x93, b'q', 0x94];
        assert_eq!(decode_text(&cafe, "text/html; charset=windows-1252"), "Café “q”");
        let mut meta = b"<html><head><meta charset='windows-1252'>".to_vec();
        meta.extend_from_slice(&cafe);
        assert!(decode_text(&meta, "text/html").ends_with("Café “q”"));
        let mut sjis = br#"<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=Shift_JIS">"#.to_vec();
        sjis.extend_from_slice(&[0x93, 0xfa, 0x96, 0x7b, 0x8c, 0xea]);
        assert!(decode_text(&sjis, "").ends_with("日本語"));
        assert_eq!(decode_text("plain é".as_bytes(), "text/html"), "plain é");
        let noise: Vec<u8> = (0..4000u32).map(|i| (i.wrapping_mul(2654435761) >> 7) as u8).collect();
        assert!(looks_binary(&decode_text(&noise, "text/html")));
        assert!(!looks_binary("An ordinary page.\n\tWith a tab, and “quotes”."));
    }

    /// Bug sweep 34: links on a redirected page resolve against where it landed, and a page past
    /// the byte cap is read up to it, marked truncated.
    #[tokio::test]
    async fn a_redirected_page_resolves_links_where_it_landed_and_a_huge_one_is_capped() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(3) {
                let mut s = stream.unwrap();
                let mut req = [0u8; 2048];
                let n = s.read(&mut req).unwrap_or(0);
                let path = String::from_utf8_lossy(&req[..n]).split_whitespace().nth(1).unwrap_or("").to_string();
                let (head, body): (String, Vec<u8>) = match path.as_str() {
                    "/r" => ("HTTP/1.1 302 Found\r\nLocation: /a/b/p.html".into(), vec![]),
                    "/a/b/p.html" => (
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html".into(),
                        b"<html><body><p>landed</p><a href='next.html'>n</a><a href='../up.html'>u</a></body></html>".to_vec(),
                    ),
                    _ => {
                        let mut big = b"<html><body>".to_vec();
                        big.extend(std::iter::repeat_n(b"<p>tides</p>".as_slice(), (MAX_PAGE_BYTES / 12) + 1000).flatten());
                        ("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8".into(), big)
                    }
                };
                let _ = s.write_all(format!("{head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = s.write_all(&body);
            }
        });
        let page = fetch_and_render(&format!("http://127.0.0.1:{port}/r"), None, 2000, false, true).await.unwrap();
        let links: Vec<String> = page.links.iter().map(|l| l.url.clone()).collect();
        assert_eq!(links, [format!("http://127.0.0.1:{port}/a/b/next.html"), format!("http://127.0.0.1:{port}/a/up.html")]);
        let huge = fetch_and_render(&format!("http://127.0.0.1:{port}/huge"), None, 2000, false, false).await.unwrap();
        assert!(huge.truncated && huge.content.contains("tides"));
    }

    #[test]
    fn a_directory_and_its_index_are_one_page() {
        let k = page_key("HTTP://A.b/d/");
        for u in ["http://a.b/d", "http://a.b/d/index.html", "http://a.b/d/index.htm#top", "https://A.B/d/".replace("https", "http").as_str()] {
            assert_eq!(page_key(u), k, "{u}");
        }
        assert_eq!(page_key("http://a.b/index.html"), page_key("http://a.b/"));
        assert_ne!(page_key("http://a.b/d/myindex.html"), k);
        assert_ne!(page_key("http://a.b/d/index.html?x=1"), k);
    }

    #[test]
    fn host_extraction() {
        assert_eq!(host_of("https://user@Docs.Example.com:8443/x?y#z").as_deref(), Some("docs.example.com"));
        assert_eq!(host_of("http://example.com").as_deref(), Some("example.com"));
        assert_eq!(host_of("not a url"), None);
    }

    #[test]
    fn same_site_matches_subdomains_when_asked() {
        assert!(same_site("example.com", "docs.example.com", true));
        assert!(!same_site("example.com", "docs.example.com", false));
        assert!(!same_site("example.com", "evil.com", true));
        assert!(same_site("example.com", "example.com", false));
        // Two-level public suffixes stay on the actual site.
        assert!(!same_site("www.bbc.co.uk", "amazon.co.uk", true));
        assert!(same_site("www.bbc.co.uk", "news.bbc.co.uk", true));
        assert!(!same_site("stuff.co.nz", "rnz.co.nz", true));
        assert!(!same_site("alice.github.io", "bob.github.io", true));
    }

    #[test]
    fn list_items_with_nested_blocks_keep_all_inline_text_without_duplication() {
        let html = "<html><body><main><ul>\
            <li><h3>1. Dylan's</h3><p>Specialty coffee on Lambton Quay.</p><dl><dt>Address</dt><dd>330 Lambton Quay</dd></dl></li>\
            <li>Simple item without nested blocks.</li>\
            <li>Install the tool first<pre>cargo install x</pre></li>\
            <li>Choose a plan before May<p>Plans cost more after that.</p></li>\
            <li><strong>Price:</strong> $99 a year<blockquote>Billed once.</blockquote></li>\
            <li><div>Opening hours 9 to 5</div><p>Closed on Sunday.</p></li>\
            <li>Fruit<ul><li>Apple</li><li>Pear</li></ul></li>\
            <li>Before<p>Middle</p>Between<pre>code</pre>After</li>\
            </ul><blockquote>We choose to go<p>John F. Kennedy</p></blockquote></main></body></html>";
        let p = render_html(html, "https://x.example/", None, 8000, false, false);
        assert_eq!(p.content.matches("Specialty coffee on Lambton Quay.").count(), 1, "{}", p.content);
        assert_eq!(p.content.matches("330 Lambton Quay").count(), 1, "{}", p.content);
        assert!(p.content.contains("- Simple item without nested blocks."), "{}", p.content);
        assert!(p.content.contains("- Install the tool first\n\n```\ncargo install x\n```"), "{}", p.content);
        assert!(p.content.contains("- Choose a plan before May\n\nPlans cost more after that."), "{}", p.content);
        assert!(p.content.contains("- Price: $99 a year\n\n> Billed once."), "{}", p.content);
        assert!(p.content.contains("- Opening hours 9 to 5\n\nClosed on Sunday."), "{}", p.content);
        assert!(p.content.contains("- Fruit\n\n- Apple\n\n- Pear"), "{}", p.content);
        assert!(!p.content.contains("FruitApple"), "nested list must not glue: {}", p.content);
        assert!(p.content.contains("- Before\n\nMiddle\n\nBetween\n\n```\ncode\n```\n\nAfter"), "{}", p.content);
        assert!(p.content.contains("> We choose to go\n\nJohn F. Kennedy"), "{}", p.content);
    }

    #[test]
    fn wrapped_loose_text_inside_lists_and_blockquotes_is_kept() {
        let c1 = render_html(
            "<ol><li><div>Open the lid first. <p>Then wait.</p></div></li></ol>",
            "https://x.example/",
            None,
            4000,
            false,
            false,
        );
        assert!(c1.content.contains("Open the lid first.") && c1.content.contains("Then wait."), "{}", c1.content);
        assert!(c1.content.find("Open the lid first.").unwrap() < c1.content.find("Then wait.").unwrap(), "{}", c1.content);

        let c2 = render_html(
            "<ol><li><div><b>Open the lid first.</b><pre>ls</pre></div> tail words</li></ol>",
            "https://x.example/",
            None,
            4000,
            false,
            false,
        );
        assert!(c2.content.contains("Open the lid first.") && c2.content.contains("```\nls\n```") && c2.content.contains("tail words"), "{}", c2.content);
        assert!(c2.content.find("Open the lid first.").unwrap() < c2.content.find("ls").unwrap() && c2.content.find("ls").unwrap() < c2.content.find("tail words").unwrap(), "{}", c2.content);

        let c3 = render_html(
            "<ul><li><span>Open the lid first.<ul><li>inner</li></ul></span></li></ul>",
            "https://x.example/",
            None,
            4000,
            false,
            false,
        );
        assert!(c3.content.contains("- Open the lid first.") && c3.content.contains("- inner"), "{}", c3.content);
        assert!(c3.content.find("Open the lid first.").unwrap() < c3.content.find("inner").unwrap(), "{}", c3.content);

        let c4 = render_html(
            "<blockquote><div>Open the lid first.<p>Then wait.</p></div></blockquote>",
            "https://x.example/",
            None,
            4000,
            false,
            false,
        );
        assert!(c4.content.contains("> Open the lid first.") && c4.content.contains("Then wait."), "{}", c4.content);
        assert!(c4.content.find("Open the lid first.").unwrap() < c4.content.find("Then wait.").unwrap(), "{}", c4.content);
    }

    #[test]
    fn deeply_nested_pages_do_not_overflow_a_2mb_stack() {
        let handle = std::thread::Builder::new()
            .name("deep-dom-2mb".into())
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                for depth in [1_000usize, 8_000usize] {
                    for (name, open_unit, close_unit) in [
                        ("div", "<div>", "</div>"),
                        ("li", "<ul><li>", "</li></ul>"),
                        ("blockquote", "<blockquote>", "</blockquote>"),
                        ("span", "<span>", "</span>"),
                    ] {
                        let open = open_unit.repeat(depth);
                        let close = close_unit.repeat(depth);
                        let html = format!("<html><body>{open}<p>Deep leaf text {name} {depth}.</p>{close}</body></html>");
                        let p = render_html(&html, "https://x.example/", None, 4000, false, false);
                        assert!(
                            p.content.contains(&format!("Deep leaf text {name} {depth}.")) || p.truncated,
                            "tag={name} depth={depth} content={}",
                            p.content
                        );
                    }
                }
            })
            .expect("spawn 2MB thread");
        handle.join().expect("2MB thread must not overflow stack or panic");
    }

    #[test]
    fn multi_article_page_keeps_all_articles_and_extracts_strict_published_date() {
        let html = r#"<html><head>
            <meta property="article:published_time" content="2026-12-18T10:30:00Z">
        </head><body>
            <article><p>First article with enough text to be meaningful on its own, discussing the launch.</p></article>
            <article><p>Second article with enough text to be meaningful on its own, discussing the landing.</p></article>
        </body></html>"#;
        let p = render_html(html, "https://x.example/", None, 4000, false, false);
        assert!(p.content.contains("First article") && p.content.contains("Second article"), "{}", p.content);
        assert_eq!(p.published.as_deref(), Some("2026-12-18"));

        // An unrelated <aside><time> must NOT be reported as the publication date.
        let aside_time = r#"<html><body><aside><time datetime="2027-03-01">Next event</time></aside><p>Some body text here.</p></body></html>"#;
        assert_eq!(render_html(aside_time, "https://x.example/", None, 4000, false, false).published, None);

        // JSON-LD datePublished, itemprop=datePublished, and single-article <header><time> all work.
        let ld = r#"<html><head><script type="application/ld+json">{"@type":"Article","datePublished":"2026-11-05"}</script></head><body><p>Body text.</p></body></html>"#;
        assert_eq!(render_html(ld, "https://x.example/", None, 4000, false, false).published.as_deref(), Some("2026-11-05"));
        let art_hdr = r#"<html><body><article><header><h1>Title</h1><time datetime="2026-10-12">Oct 12</time></header><p>Enough article body text to be meaningful on its own for extraction.</p></article></body></html>"#;
        assert_eq!(render_html(art_hdr, "https://x.example/", None, 4000, false, false).published.as_deref(), Some("2026-10-12"));
    }

    #[test]
    fn plain_text_and_json_rerank_by_query_with_omission_markers_and_char_budgets() {
        let filler = "fn unrelated() { println!(\"noise\"); }\n".repeat(40);
        let text = format!("pub fn alpha_start() {{}}\n\n{filler}\npub fn busy_timeout(mut self, timeout: Duration) -> Self {{ self }}\n\n{filler}");
        let (out, trunc) = trim_or_rerank(&text, Some("alpha_start busy_timeout duration"), 600);
        assert!(trunc && out.contains("pub fn busy_timeout"), "{out}");
        assert!(out.contains("[… omitted …]"), "non-contiguous pieces must mark omissions: {out}");

        // Character-based budget: 2,850 Japanese chars (~8,550 UTF-8 bytes) fits inside max_chars = 4000.
        let jp = "あ".repeat(2_850);
        let html = format!("<html><body><p>{jp}</p></body></html>");
        let p = render_html(&html, "https://x.example/", None, 4_000, false, false);
        assert!(!p.truncated && p.content.chars().count() == 2_850, "chars={}, truncated={}", p.content.chars().count(), p.truncated);
    }

    #[test]
    fn local_and_private_hosts_are_detected() {
        for local in ["localhost", "localhost.", "sub.localhost", "127.0.0.1", "127.0.1.1", "::1", "10.0.0.5", "172.16.0.1", "192.168.1.9", "169.254.1.1", "fc00::1", "fd12::1", "printer.local", "printer.local."] {
            assert!(is_local_or_private_host(local), "{local} should be local/private");
        }
        for pub_host in ["go.dev", "api.github.com", "8.8.8.8", "172.32.0.1"] {
            assert!(!is_local_or_private_host(pub_host), "{pub_host} should be public");
        }
    }

    #[tokio::test]
    async fn fetch_refuses_local_json_and_accepts_public_json_and_markdown() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(3) {
                let mut s = stream.unwrap();
                let mut req = [0u8; 2048];
                let n = s.read(&mut req).unwrap_or(0);
                let path = String::from_utf8_lossy(&req[..n]).split_whitespace().nth(1).unwrap_or("").to_string();
                let (ct, body) = if path == "/dl.json" {
                    ("application/json; charset=utf-8", r#"[{"version":"go1.27.0","stable":true}]"#)
                } else {
                    ("text/markdown; charset=utf-8", "# Docs\n\nWelcome to llms.txt")
                };
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
            }
        });
        // Public API refuses local JSON and points to http_request.
        let refused = fetch_and_render(&format!("http://127.0.0.1:{port}/dl.json"), None, 2000, false, false).await;
        assert!(refused.err().unwrap().contains("http_request"));
        // With policy override (standing in for a public host), JSON and Markdown parse cleanly.
        let j = fetch_and_render_with_policy(&format!("http://127.0.0.1:{port}/dl.json"), None, 2000, false, false, true).await.unwrap();
        assert_eq!(j.kind, "json");
        assert!(j.content.contains("go1.27.0"), "{}", j.content);
        let md = fetch_and_render_with_policy(&format!("http://127.0.0.1:{port}/llms.txt"), None, 2000, false, false, true).await.unwrap();
        assert_eq!(md.kind, "text");
        assert!(md.content.contains("llms.txt"), "{}", md.content);
    }

    #[test]
    fn resolve_url_forms() {
        assert_eq!(resolve_url("https://a.com/x/y", "https://b.com/z"), "https://b.com/z");
        assert_eq!(resolve_url("https://a.com/x/y", "//cdn.com/z"), "https://cdn.com/z");
        assert_eq!(resolve_url("https://a.com/x/y", "/root"), "https://a.com/root");
        assert_eq!(resolve_url("https://a.com/x/y", "sib"), "https://a.com/x/sib");
        assert_eq!(resolve_url("https://a.com/x/y?q=1", "sib"), "https://a.com/x/sib");
        assert_eq!(resolve_url("https://a.com/x/y", "mailto:a@b.com"), "");
        assert_eq!(resolve_url("https://a.com/x/y", "#frag"), "");
    }

    #[test]
    fn common_words_are_not_query_terms() {
        assert_eq!(query_terms("What is the diameter of its primary mirror?"), ["diameter", "primary", "mirror"]);
    }

    #[test]
    fn a_long_paragraph_is_cut_at_sentences() {
        let p = passages("One sentence here. Two is 2.5 m long. 3 more follow! Last one? yes.", 30);
        assert_eq!(p, ["One sentence here.", "Two is 2.5 m long.", "3 more follow! Last one? yes."]);
    }

    #[test]
    fn the_passage_that_answers_is_kept_and_the_page_order_is_too() {
        // The fact sits mid-way through a long paragraph that keeps naming the
        // subject, after an intro that names it more; the old rerank kept the
        // intro and the paragraph's opening and cut the fact.
        let filler = "The Webb telescope is a telescope. ".repeat(6);
        let html = format!(
            "<html><body><main><p>{filler}</p><h2>Webb telescope</h2>\
             <p>The Webb telescope was built over many years by many people. It was tested at length. \
             The Webb telescope launched on 25 December 2021 from Kourou. The rocket was an Ariane 5. \
             Its team was large and spread over many countries and many institutions over the years.</p>\
             <p>The primary mirror of the Webb telescope is 6.5 m across.</p></main></body></html>"
        );
        let p = render_html(&html, "https://x.example/", Some("When did the Webb telescope launch, and how big is its primary mirror?"), 300, false, false);
        assert!(p.content.contains("25 December 2021"), "{}", p.content);
        assert!(p.content.contains("6.5 m"), "{}", p.content);
        assert!(p.content.find("25 December").unwrap() < p.content.find("6.5 m").unwrap(), "kept in the page's order");
        assert!(p.content.len() <= 300 && p.truncated);
        // No query: the page's opening, as before.
        let plain = render_html(&html, "https://x.example/", None, 300, false, false);
        assert!(plain.content.starts_with("The Webb telescope is a telescope.") && !plain.content.contains("2021"));
    }

    #[test]
    fn a_table_row_is_read_with_its_cells_apart() {
        let html = "<html><body><main><table><tr><td><a href=\"/l\">Launch Date</a></td><td><p>December 25, 2021</p></td></tr>\
                    <tr><td>Diameter of Primary Mirror</td><td>6.5 m</td></tr></table></main></body></html>";
        let p = render_html(html, "https://x.example/", None, 1000, false, false);
        assert_eq!(p.content, "Launch Date | December 25, 2021\n\nDiameter of Primary Mirror | 6.5 m");
    }

    #[test]
    fn percent_decoding_keeps_utf8() {
        assert_eq!(percent_decode("Caf%C3%A9+menu%3A%2F"), "Café menu:/");
        assert_eq!(percent_decode("café"), "café");
        assert_eq!(percent_decode("100%"), "100%");
    }

    #[test]
    fn a_page_with_no_text_renders_as_no_text() {
        // `add_url_source` refuses a page by this, rather than saving the notice as a source.
        let p = render_html("<html><head><title></title></head><body><script>1</script></body></html>", "https://x.example/", None, 1000, false, false);
        assert_eq!(p.content, NO_TEXT);
    }

    #[test]
    fn a_definition_is_read_with_its_term() {
        let html = "<html><body><main><dl><dt>Launch date</dt><dd><p>Dec. 25, 2021</p></dd>\
                    <dt>Mirror</dt><dd>6.5 m</dd><dd>21.3 ft</dd></dl></main></body></html>";
        let p = render_html(html, "https://x.example/", None, 1000, false, false);
        assert_eq!(p.content, "Launch date | Dec. 25, 2021\n\nMirror | 6.5 m\n\nMirror | 21.3 ft");
    }

    #[test]
    fn date_and_size_questions_ask_for_a_number() {
        assert!(asks_number("Which year did it launch?") && asks_number("how many moons") && asks_number("mirror diameter"));
        assert!(!asks_number("why is the sky blue") && !asks_number("whenever"));
    }

    #[test]
    fn relevance_scoring() {
        let terms = query_terms("reusable Widget");
        assert_eq!(score_text("a widget is a reusable widget", &terms), 3);
        assert_eq!(score_text("unrelated content", &terms), 0);
    }

    #[test]
    fn trims_on_word_boundary() {
        let (t, trunc) = trim_to("hello world this is long", 12);
        assert!(trunc);
        assert!(!t.contains("this"));
        let (t2, trunc2) = trim_to("short", 100);
        assert_eq!(t2, "short");
        assert!(!trunc2);
    }

    #[test]
    fn a_link_resolves_as_a_browser_reads_it() {
        assert_eq!(resolve_url("https://a.example/news/list?page=1", "?page=2"), "https://a.example/news/list?page=2");
        for other in ["whatsapp://send?text=x", "sms:123", "Mailto:a@b.example", "javascript:x()", "#top"] {
            assert_eq!(resolve_url("https://a.example/x", other), "", "{other}");
        }
        assert_eq!(resolve_url("https://a.example/x/y", "z?at=1:2"), "https://a.example/x/z?at=1:2");
        assert_eq!(resolve_url("https://a.example", "z"), "https://a.example/z");
        let html = "<head><base href='/docs/'></head><body><p>Some text here.</p><a href='two'>Two</a><img src='i.png'></body>";
        let p = render_html(html, "https://a.example/x/y", None, 1000, true, true);
        assert_eq!((p.links[0].url.as_str(), p.images[0].as_str(), p.final_url.as_str()), ("https://a.example/docs/two", "https://a.example/docs/i.png", "https://a.example/x/y"));
    }

    #[test]
    fn a_page_of_one_long_paragraph_is_not_called_empty() {
        let html = format!("<body><p>{}</p></body>", "word ".repeat(400));
        for query in [None, Some("something else")] {
            let p = render_html(&html, "https://a.example/", query, 60, false, false);
            assert!(p.content.starts_with("word word") && p.content.len() <= 64 && p.truncated, "{}", p.content);
        }
    }

    #[test]
    fn code_keeps_its_lines_and_text_in_plain_divs_is_read() {
        let p = render_html("<body><p>Do this now, please.</p><pre>\nif x:\n    go()\n</pre></body>", "https://a.example/", None, 1000, false, false);
        assert!(p.content.contains("```\nif x:\n    go()\n```"), "{}", p.content);
        let said = "The bridge opened on a Tuesday, to nobody's surprise. ".repeat(10);
        let p = render_html(&format!("<body><h1>News</h1><nav>Menu</nav><div>{said}<br>End.</div><script>var x</script></body>"), "https://a.example/", None, 4000, false, false);
        assert!(p.content.contains("nobody's surprise") && p.content.ends_with("End.") && !p.content.contains("Menu") && !p.content.contains("var x"), "{}", p.content);
        assert_eq!(render_html("<body><div>Loading…</div></body>", "https://a.example/", None, 4000, false, false).content, NO_TEXT);
    }

    #[test]
    fn a_page_nested_without_end_is_read_only_so_far() {
        let html = format!("<p>First, a few words.</p>{}", "<div>".repeat(200_000));
        let started = std::time::Instant::now();
        let p = render_html(&html, "https://a.example/", None, 1000, false, true);
        assert!(started.elapsed() < PARSE_LIMIT * 3, "{:?}", started.elapsed());
        assert!(p.truncated && p.content.contains("a few words"));
    }

    /// A PDF of these objects, numbered from 1; the first is the catalog.
    fn pdf(objects: &[&str]) -> Vec<u8> {
        let (mut out, mut at) = ("%PDF-1.4\n".to_string(), vec![]);
        for (i, o) in objects.iter().enumerate() {
            at.push(out.len());
            out += &format!("{} 0 obj\n{o}\nendobj\n", i + 1);
        }
        let start = out.len();
        out += &format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1);
        at.iter().for_each(|a| out += &format!("{a:010} 00000 n \n"));
        out += &format!("trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF", at.len() + 1);
        out.into_bytes()
    }

    #[test]
    fn a_pdf_that_goes_round_in_circles_is_refused_and_an_ordinary_one_is_read() {
        let page = |more: &str| format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 9 9]/Resources<</Font<</F 6 0 R>>/XObject<</X 5 0 R/Y 7 0 R>>>>/Contents 4 0 R{more}>>");
        let stream = |dict: &str, s: &str| format!("<<{dict}/Length {}>>stream\n{s}\nendstream", s.len());
        let form = |s: &str| stream("/Type/XObject/Subtype/Form/BBox[0 0 9 9]", s);
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>";
        let read = |page: &str, x: &str, y: &str| pdf_text(&pdf(&["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1>>", page, &stream("", "/X Do"), x, font, y]));
        let words = form("BT /F 1 Tf 1 1 Td (Hello there) Tj ET");
        assert!(read(&page(""), &form("/Y Do"), &words).unwrap().contains("Hello there"));
        let (fine, round) = (pdf(&["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1>>", &page(""), &stream("", "/X Do"), &words, font, &words]), pdf(&["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1>>", &page(""), &stream("", "/X Do"), &form("/Y Do"), font, &form("/X Do")]));
        let pages = pdf_pages(&fine).unwrap();
        assert!(pages.len() == 1 && pages[0].contains("Hello there"));
        assert_eq!(pdf_pages(&round), Err(ODD_PDF.into()));
        // A library file is read the same way.
        let file = tempfile::tempdir().unwrap();
        for (name, bytes, words) in [("fine.pdf", &fine, true), ("round.pdf", &round, false)] {
            std::fs::write(file.path().join(name), bytes).unwrap();
            assert_eq!(crate::knowledge::read_document_text(&file.path().join(name)).is_some_and(|t| t.contains("Hello there")), words, "{name}");
        }
        assert_eq!(read(&page(""), &form("/Y Do"), &form("/X Do")), Err(ODD_PDF.into()));
        assert_eq!(read(&page(&format!("/A{}{}", "[".repeat(90_000), "]".repeat(90_000))), &words, &words), Err(ODD_PDF.into()));
        let own = page("").replace("/Parent 2 0 R", "/Parent 3 0 R");
        assert_eq!(read(&own, &words, &words), Err(ODD_PDF.into()));
        // Each draws the next many times over.
        let many = |n: usize| stream(&format!("/Type/XObject/Subtype/Form/BBox[0 0 9 9]/Resources<</XObject<</N {n} 0 R>>>>"), &"/N Do ".repeat(50));
        let (page, all) = (page(""), (6..14).map(many).collect::<Vec<_>>());
        let first = stream("", "/X Do");
        let mut objects = vec!["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1>>", &page, &first];
        objects.extend(all.iter().map(String::as_str));
        objects.push(&words);
        assert_eq!(pdf_text(&pdf(&objects)), Err(ODD_PDF.into()));
    }
}
