//! Projects the model sets up, so starting one is typing a message.
//!
//! A project used to begin in settings: a name, an icon, a colour, a folder,
//! and for a study project a knowledge index — five decisions before the first
//! word, none of which the user came to make. Here the composer makes the
//! project under a placeholder, and the model reads the opening message and
//! fills the rest in:
//!
//! - **Naming** ([`setup`]): a name, one of the shipped icons and one of the
//!   preset colours, in a single small request with thinking off, and a folder
//!   under the save directory named after it. Fast enough to wait for, so the
//!   first turn already works in the project's own folder.
//! - **Drawing** ([`draw_icon`]): optionally, an SVG icon of the model's own.
//!   Slower, so nothing waits on it. Drawn icons are kept in `generated_icons`
//!   and offered in the icon picker under "Generated", for any project or zone.
//! - **Sources** ([`add_sources`]): files copied into the folder and indexed,
//!   which is all a study project needs to be usable.

use crate::commands::{new_id, now_ts};
use crate::db::models::Project;
use crate::error::{AppError, AppResult};
use crate::llm::client::LlmClient;
use crate::llm::types::{ChatMessage, ChatRequest, ContentPart, MessageContent};
use crate::util::names::plain;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};

/// The folder new projects are made in, under the save directory.
const PROJECTS_FOLDER: &str = "MultiZone Projects";
const NAME_MAX_CHARS: usize = 40;
/// Prompt excerpt the namer sees. The opening message is enough to name a
/// project by; a pasted chapter is not more so.
const PROMPT_EXCERPT_CHARS: usize = 2_000;
/// A drawn icon larger than this is not an icon.
const SVG_MAX_BYTES: usize = 16_000;
pub const GENERATED_PREFIX: &str = "gen:";

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedIcon {
    pub id: String,
    pub name: String,
    pub svg: String,
    pub created_at: i64,
}

// ─── Asking the model ────────────────────────────────────────────────────────

/// One short completion, thinking off, from the chat's model — or, with no
/// chat, from the base zone (or the default provider's model).
pub(crate) async fn complete(
    db: &SqlitePool,
    http: &reqwest::Client,
    chat_id: Option<&str>,
    prompt: String,
    max_tokens: i64,
) -> AppResult<String> {
    let (zone, provider) = match chat_id {
        Some(c) => crate::commands::messages::effective_zone_and_provider(db, c).await?,
        None => crate::commands::messages::base_zone_and_provider(db).await?,
    };
    let req = ChatRequest {
        model: zone.model.clone(),
        messages: vec![ChatMessage {
            role: "user".into(),
            content: Some(MessageContent::Text(prompt)),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            reasoning_content: None,
        }],
        temperature: Some(0.5),
        max_tokens: Some(max_tokens),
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
    let mut client = LlmClient::new(http, &provider.base_url, provider.api_key.as_deref());
    client = match chat_id {
        Some(c) => client.for_chat(c),
        None => client.waits_for_load(), // a notebook's write-up, an icon asked for in the project's settings
    };
    let resp = crate::commands::chats::request_quietly(&client, req).await?;
    Ok(resp
        .choices
        .first()
        .and_then(|c| match &c.message.content {
            Some(MessageContent::Text(s)) => Some(s.clone()),
            Some(MessageContent::Parts(parts)) => Some(
                parts
                    .iter()
                    .filter_map(|p| match p {
                        ContentPart::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            None => None,
        })
        .unwrap_or_default())
}

/// A reasoning model that ignored "thinking off" wraps its answer in a
/// `<think>` block; what matters is after it.
pub(crate) fn after_thinking(raw: &str) -> &str {
    match raw.rfind("</think>") {
        Some(i) => &raw[i + "</think>".len()..],
        None => raw,
    }
}

// ─── Naming ──────────────────────────────────────────────────────────────────

#[derive(Debug, Default, PartialEq)]
struct Identity {
    name: Option<String>,
    icon: Option<String>,
    color: Option<String>,
}

/// Read `{"name","icon","color"}` out of a reply, keeping only an icon and a
/// colour from the lists offered — a model that invents `"BookStack"` gets the
/// default icon, not a broken one.
fn parse_identity(raw: &str, icons: &[String], colors: &[String]) -> Identity {
    let text = after_thinking(raw);
    let json = match (text.find('{'), text.rfind('}')) {
        (Some(a), Some(b)) if b > a => serde_json::from_str::<Value>(&text[a..=b]).ok(),
        _ => None,
    };
    let Some(v) = json else { return Identity::default() };
    let field = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let name = field("name").map(clean_name).filter(|n| !n.is_empty());
    let icon = field("icon").and_then(|i| icons.iter().find(|x| x.eq_ignore_ascii_case(i)).cloned());
    let color = field("color").and_then(|c| colors.iter().find(|x| x.eq_ignore_ascii_case(c)).cloned());
    Identity { name, icon, color }
}

fn clean_name(raw: &str) -> String {
    let s: String = raw
        .trim()
        .trim_matches(|c: char| c == '"' || c == '\'' || c == '.' || c == '*')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    s.chars().take(NAME_MAX_CHARS).collect::<String>().trim().to_string()
}

/// The opening message's first few words, for when the model's reply is not
/// usable — better than leaving "New project" on every one of them.
fn fallback_name(prompt: &str, study: bool) -> String {
    let words: Vec<&str> = prompt
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .take(5)
        .collect();
    if words.is_empty() {
        return if study { "Study project".into() } else { "New project".into() };
    }
    let mut name = clean_name(&words.join(" "));
    if let Some(first) = name.get(..1) {
        name = first.to_uppercase() + &name[1..];
    }
    name
}

/// A folder name Windows, macOS and Linux will all accept.
fn folder_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { ' ' } else { c })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() { "Project".into() } else { plain(&s).into_owned() }
}

/// Where new projects go: the save directory (the app's default directory)
/// if one is set, else the app's own data directory.
async fn projects_root(db: &SqlitePool, app: &tauri::AppHandle) -> AppResult<PathBuf> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await?;
    let saved = raw
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("defaultDirectory").and_then(Value::as_str).map(str::to_string))
        .filter(|s| !s.trim().is_empty());
    let base = match saved {
        Some(d) => PathBuf::from(d),
        None => {
            crate::util::data_dir(app)
                .map_err(|e| AppError::Invalid(format!("couldn't make the save folder: {e}")))?
        }
    };
    Ok(base.join(PROJECTS_FOLDER))
}

/// A fresh folder for `name` under `root`: "Signals", then "Signals 2", …
fn unique_dir(root: &Path, name: &str) -> PathBuf {
    let base = folder_name(name);
    let mut dir = root.join(&base);
    let mut n = 2;
    while dir.exists() {
        dir = root.join(format!("{base} {n}"));
        n += 1;
    }
    dir
}

async fn load_project(db: &SqlitePool, id: &str) -> AppResult<Project> {
    sqlx::query_as::<_, Project>(&format!(
        "SELECT {} FROM projects WHERE id = ?1",
        crate::commands::projects::PROJECT_COLS
    ))
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("project {id}")))
}

/// Give a just-made project its name, icon, colour and folder, from the
/// message it was started with. The folder is made whatever the model says,
/// so a failed naming call still leaves a project that works.
pub async fn setup(
    db: &SqlitePool,
    http: &reqwest::Client,
    app: &tauri::AppHandle,
    project_id: &str,
    chat_id: &str,
    prompt: &str,
    icons: &[String],
    colors: &[String],
) -> AppResult<Project> {
    let project = load_project(db, project_id).await?;
    let excerpt: String = prompt.chars().take(PROMPT_EXCERPT_CHARS).collect();
    let kind = if project.study_mode { "a study project — material the user wants to learn" } else { "a project" };
    let ask = format!(
        "The user is starting {kind} with this message:\n\n<message>\n{excerpt}\n</message>\n\n\
         Name the project and choose its icon and colour. Reply with JSON only, no prose, no code fence:\n\
         {{\"name\": \"…\", \"icon\": \"…\", \"color\": \"…\"}}\n\
         - name: 1 to 4 words, a noun phrase for the subject (\"Signals and Systems\", \"Garden Planner\"); \
         no quotes, no trailing period, not \"Project\".\n\
         - icon: exactly one of: {}\n\
         - color: exactly one of: {}",
        icons.join(", "),
        colors.join(", "),
    );
    let identity = match complete(db, http, Some(chat_id), ask, 300).await {
        Ok(raw) => parse_identity(&raw, icons, colors),
        Err(e) => {
            tracing::warn!("project naming failed: {e}");
            Identity::default()
        }
    };
    let name = identity.name.clone().unwrap_or_else(|| fallback_name(prompt, project.study_mode));

    // Under the name and in the folder the user gave it while the model was asked, if they did.
    let _one = crate::commands::projects::SAVING.lock().await;
    let now = load_project(db, project_id).await?;
    if now.directory == project.directory {
        let root = projects_root(db, app).await?;
        let dir = unique_dir(&root, if now.name == project.name { &name } else { &now.name });
        std::fs::create_dir_all(&dir)
            .map_err(|e| AppError::Invalid(format!("couldn't create {}: {e}", dir.display())))?;
        sqlx::query("UPDATE projects SET directory = ?1 WHERE id = ?2").bind(dir.to_string_lossy().to_string()).bind(project_id).execute(db).await?;
    }
    store_identity(db, &project, &name, &identity).await?;
    crate::knowledge::watcher::resync().await;
    load_project(db, project_id).await
}

/// The model's name, icon and colour, each only where the user has not changed it since `was` was read.
async fn store_identity(db: &SqlitePool, was: &Project, name: &str, identity: &Identity) -> AppResult<()> {
    sqlx::query(
        "UPDATE projects SET name = CASE WHEN name IS ?5 THEN ?1 ELSE name END,
           icon = CASE WHEN icon IS ?6 THEN COALESCE(?2, icon) ELSE icon END,
           accent_color = CASE WHEN accent_color IS ?7 THEN COALESCE(?3, accent_color) ELSE accent_color END,
           updated_at = MAX(?4, updated_at + 1) WHERE id = ?8",
    )
    .bind(name)
    .bind(&identity.icon)
    .bind(&identity.color)
    .bind(now_ts())
    .bind(&was.name)
    .bind(&was.icon)
    .bind(&was.accent_color)
    .bind(&was.id)
    .execute(db)
    .await?;
    Ok(())
}

// ─── Drawing ─────────────────────────────────────────────────────────────────

/// Element names a drawn icon may use. Shapes and their grouping, nothing that
/// loads, links, embeds or runs.
const SVG_ELEMENTS: &[&str] = &[
    "svg", "g", "path", "circle", "ellipse", "rect", "line", "polyline", "polygon", "defs",
    "clipPath", "mask", "use", "title", "desc", "linearGradient", "radialGradient", "stop",
];

/// The `<svg>` element out of a reply, if it is one we are willing to keep.
///
/// The icon is drawn as a CSS mask, where an SVG cannot run anything anyway;
/// this is the second line, for wherever else a stored icon ends up. Anything
/// outside the element allowlist, any event handler, any `javascript:`, any
/// reference that is not to a fragment of itself — refused, not repaired.
pub fn sanitize_svg(raw: &str) -> Option<String> {
    let text = after_thinking(raw);
    let start = text.find("<svg")?;
    let end = text.rfind("</svg>")? + "</svg>".len();
    if end <= start {
        return None;
    }
    let mut svg = text[start..end].trim().to_string();
    if svg.len() > SVG_MAX_BYTES {
        return None;
    }
    let lower = svg.to_ascii_lowercase();
    if lower.contains("javascript:") || lower.contains("<!") || lower.contains("<?") {
        return None;
    }
    let tag = regex::Regex::new(r"<\s*/?\s*([A-Za-z][\w:-]*)").ok()?;
    if tag.captures_iter(&svg).any(|c| !SVG_ELEMENTS.contains(&&c[1])) {
        return None;
    }
    let handler = regex::Regex::new(r#"(?i)\son[a-z]+\s*="#).ok()?;
    if handler.is_match(&svg) {
        return None;
    }
    let href = regex::Regex::new(r#"(?i)href\s*=\s*["']\s*([^"'\s]*)"#).ok()?;
    if href.captures_iter(&svg).any(|c| !c[1].starts_with('#')) {
        return None;
    }
    let url = regex::Regex::new(r#"(?i)url\(\s*['"]?\s*([^)'"\s]*)"#).ok()?;
    if url.captures_iter(&svg).any(|c| !c[1].starts_with('#')) {
        return None;
    }
    // A data URL needs the namespace to render at all, and models leave it off.
    if !svg[..svg.find('>').unwrap_or(svg.len())].contains("xmlns=") {
        svg = svg.replacen("<svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"", 1);
    }
    Some(svg)
}

/// Have the model draw an icon for a project, keep it, and make it the
/// project's icon. One retry: the first drawing is refused often enough
/// (prose around it, a `<text>` element) that a second ask is worth it.
pub async fn draw_icon(
    db: &SqlitePool,
    http: &reqwest::Client,
    project_id: &str,
    chat_id: Option<&str>,
) -> AppResult<Project> {
    let project = load_project(db, project_id).await?;
    let ask = format!(
        "Draw an app icon for a project called \"{}\" as SVG.\n\
         Rules: viewBox=\"0 0 24 24\"; one colour only (black) on a transparent background — it is \
         used as a silhouette and recoloured; bold shapes or 2px strokes that read at 16px; a single \
         clear symbol for the subject, not a scene; no text, no images, no gradients, no filters. \
         Allowed elements: path, circle, ellipse, rect, line, polyline, polygon, g.\n\
         Reply with only the <svg>…</svg> element.",
        project.name
    );
    let mut svg = None;
    for _ in 0..2 {
        let raw = complete(db, http, chat_id, ask.clone(), 2_000).await?;
        svg = sanitize_svg(&raw);
        if svg.is_some() {
            break;
        }
    }
    let svg = svg.ok_or_else(|| AppError::Invalid("the model didn't draw a usable SVG icon".into()))?;
    let id = new_id();
    sqlx::query("INSERT INTO generated_icons (id, name, svg, created_at) VALUES (?1, ?2, ?3, ?4)")
        .bind(&id)
        .bind(&project.name)
        .bind(&svg)
        .bind(now_ts())
        .execute(db)
        .await?;
    wear_icon(db, &project, &id).await?;
    load_project(db, project_id).await
}

/// Make drawn icon `id` the project's, unless the user has picked another since `was` was read (drawing takes a while).
async fn wear_icon(db: &SqlitePool, was: &Project, id: &str) -> AppResult<()> {
    sqlx::query("UPDATE projects SET icon = ?1, updated_at = MAX(?2, updated_at + 1) WHERE id = ?3 AND icon IS ?4")
        .bind(format!("{GENERATED_PREFIX}{id}"))
        .bind(now_ts())
        .bind(&was.id)
        .bind(&was.icon)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn list_icons(db: &SqlitePool) -> AppResult<Vec<GeneratedIcon>> {
    Ok(sqlx::query_as::<_, GeneratedIcon>(
        "SELECT id, name, svg, created_at FROM generated_icons ORDER BY created_at DESC",
    )
    .fetch_all(db)
    .await?)
}

/// Delete a drawn icon. Whatever wore it goes back to the default icon rather
/// than pointing at nothing.
pub async fn delete_icon(db: &SqlitePool, id: &str) -> AppResult<()> {
    let stored = format!("{GENERATED_PREFIX}{id}");
    sqlx::query("UPDATE projects SET icon = NULL, updated_at = updated_at + 1 WHERE icon = ?1").bind(&stored).execute(db).await?;
    sqlx::query("UPDATE zones SET icon = NULL, updated_at = updated_at + 1 WHERE icon = ?1").bind(&stored).execute(db).await?;
    if sqlx::query("DELETE FROM generated_icons WHERE id = ?1").bind(id).execute(db).await?.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("icon {id}")));
    }
    Ok(())
}

// ─── Sources ─────────────────────────────────────────────────────────────────

/// Copy files into a project's folder — making one under the save directory
/// if it has none — and index the folder. Returns how many files were copied.
/// A name already taken in the folder gets " (2)" rather than overwriting.
pub async fn add_sources(
    db: &SqlitePool,
    http: &reqwest::Client,
    app: &tauri::AppHandle,
    project_id: &str,
    paths: &[String],
) -> AppResult<usize> {
    for p in paths {
        if let Some(n) = Path::new(p).file_name() {
            crate::knowledge::check_readable(&n.to_string_lossy()).map_err(AppError::Invalid)?;
        }
    }
    let dir = source_dir(db, app, project_id).await?;

    let mut copied = Vec::new();
    for p in paths {
        let src = PathBuf::from(p);
        let Some(file_name) = src.file_name() else { continue };
        if !src.is_file() {
            continue;
        }
        if dir.join(file_name) == src {
            continue;
        }
        let failed = |e: std::io::Error| AppError::Invalid(format!("couldn't copy {}: {e}", src.display()));
        // Read only to compare it with one of the same name.
        let bytes = if dir.join(file_name).exists() { std::fs::read(&src).map_err(failed)? } else { vec![] };
        let dest = free_name(&dir, file_name, &bytes);
        // The same file added again: it is there already (and may be `src` under another path).
        if !dest.exists() {
            std::fs::copy(&src, &dest).map_err(failed)?;
        }
        copied.push(dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    }
    index_sources(db, http, project_id, &copied).await?;
    Ok(copied.len())
}

/// Fetch a web page (readable text, as `smart_fetch` reads it), save it as a
/// Markdown file in the project's folder with its link and date at the top,
/// and index the folder. Returns the file's name.
pub async fn add_url_source(
    db: &SqlitePool,
    http: &reqwest::Client,
    app: &tauri::AppHandle,
    project_id: &str,
    url: &str,
) -> AppResult<String> {
    let url = url.trim();
    if !crate::tools::web_util::is_http_link(url) {
        return Err(AppError::Invalid("give a link starting with http:// or https://".into()));
    }
    let dir = source_dir(db, app, project_id).await?;
    let page = crate::tools::web_util::fetch_and_render(url, None, 200_000, false, false)
        .await
        .map_err(|e| AppError::Invalid(format!("couldn't fetch {url}: {e}")))?;
    if page.content.trim().is_empty() || page.content == crate::tools::web_util::NO_TEXT {
        return Err(AppError::Invalid(format!(
            "Nothing was saved: {url} has no readable text (it may build its content with JavaScript)"
        )));
    }
    let title = page.title.trim();
    // The same link again refreshes its file rather than saving a copy.
    let dest = saved_from(&dir, url).unwrap_or_else(|| {
        let name = if title.is_empty() { page_name(url) } else { slug(title) };
        free_name(&dir, std::ffi::OsStr::new(&format!("{name}.md")), &[])
    });
    let content = page.content.trim();
    let heading = format!("# {}", if title.is_empty() { url } else { title });
    // The page's own text usually opens with its title already.
    let content = content.strip_prefix(heading.as_str()).map(str::trim_start).unwrap_or(content);
    let body = format!("{heading}\n\nSource: {url}\nSaved: {}\n\n{content}\n", chrono::Local::now().format("%Y-%m-%d"));
    crate::util::atomic::write(&dest, body.as_bytes()).map_err(|e| AppError::Invalid(format!("couldn't write {}: {e}", dest.display())))?;
    let name = dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    index_sources(db, http, project_id, std::slice::from_ref(&name)).await?;
    Ok(name)
}

/// A link as compared: scheme and host lowercased, default port, fragment and
/// a trailing slash dropped. Anything that does not parse compares as given.
fn normal_url(u: &str) -> String {
    match url::Url::parse(u.trim()) {
        Ok(mut p) => {
            p.set_fragment(None);
            let path = p.path().trim_end_matches('/').to_string();
            p.set_path(&path);
            p.to_string().trim_end_matches('/').to_string()
        }
        Err(_) => u.trim().to_string(),
    }
}

/// The Markdown file in `dir` already saved from this link: its `Source:` line with the app's `Saved:` line under it. A
/// note of the user's own that only names the link is not one.
fn saved_from(dir: &Path, url: &str) -> Option<PathBuf> {
    let want = normal_url(url);
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        p.extension().is_some_and(|e| e == "md")
            && std::fs::read_to_string(p).ok().is_some_and(|t| {
                let top: Vec<&str> = t.lines().take(6).collect();
                top.windows(2).any(|l| l[1].starts_with("Saved: ") && l[0].strip_prefix("Source: ").is_some_and(|s| normal_url(s) == want))
            })
    })
}

/// A file name for a page with no title: the last part of its path without
/// its extension ("…/notes/tides.html" → "tides"), else its host.
fn page_name(u: &str) -> String {
    let Ok(p) = url::Url::parse(u) else { return slug(u) };
    let last = p.path_segments().and_then(|s| s.filter(|s| !s.is_empty()).last()).unwrap_or("");
    let last = crate::tools::web_util::percent_decode(last);
    let stem = Path::new(&last).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    slug(if stem.trim().is_empty() { p.host_str().unwrap_or(u) } else { &stem })
}

/// A file name from a page title: lowercase words joined by dashes, at most 60 characters.
fn slug(s: &str) -> String {
    // The shared rule keeps a word's marks: split at anything not a letter, "क्षत्रिय" came out in pieces.
    let words: Vec<String> = crate::util::names::slug(s, 200)
        .split('-')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let mut out = String::new();
    for w in words {
        if out.chars().count() + w.chars().count() + 1 > 60 {
            break;
        }
        if !out.is_empty() {
            out.push('-');
        }
        out.push_str(&w);
    }
    if out.is_empty() { "page".into() } else { plain(&out).into_owned() }
}

/// `name` in `dir`, or "name (2).ext" and on if it is taken by something else: nothing is
/// overwritten, and a file that already holds `bytes` is that file, not a second copy.
fn free_name(dir: &Path, name: &std::ffi::OsStr, bytes: &[u8]) -> PathBuf {
    let first = dir.join(name);
    let (stem, ext) = (
        first.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
        first.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default(),
    );
    let mut dest = first;
    let mut n = 2;
    while dest.exists() && (bytes.is_empty() || !std::fs::read(&dest).is_ok_and(|b| b == bytes)) {
        dest = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    dest
}

/// Where an upload goes: under its name as every system takes it (a long one is cut), unless that very file is there under its
/// whole name, as one added on this computer is.
fn upload_dest(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let whole = dir.join(name);
    if crate::util::names::is_plain_path(name) && std::fs::read(&whole).is_ok_and(|b| b == bytes) {
        return whole;
    }
    free_name(dir, plain(name).as_ref().as_ref(), bytes)
}

/// The project's folder, made under the save directory if it has none.
async fn source_dir(db: &SqlitePool, app: &tauri::AppHandle, project_id: &str) -> AppResult<PathBuf> {
    let project = load_project(db, project_id).await?;
    let dir = match project.directory.as_deref().filter(|d| !d.trim().is_empty()) {
        Some(d) => PathBuf::from(d),
        None => {
            let dir = unique_dir(&projects_root(db, app).await?, &project.name);
            sqlx::query("UPDATE projects SET directory = ?1, updated_at = ?2 WHERE id = ?3")
                .bind(dir.to_string_lossy().to_string())
                .bind(now_ts())
                .bind(project_id)
                .execute(db)
                .await?;
            dir
        }
    };
    std::fs::create_dir_all(&dir)
        .map_err(|e| AppError::Invalid(format!("couldn't create {}: {e}", dir.display())))?;
    Ok(dir)
}

/// Index the folder, giving a project with no embedding model the default one
/// when there is one; without, the files are indexed for search by words.
/// A file just `added` that the index could not take is an error, so the
/// caller is not told it was indexed.
async fn index_sources(db: &SqlitePool, http: &reqwest::Client, project_id: &str, added: &[String]) -> AppResult<()> {
    let project = load_project(db, project_id).await?;
    // A project made before a model was set up globally inherits it now.
    if project.kb_provider_id.is_none() || project.kb_embedding_model.is_none() {
        let (provider, model) = crate::knowledge::default_embedding_config(db).await;
        if provider.is_some() && model.is_some() {
            sqlx::query("UPDATE projects SET kb_provider_id = ?1, kb_embedding_model = ?2 WHERE id = ?3")
                .bind(&provider)
                .bind(&model)
                .bind(project_id)
                .execute(db)
                .await?;
        }
    }
    crate::knowledge::let_back(db, project_id, Some(added)).await?; // added again: it is wanted
    let summary = crate::knowledge::index_project(db, http, project_id).await?;
    crate::knowledge::watcher::resync().await;
    let mut failed = failures_of(&summary.errors, added);
    // Empty, ignored or over the size limit: the run passes it by without a word.
    for name in added {
        let read: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM kb_documents WHERE project_id = ?1 AND path = ?2)")
            .bind(project_id)
            .bind(name)
            .fetch_one(db)
            .await?;
        if !read && failures_of(&failed, std::slice::from_ref(name)).is_empty() {
            failed.push(format!("{name}: nothing in it can be searched (empty, not text, ignored by the folder, or over 2 MB)"));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(AppError::Invalid(format!("Added, but not indexed: {}", failed.join("; "))))
    }
}

/// The index run's errors that are about the files just added (each error
/// starts with its file's path, and added files sit at the top of the folder).
fn failures_of(errors: &[String], added: &[String]) -> Vec<String> {
    errors
        .iter()
        .filter(|e| added.iter().any(|n| e.strip_prefix(n.as_str()).is_some_and(|r| r.starts_with(": "))))
        .cloned()
        .collect()
}

/// A file sent by value: what the HTTP API adds, since a caller cannot name a
/// path on this machine the way the file dialog does.
pub struct SourceUpload {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Save uploaded files into the project's folder (a taken name gets " (2)") and
/// index it. Returns the saved names.
pub async fn add_uploaded_sources(
    db: &SqlitePool,
    http: &reqwest::Client,
    app: &tauri::AppHandle,
    project_id: &str,
    files: Vec<SourceUpload>,
) -> AppResult<Vec<String>> {
    let mut named = Vec::new();
    for f in files {
        let Some(name) = Path::new(&f.name).file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return Err(AppError::Invalid(format!("\"{}\" is not a file name", f.name)));
        };
        crate::knowledge::check_readable(&plain(&name)).map_err(AppError::Invalid)?;
        named.push((name, f.bytes));
    }
    if named.is_empty() {
        return Err(AppError::Invalid("send at least one file".into()));
    }
    let dir = source_dir(db, app, project_id).await?;
    let mut saved = Vec::new();
    for (name, bytes) in named {
        let dest = upload_dest(&dir, &name, &bytes);
        if !dest.exists() {
            std::fs::write(&dest, bytes)
                .map_err(|e| AppError::Invalid(format!("couldn't save {}: {e}", dest.display())))?;
        }
        saved.push(dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    }
    index_sources(db, http, project_id, &saved).await?;
    Ok(saved)
}

/// One source as the API lists it: an indexed file, and the link it was saved from, if any.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub link: Option<String>,
    pub chunk_count: i64,
    pub status: String,
    pub error: Option<String>,
    pub indexed_at: i64,
}

fn link_in(path: &Path) -> Option<String> {
    if path.extension().is_none_or(|e| e != "md") {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    text.lines().take(6).find_map(|l| l.strip_prefix("Source: ")).map(|s| s.trim().to_string())
}

/// The project's sources: what its index holds, newest first.
pub async fn list_sources(db: &SqlitePool, project_id: &str) -> AppResult<Vec<SourceInfo>> {
    let project = load_project(db, project_id).await?;
    let dir = project.directory.as_deref().filter(|d| !d.trim().is_empty()).map(PathBuf::from);
    let rows: Vec<(String, String, i64, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT id, path, chunk_count, status, error, indexed_at FROM kb_documents
         WHERE project_id = ?1 AND status <> 'removed' ORDER BY indexed_at DESC, path ASC",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, chunk_count, status, error, indexed_at)| SourceInfo {
            link: dir.as_ref().and_then(|d| link_in(&d.join(&name))),
            id, name, chunk_count, status, error, indexed_at,
        })
        .collect())
}

/// Take a source out of the index. In a study project, whose folder the app made
/// for its sources, the file goes too (else the next index would bring it back);
/// in any other project the folder is the user's own and its files stay.
/// Returns whether the file was deleted.
pub async fn remove_source(db: &SqlitePool, project_id: &str, document_id: &str) -> AppResult<bool> {
    let project = load_project(db, project_id).await?;
    let path: Option<String> = sqlx::query_scalar("SELECT path FROM kb_documents WHERE id = ?1 AND project_id = ?2 AND status <> 'removed'")
        .bind(document_id)
        .bind(project_id)
        .fetch_optional(db)
        .await?;
    let path = path.ok_or_else(|| AppError::NotFound(format!("source {document_id}")))?;
    let mut deleted = false;
    if project.study_mode {
        if let Some(dir) = project.directory.as_deref().filter(|d| !d.trim().is_empty()) {
            // A stored path is relative to the folder; one that climbs out of it is never touched.
            let file = Path::new(dir).join(&path);
            let inside = file.canonicalize().ok().zip(Path::new(dir).canonicalize().ok()).is_some_and(|(f, d)| f.starts_with(d));
            deleted = inside && std::fs::remove_file(&file).is_ok();
        }
    }
    if deleted {
        sqlx::query("DELETE FROM kb_documents WHERE id = ?1").bind(document_id).execute(db).await?;
    } else {
        crate::knowledge::leave_out(db, document_id).await?;
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_link_finds_its_file_and_an_untitled_page_is_named_by_its_path() {
        assert_eq!(normal_url("HTTPS://Example.com:443/a/b/#top"), "https://example.com/a/b");
        assert_eq!(normal_url("https://example.com"), normal_url("https://example.com/"));
        assert_ne!(normal_url("https://example.com/a?x=1"), normal_url("https://example.com/a?x=2"));
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tides.md"), "# Tides\n\nSource: https://example.com/tides\nSaved: 2026-12-05\n\nText").unwrap();
        std::fs::write(dir.path().join("other.md"), "# Other\n\nSource: https://example.com/other\n").unwrap();
        assert_eq!(saved_from(dir.path(), "https://EXAMPLE.com/tides/#x"), Some(dir.path().join("tides.md")));
        assert_eq!(saved_from(dir.path(), "https://example.com/tide"), None);
        assert_eq!(saved_from(dir.path(), "https://example.com/other"), None, "the user's own note about that page is not the app's to write over");

        assert_eq!(page_name("http://127.0.0.1:8897/doc.pdf"), "doc");
        assert_eq!(page_name("https://example.com/notes/Caf%C3%A9%20menu.html?x=1"), "café-menu");
        assert_eq!(page_name("https://example.com/"), "example-com");
    }

    #[test]
    fn only_the_added_files_failures_are_reported() {
        let errors = vec![
            "big.pdf: too large to index (2.6 MB; the limit is 2 MB)".to_string(),
            "old scan.pdf: no text could be read".to_string(),
            "big.pdf.md: x".to_string(),
        ];
        assert_eq!(failures_of(&errors, &["big.pdf".into(), "fine.md".into()]), [errors[0].clone()]);
        assert!(failures_of(&errors, &["fine.md".into()]).is_empty());
    }

    #[test]
    fn a_page_is_saved_under_its_title_without_overwriting() {
        assert_eq!(slug("Tides — Why the Bay of Fundy's are 16 m!"), "tides-why-the-bay-of-fundy-s-are-16-m");
        assert_eq!((slug("…"), slug("Con")), ("page".to_string(), "_con".to_string()));
        assert!(slug(&"word ".repeat(40)).len() <= 60);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tides.md"), "x").unwrap();
        assert_eq!(free_name(dir.path(), "tides.md".as_ref(), b"y"), dir.path().join("tides (2).md"));
        assert_eq!(free_name(dir.path(), "new.md".as_ref(), b"y"), dir.path().join("new.md"));
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn identity_keeps_only_offered_icons_and_colours() {
        let icons = s(&["BookOpen", "Brain"]);
        let colors = s(&["#3b82f6"]);
        let id = parse_identity(
            "<think>hmm</think>Sure: {\"name\": \"Signals and Systems.\", \"icon\": \"bookopen\", \"color\": \"#ff00ff\"}",
            &icons,
            &colors,
        );
        assert_eq!(id.name.as_deref(), Some("Signals and Systems"));
        assert_eq!(id.icon.as_deref(), Some("BookOpen"));
        assert_eq!(id.color, None, "a colour that was not offered is dropped");
        assert_eq!(parse_identity("no json here", &icons, &colors), Identity::default());
    }

    #[test]
    fn fallback_and_folder_names_are_usable() {
        assert_eq!(fallback_name("help me learn   laplace transforms for my exam", false), "Help me learn laplace transforms");
        assert_eq!(fallback_name("  ", true), "Study project");
        assert_eq!(folder_name("C++: a/b? notes."), "C++ a b notes");
        assert_eq!(folder_name("..."), "Project");
    }

    #[test]
    fn a_plain_icon_is_kept_and_given_its_namespace() {
        let out = sanitize_svg("Here you go:\n<svg viewBox=\"0 0 24 24\"><path d=\"M2 2h20v20H2z\"/></svg>\nDone.").unwrap();
        assert!(out.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(out.ends_with("</svg>"));
    }

    #[test]
    fn anything_that_could_run_or_load_is_refused() {
        for bad in [
            "<svg><script>alert(1)</script></svg>",
            "<svg onload=\"x()\"><path d=\"\"/></svg>",
            "<svg><foreignObject><div/></foreignObject></svg>",
            "<svg><image href=\"http://x/y.png\"/></svg>",
            "<svg><use href=\"http://x/y.svg#a\"/></svg>",
            "<svg><path style=\"fill:url(http://x)\"/></svg>",
            "<svg><a href=\"javascript:x()\"><path/></a></svg>",
            "<svg><text>hi</text></svg>",
            "no svg at all",
        ] {
            assert!(sanitize_svg(bad).is_none(), "kept: {bad}");
        }
        assert!(sanitize_svg("<svg><defs><clipPath id=\"c\"/></defs><use href=\"#c\"/></svg>").is_some());
    }

    async fn memory_db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON").execute(&db).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        db
    }

    #[tokio::test]
    async fn sources_list_with_their_link_and_leave_with_their_file_only_in_a_study_project() {
        let db = memory_db().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tides.md"), "# Tides\n\nSource: https://example.com/tides\n\nText").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "hello").unwrap();
        for (id, study) in [("study", 1), ("code", 0)] {
            sqlx::query("INSERT INTO projects (id, name, directory, study_mode, created_at, updated_at) VALUES (?1, ?1, ?2, ?3, 0, 0)")
                .bind(id).bind(dir.path().to_string_lossy().to_string()).bind(study).execute(&db).await.unwrap();
            for (n, f) in [("a", "tides.md"), ("b", "notes.txt")] {
                sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at) VALUES (?1, ?2, ?3, ?3, 'h', 0)")
                    .bind(format!("{id}-{n}")).bind(id).bind(f).execute(&db).await.unwrap();
            }
        }
        let listed = list_sources(&db, "study").await.unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed.iter().find(|s| s.name == "tides.md").unwrap().link.as_deref(), Some("https://example.com/tides"));
        assert_eq!(listed.iter().find(|s| s.name == "notes.txt").unwrap().link, None);

        // Not this project's document: 404 and nothing touched.
        assert!(matches!(remove_source(&db, "study", "code-b").await, Err(AppError::NotFound(_))));
        assert!(dir.path().join("notes.txt").exists());
        // A project of the user's own keeps the file.
        assert!(!remove_source(&db, "code", "code-b").await.unwrap());
        assert!(dir.path().join("notes.txt").exists());
        assert_eq!(list_sources(&db, "code").await.unwrap().len(), 1);
        // A study project's source takes its file.
        assert!(remove_source(&db, "study", "study-b").await.unwrap());
        assert!(!dir.path().join("notes.txt").exists());
        assert_eq!(list_sources(&db, "study").await.unwrap().len(), 1);
    }

    /// Naming a project takes a model's turn; what the user calls it meanwhile stays.
    #[tokio::test]
    async fn a_project_keeps_what_the_user_chose_while_it_was_being_named() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'New project', 1, 1)").execute(&db).await.unwrap();
        let was = load_project(&db, "p").await.unwrap();
        sqlx::query("UPDATE projects SET name = 'Mine', accent_color = '#112233' WHERE id = 'p'").execute(&db).await.unwrap();
        let model = Identity { name: None, icon: Some("Code".into()), color: Some("#445566".into()) };
        store_identity(&db, &was, "Garden Planner", &model).await.unwrap();
        let now = load_project(&db, "p").await.unwrap();
        assert_eq!((now.name.as_str(), now.icon.as_deref(), now.accent_color.as_deref()), ("Mine", Some("Code"), Some("#112233")));
        store_identity(&db, &now, "Garden Planner", &model).await.unwrap();
        let now = load_project(&db, "p").await.unwrap();
        assert_eq!((now.name.as_str(), now.accent_color.as_deref()), ("Garden Planner", Some("#445566")));
        // And the icon picked while one was being drawn.
        wear_icon(&db, &was, "drawn").await.unwrap();
        assert_eq!(load_project(&db, "p").await.unwrap().icon.as_deref(), Some("Code"));
        wear_icon(&db, &now, "drawn").await.unwrap();
        assert_eq!(load_project(&db, "p").await.unwrap().icon.as_deref(), Some("gen:drawn"));
    }

    #[test]
    fn the_same_file_added_again_takes_its_own_place() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "one").unwrap();
        let name = std::ffi::OsStr::new("a.md");
        assert_eq!(free_name(dir.path(), name, b"one"), dir.path().join("a.md"));
        assert_eq!(free_name(dir.path(), name, b"two"), dir.path().join("a (2).md"), "nothing is overwritten");
        // A long name too: uploaded twice, or uploaded after it was added on this computer under its whole name.
        let long = format!("{}.md", "議".repeat(80));
        let cut = upload_dest(dir.path(), &long, b"one");
        assert_ne!(cut, dir.path().join(&long));
        std::fs::write(&cut, "one").unwrap();
        assert_eq!(upload_dest(dir.path(), &long, b"one"), cut);
        std::fs::write(dir.path().join(&long), "two").unwrap();
        assert_eq!(upload_dest(dir.path(), &long, b"two"), dir.path().join(&long));
        assert_ne!(upload_dest(dir.path(), &long, b"three"), cut, "nothing is overwritten");
    }

    #[tokio::test]
    async fn an_added_file_that_cannot_be_searched_is_said_so() {
        let dir = tempfile::tempdir().unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES ('p', 'p', ?1, 0, 0)")
            .bind(dir.path().to_string_lossy().to_string()).execute(&db).await.unwrap();
        std::fs::write(dir.path().join("ok.md"), "text").unwrap();
        std::fs::write(dir.path().join("empty.md"), "").unwrap();
        std::fs::write(dir.path().join("big.txt"), "x ".repeat(1_100_000)).unwrap();
        let http = reqwest::Client::new();
        index_sources(&db, &http, "p", &["ok.md".into()]).await.unwrap();
        for name in ["empty.md", "big.txt"] {
            let e = index_sources(&db, &http, "p", &[name.into()]).await.unwrap_err().to_string();
            assert!(e.contains(name), "{e}");
        }
    }
}
