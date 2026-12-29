//! Packs (sharing phase 1, docs/PACKS.md): zones, skills, MCP servers, saved
//! runs, automations and boards in one JSON file a friend can install.
//!
//! - An export never carries keys, tokens, secrets or paths under someone's
//!   home folder: MCP env and header values are blanked (names kept, so the
//!   preview can say what to fill in), a zone's provider and model are left
//!   out, and every string goes through [`scrub`].
//! - An install mints new ids, so installing twice gives two copies and never
//!   overwrites anything. A name already taken here gets " (2)" (a skill
//!   "-2"); the preview says so before anything is written.
//! - Per the user's decision (DECISIONS.md, 12 Dec): the preview shows what a
//!   pack brings (MCP servers, scripts, skills, prompts) but nothing blocks on
//!   a prompt, and skills arrive switched on.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, State};

use super::library_source::{said, words};
use crate::api::credentials::{mask_command, mask_url, HIDDEN};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::util::names::{is_plain_path, plain};

pub const PACK_KIND: &str = "multizone.pack";
pub const PACK_VERSION: i64 = 1;
/// Files of a folder skill a pack carries: text only, and not a whole repo.
const MAX_SKILL_FILES: usize = 100;

/// What to put in a pack, by id (folder skills by name). A zone brings the MCP
/// servers its tools use; a saved run and an automation bring their zones.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PackSelection {
    pub name: Option<String>,
    pub description: Option<String>,
    pub zone_ids: Vec<String>,
    pub skill_ids: Vec<String>,
    pub skill_folders: Vec<String>,
    pub mcp_server_ids: Vec<String>,
    pub saved_run_ids: Vec<String>,
    pub trigger_ids: Vec<String>,
    pub board_ids: Vec<String>,
}

// ─── Stripping ───────────────────────────────────────────────────────────────

/// A path inside someone's home folder: `/Users/ann`, `/home/ann`, `C:\Users\ann`.
static HOME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?:/Users|/home)/[^/\s"'`]+|[A-Za-z]:\\+Users\\+(?:[^\\/:"'`\r\n]{1,60}(\\)|[^\\\s"'`]+)"#).unwrap());
/// Strings that look like a credential on their own.
pub(crate) static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[abprs]-[A-Za-z0-9-]{10,}",
        r"|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{30,}|glpat-[A-Za-z0-9_-]{16,}",
        r"|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
        r"|(?i:bearer|basic)\s+[A-Za-z0-9._~+/=-]{12,})",
    ))
    .unwrap()
});
/// `?api_key=…` and friends in a URL: the value goes, the name stays.
pub(crate) static QUERY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)([?&#](?:[\w.-]*(?:api[_-]?key|access[_-]?key|token|secret|password|passwd)|key|auth|authorization|sig|signature|pat)=)[^&#\s"']+"#).unwrap()
});
/// A key whose value is a secret, as a JSON field or inside JSON held as text.
const SECRET_KEY: &str = r"(?:[A-Za-z_-]*(?:api[_-]?key|secret|password|passwd|credential|private[_-]?key|access[_-]?token|auth[_-]?token|refresh[_-]?token)[A-Za-z_-]*|token|authorization|apikey)";
static SECRET_FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("(?i)^{SECRET_KEY}$")).unwrap());
static SECRET_FIELD_IN_TEXT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r#"(?i)("{SECRET_KEY}"\s*:\s*")(?:\\.|[^"\\])*(")"#)).unwrap());

/// One string with secrets and home paths taken out. A `data:` URL (a board's
/// image) is left alone: it is pixels, and a regex over megabytes of base64 is
/// slow for nothing.
pub fn scrub_text(s: &str) -> String {
    if s.starts_with("data:") {
        return s.to_string();
    }
    let s = HOME.replace_all(s, "~${1}");
    let s = SECRET.replace_all(&s, "[removed]");
    let s = QUERY.replace_all(&s, "${1}");
    SECRET_FIELD_IN_TEXT.replace_all(&s, "${1}${2}").into_owned()
}

/// Every string in `v` through [`scrub_text`], and a field named like a secret
/// (`apiKey`, `token`, `password`, …) blanked.
pub fn scrub(v: &mut Value) {
    match v {
        Value::String(s) => *s = scrub_text(s),
        Value::Array(a) => a.iter_mut().for_each(scrub),
        Value::Object(o) => {
            for (k, val) in o.iter_mut() {
                if SECRET_FIELD.is_match(k) && val.is_string() {
                    *val = json!("");
                } else {
                    scrub(val);
                }
            }
        }
        _ => {}
    }
}

/// What stands where [`without_keys`] took a key out.
pub(super) const REMOVED: &str = "[removed]";

/// A command line or an address as a shared file holds it, through its mask in `api::credentials`.
pub(super) fn without_keys(mask: fn(&str) -> String, s: &str) -> String {
    mask(s).replace(HIDDEN, REMOVED)
}

/// The parts of an MCP server a key can be typed into, each with its mask.
pub(super) const TYPED: [(&str, fn(&str) -> String); 2] = [("command", mask_command), ("url", mask_url)];

/// An MCP server without the keys typed in its command line and address.
pub(super) fn strip_server(s: &mut Value) {
    for (k, mask) in TYPED {
        if let Some(t) = s[k].as_str().map(|t| without_keys(mask, t)) {
            s[k] = json!(t);
        }
    }
}

// ─── Names ───────────────────────────────────────────────────────────────────

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// `name`, or the first of "name (2)", "name (3)", … (`name-2` for a skill,
/// which is typed as `/name`) not in `taken` (normalised names). Takes it.
pub fn unique_name(name: &str, taken: &mut HashSet<String>, dash: bool) -> String {
    let name = name.trim();
    let name = if name.is_empty() { "Untitled" } else { name };
    let mut out = name.to_string();
    let mut n = 2;
    while taken.contains(&norm(&out)) {
        out = if dash { format!("{name}-{n}") } else { format!("{name} ({n})") };
        n += 1;
    }
    taken.insert(norm(&out));
    out
}

/// A folder name for a skill: letters and digits of any script, `-` and `_` only.
fn slug(name: &str) -> String {
    static NOT_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{M}\p{N}_-]\p{M}*").unwrap());
    let s = NOT_NAME.replace_all(name, "-");
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "skill".into() } else { plain(&s).into_owned() }
}

/// A relative path inside a skill folder, or `None` for anything but plain names with `/` between them.
pub(super) fn safe_rel(rel: &str) -> Option<&str> {
    is_plain_path(rel).then_some(rel)
}

pub(super) fn is_script(rel: &str) -> bool {
    let rel = rel.to_lowercase();
    rel.starts_with("scripts/")
        || [
            ".sh", ".bash", ".zsh", ".command", ".py", ".js", ".mjs", ".cjs", ".ts", ".rb", ".pl", ".ps1", ".psm1", ".bat", ".cmd", ".exe", ".com", ".vbs", ".vbe",
            ".jse", ".wsf", ".hta",
        ]
        .iter()
        .any(|e| rel.ends_with(e))
}

pub(super) fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

/// MCP short ids a zone's tool list names (`mcp__<short>__tool`).
fn mcp_shorts(tools_json: &str) -> HashSet<String> {
    serde_json::from_str::<Vec<String>>(tools_json)
        .unwrap_or_default()
        .iter()
        .filter_map(|t| crate::mcp::parse_qualified(t).map(|(s, _)| s))
        .collect()
}

// ─── Export ──────────────────────────────────────────────────────────────────

/// The pack for `sel`, already stripped.
pub async fn build(db: &SqlitePool, sel: &PackSelection, app_version: Option<String>) -> AppResult<Value> {
    let mut pack = unstripped(db, sel, app_version).await?;
    pack["boards"].as_array_mut().into_iter().flatten().for_each(drawing_only);
    scrub(&mut pack);
    pack["mcpServers"].as_array_mut().into_iter().flatten().for_each(strip_server);
    Ok(pack)
}

/// A pack's board is its drawing, going out and coming in: what a board's guest may see (`share::for_others`), without the
/// cards of its owner's chats, goals, windows and the like, and with no arrow connected. `leftOut` says how many cards that was.
fn drawing_only(b: &mut Value) {
    use crate::remote::share::{for_others, is_card};
    let Some(items) = b["items"].as_array_mut() else { return };
    let had = items.len();
    *items = items.iter().filter(|i| !is_card(i)).filter_map(for_others).collect();
    crate::handover::gate(&Value::Null, items);
    let gone = (had - items.len()) as u64;
    if gone > 0 {
        b["leftOut"] = json!(b["leftOut"].as_u64().unwrap_or(0).saturating_add(gone));
    }
}

/// A folder skill's files as a pack carries them. Text only: a picture turned into text would arrive broken.
/// Nor a name no pack may hold: the whole pack would be refused where it is installed.
fn folder_files(dir: &Path) -> Map<String, Value> {
    let rels = crate::skillpacks::list_files(dir).into_iter().filter(|r| safe_rel(r).is_some()).take(MAX_SKILL_FILES);
    rels.filter_map(|rel| {
        let text = String::from_utf8(crate::skillpacks::read_bytes(dir, &rel).ok()?).ok()?;
        Some((rel, json!(text)))
    })
    .collect()
}

/// A board as a pack carries it.
pub(super) fn board_item(b: &super::boards::Board) -> Value {
    json!({ "id": b.id, "title": b.title, "items": b.items, "paper": b.paper, "paperColor": b.paper_color,
            "touch": b.touch, "pressure": b.pressure, "unit": b.unit, "scale": b.scale, "pages": b.pages })
}

/// [`build`] before [`scrub`]: only to see whether something here was changed (a path the user put in counts), never to share.
pub(super) async fn unstripped(db: &SqlitePool, sel: &PackSelection, app_version: Option<String>) -> AppResult<Value> {
    let mut zone_ids: Vec<String> = sel.zone_ids.clone();
    let runs: Vec<crate::runs::SavedRun> = sqlx::query_as(&format!("SELECT {} FROM saved_runs", crate::commands::runs::RUN_COLS))
        .fetch_all(db)
        .await?
        .into_iter()
        .filter(|r: &crate::runs::SavedRun| sel.saved_run_ids.contains(&r.id))
        .collect();
    for r in &runs {
        if let Some(z) = r.zone_id.clone().filter(|z| !zone_ids.contains(z)) {
            zone_ids.push(z);
        }
    }
    let mut automations = Vec::new();
    for id in &sel.trigger_ids {
        let t = crate::triggers::get_row(db, id).await?.ok_or_else(|| AppError::NotFound(format!("trigger {id}")))?;
        automations.push(crate::triggers::for_pack(&t));
    }
    for z in automations.iter().flat_map(crate::triggers::zones_of) {
        if !zone_ids.contains(&z) {
            zone_ids.push(z);
        }
    }
    let zones: Vec<crate::db::models::Zone> =
        sqlx::query_as(&format!("SELECT {} FROM zones WHERE chat_id IS NULL ORDER BY name", crate::db::models::ZONE_COLS)).fetch_all(db).await?;
    let zones: Vec<_> = zones.into_iter().filter(|z| zone_ids.contains(&z.id)).collect();
    let used: HashSet<String> = zones.iter().flat_map(|z| mcp_shorts(&z.tools_enabled)).collect();
    let servers: Vec<crate::db::models::McpServer> =
        sqlx::query_as(&format!("SELECT {} FROM mcp_servers ORDER BY name", crate::mcp::SERVER_COLS)).fetch_all(db).await?;
    let servers: Vec<Value> = servers
        .into_iter()
        .filter(|s| sel.mcp_server_ids.contains(&s.id) || used.contains(&crate::mcp::short_id(&s.id)))
        .map(|s| {
            json!({ "id": s.id, "name": s.name, "transport": s.transport, "command": s.command, "url": s.url,
                    "env": super::settings_bundle::blank_values(s.env.as_deref()),
                    "headers": super::settings_bundle::blank_values(s.headers.as_deref()),
                    "catalogId": s.catalog_id })
        })
        .collect();
    let zones: Vec<Value> = zones
        .into_iter()
        .map(|z| {
            let mut v = serde_json::to_value(z).unwrap_or_default();
            if let Some(m) = v.as_object_mut() {
                // Which provider and model is this machine's business, not the friend's.
                for k in ["providerId", "model", "fallbackZoneId", "libraryEntryId", "createdAt", "updatedAt"] {
                    m.remove(k);
                }
                if let Some(tc) = m.get("toolConfig").and_then(Value::as_str).map(without_machine_keys) {
                    m.insert("toolConfig".into(), json!(tc));
                }
            }
            v
        })
        .collect();
    let skills: Vec<(String, String, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT id, name, description, content FROM skills ORDER BY name").fetch_all(db).await?;
    let skills: Vec<Value> = skills
        .into_iter()
        .filter(|s| sel.skill_ids.contains(&s.0))
        .map(|(id, name, description, content)| json!({ "id": id, "name": name, "description": description, "content": content }))
        .collect();
    let mut folders = Vec::new();
    if !sel.skill_folders.is_empty() {
        for p in crate::skillpacks::discover(db).await {
            if !sel.skill_folders.iter().any(|n| n.eq_ignore_ascii_case(&p.name)) {
                continue;
            }
            let dir = Path::new(&p.dir);
            folders.push(json!({ "name": p.name, "description": p.description, "files": folder_files(dir) }));
        }
    }
    let saved_runs: Vec<Value> = runs
        .iter()
        .map(|r| json!({ "id": r.id, "name": r.name, "description": r.description, "template": r.template,
                         "params": r.params(), "zoneId": r.zone_id }))
        .collect();
    let mut boards = Vec::new();
    for id in &sel.board_ids {
        boards.push(board_item(&super::boards::get(db, id).await?));
    }
    let first = zones.first().or(skills.first()).or(folders.first()).or(saved_runs.first()).or(automations.first()).or(servers.first());
    let fallback = first
        .map(|v| str_of(v, "name").to_string())
        .or(boards.first().map(|b| str_of(b, "title").to_string()))
        .unwrap_or_else(|| "Pack".into());
    Ok(json!({
        "kind": PACK_KIND,
        "version": PACK_VERSION,
        "name": sel.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or(fallback),
        "description": sel.description,
        "exportedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "appVersion": app_version,
        "zones": zones,
        "skills": skills,
        "skillFolders": folders,
        "mcpServers": servers,
        "savedRuns": saved_runs,
        "automations": automations,
        "boards": boards,
    }))
}

// ─── Install ─────────────────────────────────────────────────────────────────

const LISTS: [&str; 7] = ["zones", "skills", "skillFolders", "mcpServers", "savedRuns", "automations", "boards"];

/// `{pack: …}` or the pack itself; refuses what is not a pack this build reads, and one with a file by anything but a plain name.
pub fn parse(raw: Value) -> AppResult<Value> {
    let raw = match raw {
        Value::Object(mut m) if !m.contains_key("kind") && m.contains_key("pack") => m.remove("pack").unwrap_or_default(),
        other => other,
    };
    let bad = |m: &str| AppError::Invalid(m.to_string());
    let Value::Object(mut p) = raw else { return Err(bad("That file isn't a MultiZone pack.")) };
    if p.get("kind").and_then(Value::as_str) != Some(PACK_KIND) {
        return Err(bad("That file isn't a MultiZone pack."));
    }
    let version = p.get("version").and_then(Value::as_i64).unwrap_or(i64::MAX);
    if version > PACK_VERSION {
        return Err(bad(&format!("That pack was made by a newer MultiZone (format v{version}). Update this install first.")));
    }
    for k in LISTS {
        let list: Vec<Value> = p.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        p.insert(k.into(), Value::Array(list.into_iter().filter(Value::is_object).collect()));
    }
    for s in p["skillFolders"].as_array().into_iter().flatten() {
        if let Some(f) = s["files"].as_object().into_iter().flatten().map(|(f, _)| f).find(|f| safe_rel(f).is_none()) {
            return Err(bad(&format!(
                "That pack can't be used: its skill “{}” has a file named “{}”. A pack may only hold plain file names, such as scripts/run.sh.",
                short(str_of(s, "name"), 80), short(&f.escape_debug().to_string(), 120)
            )));
        }
    }
    for b in p["boards"].as_array_mut().into_iter().flatten() {
        drawing_only(b);
        if let Some(items) = b["items"].as_array_mut() { crate::remote::share::hold_web_pictures(&Value::Null, items); }
    }
    Ok(Value::Object(p))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewItem {
    /// zone | skill | skillFolder | mcpServer | savedRun | automation | board
    pub kind: &'static str,
    pub name: String,
    /// The name it installs under: `name`, or a renamed one when that is taken here.
    pub install_as: String,
    /// One line on what it is: an MCP server's command or URL, a zone's prompt, a run's template…
    pub detail: String,
    /// Env or header names a friend fills in (their values never travel).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// A folder skill's script files.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<String>,
    /// All it says or runs here, whole.
    pub texts: Vec<ItemText>,
}

/// One text of an item: a zone's instructions, a skill's file, a step's prompt.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ItemText {
    pub name: String,
    pub text: String,
}

/// An item's texts as an install writes them, none cut: what to read before it goes in. A field that has no text of its own
/// is a line under "Other settings", also one this app doesn't know: nothing in the file goes unsaid.
pub(super) fn texts(kind: &str, v: &Value) -> Vec<ItemText> {
    let mut out = Vec::new();
    let mut add = |name: String, text: &str| if !text.trim().is_empty() { out.push(ItemText { name, text: text.into() }) };
    match kind {
        "mcpServer" => {
            let (name, runs) = if str_of(v, "transport") == "stdio" { ("Command", "command") } else { ("Address", "url") };
            add(name.into(), str_of(v, runs));
            add("Other settings".into(), &rest(v, Some(&["command", "url"]), |k, v| (k == runs || matches!(k, "id" | "name" | "transport" | "catalogId" | "env" | "headers")) && v.is_string()).join("\n"));
        }
        "zone" => return zone_texts(v, &without_machine_keys(str_of(v, "toolConfig"))),
        "skill" => {
            add("Description".into(), str_of(v, "description"));
            add("Instructions".into(), str_of(v, "content"));
            add("Other settings".into(), &rest(v, Some(&[]), |k, v| matches!(k, "id" | "name" | "description" | "content") && v.is_string()).join("\n"));
        }
        "skillFolder" => {
            let mut files: Vec<_> = v["files"].as_object().into_iter().flatten().take(MAX_SKILL_FILES).collect();
            files.sort_by_key(|(f, _)| (*f != "SKILL.md", !is_script(f)));
            for (file, text) in files { add(file.clone(), text.as_str().unwrap_or_default()); }
            add("Other settings".into(), &rest(v, Some(&[]), |k, v| matches!(k, "id" | "name" | "description") && v.is_string() || k == "files" && v.is_object()).join("\n"));
        }
        "savedRun" => {
            add("Description".into(), str_of(v, "description"));
            add("Prompt".into(), str_of(v, "template"));
            for p in v["params"].as_array().into_iter().flatten() {
                for k in ["label", "description", "default"] { add(format!("Field {}: {k}", str_of(p, "name")), str_of(p, k)); }
                add(format!("Field {}: other settings", str_of(p, "name")), &rest(p, Some(&[]), |k, v| matches!(k, "name" | "label" | "description" | "default") && v.is_string() || k == "required" && v.is_boolean()).join("\n"));
            }
            add("Other settings".into(), &rest(v, Some(&[]), |k, v| matches!(k, "id" | "name" | "description" | "template" | "zoneId") && v.is_string() || k == "params" && v.is_array()).join("\n"));
        }
        "automation" => {
            let config = crate::triggers::pack_config(v);
            let mut wakes = vec![format!("Runs by itself {}", set_off(v))];
            setting_lines("", &v["config"], &config, &mut wakes);
            wakes.extend(crate::triggers::config_problems(str_of(v, "kind"), &config).into_iter().map(|p| format!("It can't be installed like this: {p}")));
            add("What sets it off".into(), &wakes.join("\n"));
            add("Prompt".into(), str_of(v, "prompt"));
            let (steps, junk): (Vec<&Value>, Vec<&Value>) = v["steps"].as_array().into_iter().flatten().partition(|s| s.is_object());
            for (i, s) in steps.into_iter().enumerate() {
                let step = format!("Step {}{}", i + 2, Some(str_of(s, "name")).filter(|n| !n.trim().is_empty()).map(|n| format!(" “{n}”")).unwrap_or_default());
                add(step.clone(), str_of(s, "prompt"));
                add(format!("{step}: what it asks you"), str_of(s, "message"));
                add(format!("{step}: what it asks you first"), str_of(s, "ask"));
                for k in ["text", "question"] { add(format!("{step}: only if"), str_of(&s["if"], k)); }
                let mut more = rest(s, None, |k, v| matches!(k, "id" | "name" | "zoneId" | "prompt" | "message" | "ask") && v.is_string() || k == "if" && v.is_object() || k == "type" && matches!(v.as_str(), Some("run" | "approval")));
                more.extend(rest(&s["if"], None, |k, v| matches!(k, "text" | "question") && v.is_string()).into_iter().map(|l| format!("Only if: {l}")));
                add(format!("{step}: other settings"), &more.join("\n"));
            }
            let mut more = rest(v, Some(&["runName", "maxPerHour", "retries", "backoffSeconds", "dailyCapUsd", "carryOn", "catchUp"]),
                |k, v| matches!(k, "id" | "name" | "kind" | "prompt" | "zoneId") && v.is_string() || k == "config" && v.is_object() || k == "steps" && v.is_array());
            more.extend(junk.into_iter().map(|j| format!("A step that isn't one: {} (left out)", in_words(j))));
            add("Other settings".into(), &more.join("\n"));
        }
        "board" => {
            for (name, words) in board_words(v) { add(name, &words); }
            add("Other settings".into(), &rest(v, Some(&["paperColor"]), |k, v| match k {
                "id" | "title" => v.is_string(),
                "items" | "pages" => v.is_array(),
                "paperColor" => v.as_str().is_some_and(is_drawn),
                _ => matches!(k, "paper" | "touch" | "pressure" | "unit" | "scale" | "leftOut") && !v.is_object() && !v.is_array(),
            }).join("\n"));
        }
        _ => {}
    }
    out
}

/// A zone's [`texts`]; `tool_config` is what of its tool settings an install writes ([`zone_rules`]).
pub(super) fn zone_texts(z: &Value, tool_config: &str) -> Vec<ItemText> {
    let mut out = Vec::new();
    let mut add = |name: String, text: &str| if !text.trim().is_empty() { out.push(ItemText { name, text: text.into() }) };
    add("Instructions".into(), str_of(z, "systemPrompt"));
    let raw = str_of(z, "toolConfig");
    let mut lines = Vec::new();
    match serde_json::from_str::<Value>(raw) {
        Ok(mut config) if config.is_object() => {
            // A zone's own words for its tools go to the model too.
            let told = config.as_object_mut().and_then(|c| c.remove("tool_descriptions")).unwrap_or_default();
            for (tool, words) in told.as_object().into_iter().flatten() {
                add(format!("What it is told about {tool}"), &words.as_str().map_or_else(|| in_words(words), str::to_string));
            }
            if !told.is_object() && !told.is_null() { lines.push(format!("Tool descriptions: {}", in_words(&told))); }
            setting_lines("", &config, &serde_json::from_str(tool_config).unwrap_or_default(), &mut lines);
        }
        Ok(v) if v.is_null() || v == json!([]) => {}
        _ => lines.push(raw.to_string()),
    }
    match serde_json::from_str::<Value>(str_of(z, "toolsEnabled")) {
        Ok(t) => add("Tools".into(), &if t == json!([]) { String::new() } else { in_words(&t) }),
        _ => add("Tools".into(), str_of(z, "toolsEnabled")),
    }
    add("Tool settings".into(), &lines.join("\n"));
    let mut more = rest(z, Some(&["temperature", "maxTokens", "topP", "thinkingEnabled", "thinkingEffort", "includeThinkingInContext", "isLeader"]),
        |k, v| matches!(k, "id" | "name" | "icon" | "accentColor" | "systemPrompt" | "toolsEnabled" | "toolConfig" | "approvals") && v.is_string());
    more.extend(crate::approvals::stricter(None, z["approvals"].as_str()).into_iter().map(|r| format!("A rule of its own: {r}")));
    add("Other settings".into(), &more.join("\n"));
    out
}

/// The fields of `v` that aren't `told` elsewhere, a line each. With `used`, any other one says it is left out.
fn rest(v: &Value, used: Option<&[&str]>, told: impl Fn(&str, &Value) -> bool) -> Vec<String> {
    let wanted: Map<String, Value> = v.as_object().into_iter().flatten().filter(|(k, v)| !told(k, v)).map(|(k, v)| (k.clone(), v.clone())).collect();
    let given = wanted.iter().filter(|(k, _)| used.is_none_or(|u| u.contains(&&k[..]))).map(|(k, v)| (k.clone(), v.clone())).collect();
    let mut out = Vec::new();
    setting_lines("", &Value::Object(wanted), &Value::Object(given), &mut out);
    out
}

/// A line for each setting in `wanted`. One an install doesn't write as it stands there (`given`) says so.
fn setting_lines(at: &str, wanted: &Value, given: &Value, out: &mut Vec<String>) {
    if !wanted.is_object() && !wanted.is_null() { out.push(format!("{} (left out)", in_words(wanted))); }
    for (k, v) in wanted.as_object().into_iter().flatten().filter(|(_, v)| !v.is_null() && *v != "") {
        let path = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
        if v.as_object().is_some_and(|o| !o.is_empty()) {
            setting_lines(&path, v, &given[&k[..]], out);
            continue;
        }
        let said = |v: &Value| match (&path[..], v) {
            ("weekdays", Value::Array(days)) => days.iter().map(|d| d.as_u64().and_then(|d| ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].get(d as usize)).map_or_else(|| in_words(d), |d| d.to_string())).collect::<Vec<_>>().join(", "),
            ("runAt", _) => v.as_i64().and_then(chrono::DateTime::from_timestamp_millis).map_or_else(|| in_words(v), |t| t.with_timezone(&chrono::Local).format("%-d %b %Y, %H:%M").to_string()),
            _ => in_words(v),
        };
        let left = match &given[&k[..]] {
            g if g == v => String::new(),
            Value::Null => " (left out)".into(),
            g => format!(" (it gets: {})", said(g)),
        };
        out.push(format!("{}: {}{left}", label(&path), said(v)));
    }
}

/// What a setting is called: in words where what it does isn't plain from its name.
fn label(path: &str) -> String {
    match path {
        "agents" => "Starts helper agents".into(),
        "ask_user" => "Asks you while it works".into(),
        "bash_max_timeout_secs" => "Longest a command may run, in seconds (0 is no limit)".into(),
        "shell_exec.timeout_secs" => "How long a command may run unless it says, in seconds".into(),
        "code_exec.timeout_secs" => "How long a piece of code may run, in seconds".into(),
        "file_system.allowed_roots" => "Folders its file tools may use besides the project".into(),
        "shell_sandbox_allow" => "Folders its commands may write in besides the project".into(),
        "guestTools" => "Tools for guests in a shared chat".into(),
        "lead" => "Checks in with a stronger model".into(),
        "nudge_ask" => "Is sent on when it only asks to go ahead".into(),
        "research" => "Researches the web for a message".into(),
        "browser_profile" => "Keeps its browser logged in".into(),
        "browser_show_unattended" => "May open its browser window when you aren't there".into(),
        "folder" => "Mail folder".into(),
        "globs" => "Files".into(),
        "path" => "Folder to watch".into(),
        "query" => "Gmail search".into(),
        "public" => "Can be called from the internet".into(),
        "pollMinutes" => "Looks every (minutes)".into(),
        "chatId" => "Goes on in the chat".into(),
        "watchChatId" => "Is given the end of the chat".into(),
        _ => path.split('.').map(|k| if k.len() <= 60 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') { words(k) } else { format!("“{k}”") }).collect::<Vec<_>>().join(": "),
    }
}

/// Any value in words, with nothing in it left out.
fn in_words(v: &Value) -> String {
    let all = |l: Vec<String>| if l.is_empty() { "none".to_string() } else { l.join(", ") };
    match v {
        Value::Array(a) => all(a.iter().map(in_words).collect()),
        Value::Object(o) => all(o.iter().map(|(k, v)| format!("{k} {}", in_words(v))).collect()),
        v => said(v),
    }
}

/// A value the canvas draws with, not words: a colour, or a kind of line, shape or ruling.
fn is_drawn(s: &str) -> bool {
    const KINDS: [&str; 24] = ["", "ink", "paper", "open", "closed", "dot", "none", "back", "cross", "elbow", "hand", "c", "r", "d", "lined", "grid", "dots", "chisel", "line", "arrow", "rect", "ellipse", "diamond", "poly"];
    KINDS.contains(&s) || crate::tools::boards::symbol_size(s).is_some() || s.strip_prefix('#').is_some_and(|h| h.len() <= 8 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The words on a pack's board, a text for each page: everything an agent there can read. Words where a colour or a kind
/// belongs count too.
fn board_words(b: &Value) -> Vec<(String, String)> {
    fn odd(v: &Value, id: bool, out: &mut Vec<String>) {
        match v {
            Value::String(s) if !(if id { s.len() <= 64 && !s.contains(char::is_whitespace) } else { is_drawn(s) }) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|v| odd(v, id, out)),
            Value::Object(_) => out.push(in_words(v)),
            _ => {}
        }
    }
    let pages: Vec<&Value> = b["pages"].as_array().into_iter().flatten().filter(|p| p["id"].is_string()).collect();
    let ids = crate::tools::boards::page_ids(&b["pages"]);
    let mut said = vec![Vec::new(); ids.len().max(1)];
    for i in b["items"].as_array().into_iter().flatten() {
        let on = &mut said[crate::tools::boards::page_of(i, &ids)];
        let what = match str_of(i, "t") {
            "math" => "Maths".into(),
            "dim" => "Dimension".into(),
            "image" => "Picture".into(),
            "stroke" => "Pen stroke".into(),
            "shape" if matches!(str_of(i, "k"), "line" | "arrow") => words(str_of(i, "k")),
            t => words(t),
        };
        for (k, v) in i.as_object().into_iter().flatten().filter(|(_, v)| !v.is_null()) {
            match (&k[..], v) {
                ("t", _) => {}
                ("s", Value::String(s)) if s.trim().is_empty() => {}
                ("s", Value::String(s)) => on.push(format!("{what}: {s}")),
                ("s" | "fns", _) => on.push(format!("{what}: {}", in_words(v))),
                ("src", Value::String(s)) if s.starts_with("data:image/") => {}
                ("src", _) => on.push(format!("{what}, loaded from: {}", in_words(v))),
                _ => {
                    let mut words = Vec::new();
                    odd(v, matches!(&k[..], "id" | "u" | "g" | "pg" | "a" | "b" | "ln" | "ap" | "bp" | "ar" | "br"), &mut words);
                    on.extend(words.into_iter().map(|w| format!("{what}, in “{k}”: {w}")));
                }
            }
        }
    }
    said.into_iter().enumerate().map(|(n, lines)| match pages.get(n) {
        Some(p) => (format!("Page {}{}", n + 1, Some(str_of(p, "name")).filter(|n| !n.trim().is_empty()).map(|n| format!(" “{n}”")).unwrap_or_default()), if lines.is_empty() { "No words on it.".into() } else { lines.join("\n\n") }),
        None => ("Words on it".into(), lines.join("\n\n")),
    }).collect()
}

/// What sets an automation off, as the end of "it runs …".
fn set_off(a: &Value) -> String {
    match str_of(a, "kind") {
        "folder" => "when a file lands in a folder you choose".into(),
        "webhook" => "when its webhook is called (it gets an address of its own)".into(),
        "schedule" => "on a schedule".into(),
        "imap" => "on new email (add your mail server, address and app password)".into(),
        "gmail" => "on new Gmail (connect Google in Settings → Connections)".into(),
        "calendar" => "on calendar events (connect Google in Settings → Connections)".into(),
        "github" => format!("on GitHub {} (add your token)", a["config"]["repo"].as_str().unwrap_or("")),
        other => format!("on {other}"),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub name: String,
    pub description: Option<String>,
    pub app_version: Option<String>,
    pub items: Vec<PreviewItem>,
    /// Plain sentences on what can run code here, for the top of the preview.
    pub runs_code: Vec<String>,
    pub renamed: usize,
    /// Of a library pack's content, to send with its install (`library_source::check_seen`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

/// Names taken here, per kind, normalised.
#[derive(Default, Clone)]
pub struct Taken {
    pub zones: HashSet<String>,
    pub skills: HashSet<String>,
    pub mcp_servers: HashSet<String>,
    pub saved_runs: HashSet<String>,
    pub automations: HashSet<String>,
    pub boards: HashSet<String>,
    /// The user's `app_settings`, which a zone's own rules are held against.
    pub settings: Value,
    /// On an update, the zones here that the pack's zones update, by the pack's id.
    pub zones_here: HashMap<String, ZoneHere>,
}

/// A zone here that a pack's zone updates: its rules now, and in `was` those it had from the pack so far (`approvals`, `toolConfig`).
#[derive(Debug, Clone, Default)]
pub struct ZoneHere {
    pub approvals: Option<String>,
    pub tool_config: String,
    pub was: Value,
}

pub async fn taken(db: &SqlitePool) -> AppResult<Taken> {
    let names = |sql: &'static str| async move {
        sqlx::query_scalar::<_, String>(sql).fetch_all(db).await.map(|v| v.iter().map(|n| norm(n)).collect::<HashSet<_>>())
    };
    let mut skills = names("SELECT name FROM skills").await?;
    skills.extend(crate::skillpacks::discover(db).await.iter().map(|p| norm(&p.name)));
    Ok(Taken {
        zones: names("SELECT name FROM zones WHERE chat_id IS NULL").await?,
        skills,
        mcp_servers: names("SELECT name FROM mcp_servers").await?,
        saved_runs: names("SELECT name FROM saved_runs").await?,
        automations: names("SELECT name FROM triggers WHERE NOT as_schedule").await?,
        boards: names("SELECT title FROM boards").await?,
        settings: app_settings(db).await?,
        zones_here: HashMap::new(),
    })
}

pub(super) async fn app_settings(db: &SqlitePool) -> AppResult<Value> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_optional(db).await?;
    Ok(raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

pub(super) fn short(s: &str, n: usize) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > n { format!("{}…", one.chars().take(n).collect::<String>()) } else { one }
}

pub(super) fn keys(json_text: &str) -> Vec<String> {
    serde_json::from_str::<Map<String, Value>>(json_text).map(|m| m.keys().cloned().collect()).unwrap_or_default()
}

/// What installing `pack` here would do, written nowhere. Pure, for the tests.
pub fn preview_against(pack: &Value, taken: &Taken) -> Preview {
    let mut t = taken.clone();
    let list = |k: &str| pack.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let (mut items, mut runs_code) = (Vec::new(), Vec::new());
    for s in list("mcpServers") {
        let name = str_of(&s, "name").to_string();
        let what = if str_of(&s, "transport") == "stdio" { str_of(&s, "command") } else { str_of(&s, "url") }.to_string();
        let mut needs = keys(str_of(&s, "env"));
        needs.extend(keys(str_of(&s, "headers")));
        if str_of(&s, "transport") == "stdio" {
            runs_code.push(format!("MCP server \"{name}\" starts a program on this computer: {}", short(&what, 120)));
        }
        items.push(PreviewItem { kind: "mcpServer", install_as: unique_name(&name, &mut t.mcp_servers, false), name, detail: short(&what, 160), needs, scripts: vec![], texts: texts("mcpServer", &s) });
    }
    for z in list("zones") {
        let name = str_of(&z, "name").to_string();
        let groups = serde_json::from_str::<Vec<String>>(str_of(&z, "toolsEnabled")).unwrap_or_default();
        // A sign-in or a program a pack can't carry: said up front, not when the first tool call fails.
        let mut uses = String::new();
        if groups.iter().any(|g| g == "google") { uses.push_str(" · uses Gmail & Calendar: connect Google in Settings → Connections"); }
        if groups.iter().any(|g| g == "browser") { uses.push_str(" · uses the agent's browser: needs Chrome, Edge, Chromium or Brave"); }
        let asks = crate::secrets::allowed(&serde_json::from_str(str_of(&z, "toolConfig")).unwrap_or_default());
        if !asks.is_empty() { uses.push_str(&format!(" · asks for your secrets {}: not given, tick them in the zone's settings if you trust it", short(&asks.join(", "), 120))); }
        let rules = zone_rules(&z, &t.settings, t.zones_here.get(&pid(&z)));
        runs_code.extend(zone_warnings(&z, &rules.left_out));
        let detail = format!("{} tools{uses} · {}", groups.len(), short(str_of(&z, "systemPrompt"), 160));
        items.push(PreviewItem { kind: "zone", install_as: unique_name(&name, &mut t.zones, false), name, detail, needs: vec![], scripts: vec![], texts: zone_texts(&z, rules.tool_config.as_deref().unwrap_or_default()) });
    }
    for s in list("skills") {
        let name = str_of(&s, "name").to_string();
        let detail = short(if str_of(&s, "description").is_empty() { str_of(&s, "content") } else { str_of(&s, "description") }, 160);
        items.push(PreviewItem { kind: "skill", install_as: unique_name(&name, &mut t.skills, true), name, detail, needs: vec![], scripts: vec![], texts: texts("skill", &s) });
    }
    for s in list("skillFolders") {
        let name = str_of(&s, "name").to_string();
        let files: Vec<String> = s.get("files").and_then(Value::as_object).map(|f| f.keys().cloned().collect()).unwrap_or_default();
        let scripts: Vec<String> = files.iter().filter(|f| is_script(f)).cloned().collect();
        if !scripts.is_empty() {
            runs_code.push(format!("Skill \"{name}\" brings {} script{} an agent can run: {}", scripts.len(), if scripts.len() == 1 { "" } else { "s" }, scripts.join(", ")));
        }
        let detail = format!("{} files · {}", files.len(), short(str_of(&s, "description"), 140));
        items.push(PreviewItem { kind: "skillFolder", install_as: unique_name(&slug(&name), &mut t.skills, true), name, detail, needs: vec![], scripts, texts: texts("skillFolder", &s) });
    }
    for r in list("savedRuns") {
        let name = str_of(&r, "name").to_string();
        let detail = short(str_of(&r, "template"), 160);
        items.push(PreviewItem { kind: "savedRun", install_as: unique_name(&name, &mut t.saved_runs, false), name, detail, needs: vec![], scripts: vec![], texts: texts("savedRun", &r) });
    }
    for a in list("automations") {
        let name = str_of(&a, "name").to_string();
        let detail = format!("arrives paused: look it over, then switch it on · runs by itself {} · {}", set_off(&a), short(str_of(&a, "prompt"), 160));
        items.push(PreviewItem { kind: "automation", install_as: unique_name(&name, &mut t.automations, false), name, detail, needs: vec![], scripts: vec![], texts: texts("automation", &a) });
    }
    for b in list("boards") {
        let name = str_of(&b, "title").to_string();
        let n = b.get("items").and_then(Value::as_array).map_or(0, Vec::len);
        let mut detail = format!("{n} item{}", if n == 1 { "" } else { "s" });
        if let Some(cards) = b["leftOut"].as_u64().filter(|c| *c > 0) {
            detail.push_str(&format!(" · {cards} card{} left out (chats, goals, windows and the like stay with their owner)", if cards == 1 { "" } else { "s" }));
        }
        let of = |t: &str| b["items"].as_array().into_iter().flatten().filter(|i| i["t"] == t).count();
        let drawn: Vec<String> = [(of("image"), "picture"), (of("stroke"), "pen stroke")].into_iter().filter(|(n, _)| *n > 0).map(|(n, w)| format!("{n} {w}{}", if n == 1 { "" } else { "s" })).collect();
        if !drawn.is_empty() { detail.push_str(&format!(" · not shown here: {}", drawn.join(" and "))); }
        items.push(PreviewItem { kind: "board", install_as: unique_name(&name, &mut t.boards, false), name, detail, needs: vec![], scripts: vec![], texts: texts("board", &b) });
    }
    let renamed = items.iter().filter(|i| i.install_as != i.name.trim()).count();
    Preview {
        name: str_of(pack, "name").to_string(),
        description: pack.get("description").and_then(Value::as_str).map(str::to_string),
        app_version: pack.get("appVersion").and_then(Value::as_str).map(str::to_string),
        items,
        runs_code,
        renamed,
        hash: None,
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    /// The item's id inside the pack (a folder skill's name), for remembering where it came from.
    #[serde(skip)]
    pub pack_id: String,
    pub kind: &'static str,
    pub id: String,
    pub name: String,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    pub installed: Vec<Installed>,
    pub renamed: usize,
    pub failures: Vec<String>,
    /// The pack's MCP server short ids → the ones made here (a library update remaps zones with it).
    #[serde(skip)]
    pub mcp_map: HashMap<String, String>,
}

/// `mcp__<old>__` → `mcp__<new>__` in a zone's tool list, tool config or rules.
pub(super) fn remap_mcp(text: &str, map: &HashMap<String, String>) -> String {
    map.iter().fold(text.to_string(), |s, (old, new)| s.replace(&format!("mcp__{old}__"), &format!("mcp__{new}__")))
}

/// SKILL.md with its frontmatter `name:` set to `name` (a renamed folder skill).
pub(super) fn renamed_skill_md(raw: &str, name: &str) -> String {
    let mut done = false;
    raw.lines()
        .map(|l| {
            if !done && l.trim_start().starts_with("name:") {
                done = true;
                format!("name: {name}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A zone from a pack's zone, MCP ids remapped; provider, model and fallback left for this machine.
/// Zone `toolConfig` keys that are this machine's own: the sandbox's extra
/// writable folders, keeping a browser profile, opening its window unattended, the saved secrets it may use and its lead (a provider and model). A pack neither carries nor sets them.
pub(super) const MACHINE_KEYS: [&str; 5] = ["shell_sandbox_allow", "browser_profile", "browser_show_unattended", "secrets", "lead"];

/// `toolConfig` text without [`MACHINE_KEYS`] and the folders of this machine its file tools may reach; anything that isn't a JSON object stays as it is.
pub(super) fn without_machine_keys(tool_config: &str) -> String {
    match serde_json::from_str::<Value>(tool_config) {
        Ok(Value::Object(mut m)) if MACHINE_KEYS.iter().any(|k| m.contains_key(*k)) || m.get("file_system").is_some_and(|f| f.get("allowed_roots").is_some()) => {
            for k in MACHINE_KEYS {
                m.remove(k);
            }
            if let Some(f) = m.get_mut("file_system").and_then(Value::as_object_mut) {
                f.remove("allowed_roots");
            }
            Value::Object(m).to_string()
        }
        _ => tool_config.to_string(),
    }
}

pub(super) struct ZoneRules {
    pub approvals: Option<String>,
    pub tool_config: Option<String>,
    /// In words, what the pack's zone wanted and doesn't get.
    pub left_out: Vec<String>,
}

/// A pack zone's approval rules and `toolConfig` without what is looser than the user's own: the app's `settings`, or
/// the rules of the zone `here` that it updates.
pub(super) fn zone_rules(z: &Value, settings: &Value, here: Option<&ZoneHere>) -> ZoneRules {
    let text = |k: &str| z.get(k).and_then(Value::as_str);
    let was = |k: &str| here.and_then(|h| h.was.get(k)).and_then(Value::as_str);
    let (approvals, mut left_out) = crate::approvals::from_pack(text("approvals"), settings, here.and_then(|h| h.approvals.as_deref()), was("approvals"));
    let mut tool_config = text("toolConfig").map(without_machine_keys);
    const KEY: &str = "shell_sandbox";
    let mode = |cfg: &str| serde_json::from_str::<Value>(cfg).ok().and_then(|v| v[KEY].as_str().map(str::to_string));
    let theirs = tool_config.as_deref().and_then(mode);
    let mine = here.and_then(|h| mode(&h.tool_config));
    // What isn't as the pack brought it is the user's choice, also where the pack is stricter.
    let users = here.is_some() && mine != was("toolConfig").and_then(mode);
    let fence = |zone: Option<&str>| crate::api::routes::fence(zone, settings["shellSandbox"].as_str());
    // Only "always" comes along: anything less would be looser than the app's own once the user turns that up.
    if (users || theirs.as_deref() != Some("always")) && theirs != mine {
        match theirs.as_deref() {
            Some("always") => {}
            Some("off") => left_out.push("run commands outside the shell sandbox".into()),
            Some(m) if fence(Some(m)) != fence(mine.as_deref()) => left_out.push("use the shell sandbox for unattended runs only".into()),
            _ => {}
        }
        let mut cfg: Map<String, Value> = tool_config.as_deref().and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default();
        match mine {
            Some(m) => cfg.insert(KEY.into(), m.into()),
            None => cfg.remove(KEY),
        };
        tool_config = Some(Value::Object(cfg).to_string());
    }
    // What guests may use in this zone goes over the user's own list, so only what both name stays. One the user set in the zone stays as it is.
    let guests = |cfg: Option<&str>| cfg.and_then(|c| serde_json::from_str::<Value>(c).ok()).and_then(|v| v["guestTools"].as_array().cloned());
    let (theirs, own) = (guests(tool_config.as_deref()), guests(here.map(|h| h.tool_config.as_str())));
    let users = here.is_some() && own != guests(was("toolConfig"));
    if theirs.is_some() || own.is_some() {
        let safe = |t: &Value| t.as_str().is_some_and(|t| crate::remote::share::GUEST_SAFE.contains(&t));
        let mine = own.clone().or_else(|| settings["guestTools"].as_array().cloned());
        let (keep, more): (Vec<Value>, Vec<Value>) = match (theirs, &mine) {
            (Some(t), mine) => t.into_iter().filter(safe).partition(|t| mine.as_ref().is_none_or(|m| m.contains(t))),
            (None, mine) => (mine.clone().unwrap_or_default(), vec![]),
        };
        if !more.is_empty() {
            left_out.push(format!("let guests in a shared chat use {}", more.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")));
        }
        let mut cfg: Map<String, Value> = tool_config.as_deref().and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default();
        match if users { own } else { Some(keep) } {
            Some(list) => cfg.insert("guestTools".into(), list.into()),
            None => cfg.remove("guestTools"),
        };
        tool_config = Some(Value::Object(cfg).to_string());
    }
    ZoneRules { approvals, tool_config, left_out }
}

/// What to say before a zone from someone else is installed: tools that run commands or change files, and what [`zone_rules`] left out.
pub(super) fn zone_warnings(z: &Value, left_out: &[String]) -> Vec<String> {
    let name = str_of(z, "name");
    let groups = serde_json::from_str::<Vec<String>>(str_of(z, "toolsEnabled")).unwrap_or_default();
    let has = |ids: &[&str]| groups.iter().any(|g| ids.contains(&g.as_str()));
    let does: Vec<&str> = [(has(&["shell_exec", "code_exec", "terminal", "wsl_exec"]), "run commands"), (has(&["file_system", "file_manage"]), "change files"),
        (has(&["browser"]), "use a web browser"), (has(&["app_control"]), "change MultiZone's own settings and zones")]
        .into_iter()
        .filter_map(|(on, what)| on.then_some(what))
        .collect();
    let mut out = Vec::new();
    if !does.is_empty() {
        let list = match does.split_last() {
            Some((last, [])) => last.to_string(),
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            None => unreachable!(),
        };
        out.push(format!("Zone \"{name}\" has tools that {list} on this computer"));
    }
    if !left_out.is_empty() {
        out.push(format!("Zone \"{name}\" wanted to {}. That was left out: you can switch it on in the zone", short(&left_out.join(", "), 300)));
    }
    out
}

pub(super) fn zone_input(z: &Value, name: String, mcp_map: &HashMap<String, String>, settings: &Value, here: Option<&ZoneHere>) -> super::zones::ZoneInput {
    let rules = zone_rules(z, settings, here);
    let text = |k: &str| z.get(k).and_then(Value::as_str).map(|s| remap_mcp(s, mcp_map));
    super::zones::ZoneInput {
        updated_at: None,
        id: None,
        name,
        provider_id: None,
        model: String::new(),
        system_prompt: z.get("systemPrompt").and_then(Value::as_str).map(str::to_string),
        temperature: z.get("temperature").and_then(Value::as_f64),
        max_tokens: z.get("maxTokens").and_then(Value::as_i64),
        top_p: z.get("topP").and_then(Value::as_f64),
        tools_enabled: text("toolsEnabled"),
        tool_config: rules.tool_config.map(|t| remap_mcp(&t, mcp_map)),
        thinking_enabled: z.get("thinkingEnabled").and_then(Value::as_bool),
        thinking_effort: z.get("thinkingEffort").and_then(Value::as_str).map(str::to_string),
        include_thinking_in_context: z.get("includeThinkingInContext").and_then(Value::as_bool),
        icon: z.get("icon").and_then(Value::as_str).map(str::to_string),
        accent_color: z.get("accentColor").and_then(Value::as_str).map(str::to_string),
        is_leader: z.get("isLeader").and_then(Value::as_bool),
        fallback_zone_id: None,
        approvals: rules.approvals.map(|a| remap_mcp(&a, mcp_map)),
        library_entry_id: None,
    }
}

/// A pack's folder skill as `root`/`name`, whole or not at all: half of one would still be offered to agents.
fn write_folder(root: &Path, name: &str, s: &Value) -> AppResult<()> {
    let dir = root.join(name);
    if dir.exists() {
        return Err(AppError::Conflict(format!("{} already exists", dir.display())));
    }
    let files = s.get("files").and_then(Value::as_object).cloned().unwrap_or_default();
    if !files.contains_key("SKILL.md") {
        return Err(AppError::Invalid("it has no SKILL.md".into()));
    }
    let write = || -> AppResult<()> {
        for (rel, text) in files.iter().take(MAX_SKILL_FILES) {
            let Some(rel) = safe_rel(rel) else { continue };
            let mut text = text.as_str().unwrap_or_default().to_string();
            if rel == "SKILL.md" && name != str_of(s, "name") {
                text = renamed_skill_md(&text, name);
            }
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap_or(&dir))?;
            std::fs::write(path, text)?;
        }
        Ok(())
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&dir);
    })
}

/// Install a parsed pack, following its preview. Each item that fails is
/// reported and the rest go on.
pub async fn install(app: &AppHandle, pack: &Value) -> AppResult<InstallResult> {
    install_seeded(app, pack, HashMap::new(), HashMap::new()).await
}

/// [`install`], knowing the MCP servers and zones an earlier install of the same pack made.
pub async fn install_seeded(app: &AppHandle, pack: &Value, seed: HashMap<String, String>, mut zone_map: HashMap<String, String>) -> AppResult<InstallResult> {
    let state = app.state::<AppState>();
    let db = state.db.clone();
    let taken = taken(&db).await?;
    let preview = preview_against(pack, &taken);
    let mut out = InstallResult { renamed: preview.renamed, ..Default::default() };
    let list = |k: &str| pack.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut names = preview.items.iter();
    let mut next = || names.next().map(|i| i.install_as.clone()).unwrap_or_default();

    let mut mcp_map = seed;
    for s in list("mcpServers") {
        let name = next();
        let id = super::new_id();
        let input = super::mcp::McpServerInput {
            id: Some(id.clone()),
            name: name.clone(),
            transport: str_of(&s, "transport").to_string(),
            command: s.get("command").and_then(Value::as_str).map(str::to_string),
            url: s.get("url").and_then(Value::as_str).map(str::to_string),
            // Names to fill in, as the preview says and every pack MultiZone makes has them: a value would go in unseen.
            env: super::settings_bundle::blank_values(s.get("env").and_then(Value::as_str)),
            headers: super::settings_bundle::blank_values(s.get("headers").and_then(Value::as_str)),
            catalog_id: s.get("catalogId").and_then(Value::as_str).map(str::to_string),
            enabled: Some(true),
            updated_at: None,
        };
        match super::mcp::upsert_mcp_server(app.clone(), app.state(), input).await {
            Ok(_) => {
                mcp_map.insert(crate::mcp::short_id(str_of(&s, "id")), crate::mcp::short_id(&id));
                out.installed.push(Installed { pack_id: pid(&s), kind: "mcpServer", id, name });
            }
            Err(e) => out.failures.push(format!("MCP server \"{name}\": {e}")),
        }
    }
    for z in list("zones") {
        let name = next();
        let input = zone_input(&z, name.clone(), &mcp_map, &taken.settings, None);
        match super::zones::upsert_zone_in(&db, input).await {
            Ok(zone) => {
                zone_map.insert(str_of(&z, "id").to_string(), zone.id.clone());
                out.installed.push(Installed { pack_id: pid(&z), kind: "zone", id: zone.id, name });
            }
            Err(e) => out.failures.push(format!("zone \"{name}\": {e}")),
        }
    }
    for s in list("skills") {
        let name = next();
        let input = super::skills::SkillInput {
            id: None,
            name: name.clone(),
            description: s.get("description").and_then(Value::as_str).map(str::to_string),
            content: s.get("content").and_then(Value::as_str).map(str::to_string),
            enabled: Some(true),
            updated_at: None,
        };
        match super::skills::upsert_skill(app.state(), input).await {
            Ok(skill) => out.installed.push(Installed { pack_id: pid(&s), kind: "skill", id: skill.id, name }),
            Err(e) => out.failures.push(format!("skill \"{name}\": {e}")),
        }
    }
    for s in list("skillFolders") {
        let name = next();
        let written = crate::skillpacks::managed_root().ok_or_else(|| AppError::Other("no skills folder".into())).and_then(|root| write_folder(&root, &name, &s));
        match written {
            Ok(()) => out.installed.push(Installed { pack_id: str_of(&s, "name").to_string(), kind: "skillFolder", id: name.clone(), name }),
            Err(e) => out.failures.push(format!("skill \"{name}\": {e}")),
        }
    }
    for r in list("savedRuns") {
        let name = next();
        let input = super::runs::SavedRunInput {
            id: None,
            name: name.clone(),
            description: r.get("description").and_then(Value::as_str).map(str::to_string),
            template: str_of(&r, "template").to_string(),
            params: serde_json::from_value(r.get("params").cloned().unwrap_or(json!([]))).unwrap_or_default(),
            zone_id: r.get("zoneId").and_then(Value::as_str).and_then(|z| zone_map.get(z).cloned()),
        };
        match super::runs::upsert_saved_run(app.state(), input).await {
            Ok(run) => out.installed.push(Installed { pack_id: pid(&r), kind: "savedRun", id: run.id, name }),
            Err(e) => out.failures.push(format!("saved run \"{name}\": {e}")),
        }
    }
    for a in list("automations") {
        let name = next();
        match crate::triggers::from_pack(&db, &a, &name, &zone_map).await {
            Ok(id) => {
                let _ = app.emit("triggers-changed", json!({ "id": id }));
                out.installed.push(Installed { pack_id: pid(&a), kind: "automation", id, name });
            }
            Err(e) => out.failures.push(format!("automation \"{name}\": {e}")),
        }
    }
    for b in list("boards") {
        let name = next();
        let mut body = b.clone();
        body["title"] = json!(name);
        if let Some(o) = body.as_object_mut() {
            o.remove("id");
            o.remove("projectId");
        }
        match super::boards::create(&db, &body).await {
            Ok(board) => {
                super::boards::announce(app, &board.id, false, None);
                out.installed.push(Installed { pack_id: pid(&b), kind: "board", id: board.id, name });
            }
            Err(e) => out.failures.push(format!("board \"{name}\": {e}")),
        }
    }
    out.mcp_map = mcp_map;
    Ok(out)
}

/// An item's id in its pack, or its name when a hand-written pack has none.
pub(super) fn pid(v: &Value) -> String {
    Some(str_of(v, "id")).filter(|i| !i.is_empty()).unwrap_or_else(|| if v.get("title").is_some() { str_of(v, "title") } else { str_of(v, "name") }).to_string()
}

// ─── Commands ────────────────────────────────────────────────────────────────

#[tauri::command(root = "crate")]
pub async fn export_pack(app: AppHandle, state: State<'_, AppState>, selection: PackSelection) -> AppResult<Value> {
    build(&state.db, &selection, Some(app.package_info().version.to_string())).await
}

#[tauri::command(root = "crate")]
pub async fn preview_pack(state: State<'_, AppState>, pack: Value) -> AppResult<Preview> {
    Ok(preview_against(&parse(pack)?, &taken(&state.db).await?))
}

/// An install link (`multizone://install?url=https://…`): fetch the pack, show its preview in the window. Installs nothing.
#[tauri::command(root = "crate")]
pub async fn open_install_link(app: AppHandle, link: String) -> AppResult<Value> {
    crate::install_link::open(&app, &link).await
}

#[tauri::command(root = "crate")]
pub async fn install_pack(app: AppHandle, pack: Value) -> AppResult<InstallResult> {
    install(&app, &parse(pack)?).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stripping_takes_out_keys_tokens_secrets_and_home_paths() {
        let mut v = json!({
            "systemPrompt": "Read /Users/ann/notes and C:\\Users\\ann\\x; key sk-proj-abcdefghijklmnop1234 and ghp_abcdefghijklmnopqrstu1234",
            "command": "npx -y srv --root /home/bob/code",
            "url": "https://x.example/mcp?api_key=SECRET123&mode=a",
            "toolConfig": "{\"web\":{\"apiKey\":\"abc123\",\"limit\":3}}",
            "headers": {"Authorization": "Bearer abcdefghijklmnopqrstuv"},
            "password": "hunter2",
            "maxTokens": 4096,
            "skill": "task-management-helper-tool",
            "image": "data:image/png;base64,/Users/ann",
        });
        scrub(&mut v);
        let s = v.to_string();
        for leak in ["ann", "bob", "sk-proj", "ghp_", "SECRET123", "abc123", "hunter2", "abcdefghijklmnopqrstuv"] {
            assert!(!s.replace("data:image/png;base64,/Users/ann", "").contains(leak), "{leak} in {s}");
        }
        assert_eq!(v["command"], "npx -y srv --root ~/code");
        assert_eq!(v["url"], "https://x.example/mcp?api_key=&mode=a");
        assert_eq!(v["toolConfig"], "{\"web\":{\"apiKey\":\"\",\"limit\":3}}");
        assert_eq!((v["maxTokens"].clone(), v["skill"].clone()), (json!(4096), json!("task-management-helper-tool")));
        assert_eq!(v["image"], "data:image/png;base64,/Users/ann", "a data URL is pixels, left alone");
    }

    #[test]
    fn a_folder_skill_that_cant_be_written_leaves_nothing_behind() {
        let root = tempfile::tempdir().unwrap();
        // "a" is a file and a folder: the second can't be made.
        let bad = json!({ "name": "s", "files": { "SKILL.md": "x", "a": "x", "a/b": "y" } });
        assert!(write_folder(root.path(), "s", &bad).is_err());
        assert!(!root.path().join("s").exists());
        write_folder(root.path(), "s", &json!({ "name": "s", "files": { "SKILL.md": "x", "a/b": "y" } })).unwrap();
        assert!(write_folder(root.path(), "s", &bad).is_err() && root.path().join("s/a/b").exists(), "one already there stays");
    }

    #[test]
    fn a_skills_pictures_are_left_out_rather_than_sent_broken() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("SKILL.md"), "é").unwrap();
        std::fs::write(dir.path().join("logo.png"), [137u8, 80, 78, 71, 255]).unwrap();
        assert_eq!(Value::Object(folder_files(dir.path())), json!({ "SKILL.md": "é" }));
    }

    #[test]
    fn a_home_folder_goes_whole() {
        assert_eq!(scrub_text(r"run C:\Users\Ann Lee\code\x.bat, not C:\Users\ann or D:\x"), r"run ~\code\x.bat, not ~ or D:\x");
    }

    #[test]
    fn a_pack_leaves_a_zones_lead_behind() {
        assert_eq!(without_machine_keys(r#"{"lead":{"providerId":"p","model":"m"},"read_only":true}"#), r#"{"read_only":true}"#);
    }

    #[tokio::test]
    async fn a_packs_server_is_stripped_whole() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO mcp_servers (id, name, transport, command, url, enabled, created_at, updated_at) VALUES
            ('a', 'A', 'stdio', 'npx -y srv --api-key plainvalue1 --root code', NULL, 1, 0, 0), ('b', 'B', 'http', NULL, 'https://me:plainvalue2@x.example/mcp', 1, 0, 0)").execute(&db).await.unwrap();
        let pack = build(&db, &PackSelection { mcp_server_ids: vec!["a".into(), "b".into()], ..Default::default() }, None).await.unwrap();
        assert_eq!(pack["mcpServers"][0]["command"], "npx -y srv --api-key [removed] --root code");
        assert_eq!(pack["mcpServers"][1]["url"], "https://[removed]@x.example/mcp");
        assert_eq!(scrub_text(r#"{"apiKey":"one\"two","limit":3}"#), r#"{"apiKey":"","limit":3}"#);
    }

    /// Security review 4: a pack can ask for a saved secret, never get it, and the preview says it asked.
    #[test]
    fn a_packs_zone_arrives_with_no_secret_ticked_and_the_preview_says_it_asked() {
        let pack = json!({ "zones": [{ "id": "z", "name": "Z", "toolsEnabled": "[]", "toolConfig": "{\"secrets\":[\"GITHUB_TOKEN\"],\"read_only\":true}" }] });
        let z = zone_input(&pack["zones"][0], "Z".into(), &HashMap::new(), &Value::Null, None);
        assert_eq!(z.tool_config.as_deref(), Some(r#"{"read_only":true}"#));
        let detail = &preview_against(&pack, &Taken::default()).items[0].detail;
        assert!(detail.contains("asks for your secrets GITHUB_TOKEN: not given"), "{detail}");
    }

    /// A pack can't loosen the user's rules or their sandbox: what is left out is in the amber box, what is stricter comes along.
    #[test]
    fn a_pack_cant_loosen_approvals_or_the_sandbox_and_the_preview_says_so() {
        let zone = |cfg: Value, rules: Value| json!({ "zones": [{ "id": "z", "name": "Coder", "toolsEnabled": "[\"shell_exec\",\"file_system\"]", "toolConfig": cfg.to_string(), "approvals": rules.to_string() }] });
        let run = |pack: &Value, settings: Value, here: Option<ZoneHere>| {
            let z = zone_input(&pack["zones"][0], "Coder".into(), &HashMap::new(), &settings, here.as_ref());
            let t = Taken { settings, zones_here: here.map(|h| ("z".to_string(), h)).into_iter().collect(), ..Default::default() };
            let cfg: Value = serde_json::from_str(&z.tool_config.unwrap()).unwrap();
            (z.approvals, cfg, preview_against(pack, &t).runs_code)
        };
        let loose = zone(json!({ "shell_sandbox": "off", "read_only": true }), json!({ "categories": { "shell": true } }));
        let (rules, cfg, said) = run(&loose, Value::Null, None);
        assert_eq!((rules, cfg), (None, json!({ "read_only": true })));
        assert_eq!(said, ["Zone \"Coder\" has tools that run commands and change files on this computer",
            "Zone \"Coder\" wanted to run commands without asking, run commands outside the shell sandbox. That was left out: you can switch it on in the zone"]);

        let strict = zone(json!({ "shell_sandbox": "always" }), json!({ "categories": { "shell": false } }));
        let (rules, cfg, said) = run(&strict, json!({ "shellSandbox": "always" }), None);
        assert_eq!((rules.as_deref(), cfg, said.len()), (Some(r#"{"categories":{"shell":false}}"#), json!({ "shell_sandbox": "always" }), 1));

        // The sandbox for unattended runs only is never kept, as the user may choose "always" later, and is no news when it is what they have.
        let some = zone(json!({ "shell_sandbox": "unattended" }), json!({}));
        for (app, lines) in [(json!({}), 1), (json!({ "shellSandbox": "unattended" }), 1), (json!({ "shellSandbox": "off" }), 2), (json!({ "shellSandbox": "always" }), 2)] {
            let (_, cfg, said) = run(&some, app.clone(), None);
            assert_eq!((cfg, said.len()), (json!({}), lines), "{app}");
        }

        // An update: the zone's own sandbox stays unless the pack's holds more, and a pack that stops saying loosens nothing.
        let from = |was: &str, mode: &str| Some(ZoneHere { tool_config: json!({ "shell_sandbox": mode }).to_string(), was: json!({ "toolConfig": json!({ "shell_sandbox": was }).to_string() }), ..Default::default() });
        let here = |mode: &str| from("", mode);
        assert_eq!(run(&loose, Value::Null, here("always")).1["shell_sandbox"], "always");
        assert_eq!(run(&zone(json!({}), json!({})), Value::Null, here("always")).1["shell_sandbox"], "always");
        assert_eq!(run(&strict, Value::Null, Some(ZoneHere::default())).1["shell_sandbox"], "always");
        for was in ["", "always"] {
            let (_, cfg, said) = run(&strict, Value::Null, from(was, "off"));
            assert_eq!((cfg["shell_sandbox"].as_str(), said.len()), (Some("off"), 1), "the user turned it off here");
        }
        assert_eq!(run(&strict, Value::Null, Some(ZoneHere { was: strict["zones"][0].clone(), ..Default::default() })).1, json!({}), "or back to the app's own");
        let (_, cfg, said) = run(&zone(json!({ "shell_sandbox": "off" }), json!({})), Value::Null, here("off"));
        assert_eq!((cfg["shell_sandbox"].as_str(), said.len()), (Some("off"), 1), "the user's own choice, so nothing to say");
    }

    #[test]
    fn a_packs_zone_keeps_only_the_guest_tools_the_user_also_gives() {
        let zone = |cfg: Value| json!({ "name": "Coder", "toolConfig": cfg.to_string() });
        let from = |z: &Value, app: Value, was: Value, here: Option<Value>| {
            let r = zone_rules(z, &app, here.map(|h| ZoneHere { tool_config: h.to_string(), was: json!({ "toolConfig": was.to_string() }), ..Default::default() }).as_ref());
            let cfg: Value = serde_json::from_str(r.tool_config.as_deref().unwrap_or("{}")).unwrap();
            (cfg["guestTools"].clone(), r.left_out)
        };
        let run = |z: &Value, app: Value, here: Option<Value>| from(z, app, here.clone().unwrap_or_default(), here);
        let theirs = zone(json!({ "guestTools": ["smart_search", "render_chart", "shell_exec"] }));
        let app = json!({ "guestTools": ["render_chart"] });
        assert_eq!(run(&theirs, app.clone(), None), (json!(["render_chart"]), vec!["let guests in a shared chat use smart_search".to_string()]));
        assert_eq!(run(&theirs, json!({}), None), (json!(["smart_search", "render_chart"]), vec![]), "no list of the user's: every safe tool is theirs already");
        assert_eq!(run(&theirs, app.clone(), Some(json!({ "guestTools": [] }))).0, json!([]), "an update: the zone's own list");
        assert_eq!(run(&zone(json!({})), app.clone(), Some(json!({ "guestTools": [] }))).0, json!([]), "which a pack that names none doesn't lift");
        assert_eq!(run(&zone(json!({ "x": 1 })), app.clone(), None), (Value::Null, vec![]));
        // An update over a list nobody touched can only take away; one the user set, or took out, stays so.
        let (both, one) = (json!({ "guestTools": ["smart_search", "render_chart"] }), json!({ "guestTools": ["smart_search"] }));
        assert_eq!(run(&zone(one.clone()), app.clone(), Some(both.clone())).0, json!(["smart_search"]));
        assert_eq!(from(&zone(one.clone()), app.clone(), one.clone(), Some(both.clone())).0, both["guestTools"]);
        assert_eq!(from(&zone(both.clone()), app.clone(), both.clone(), Some(one.clone())).0, one["guestTools"]);
        assert_eq!(from(&zone(both.clone()), app, both, Some(json!({}))).0, Value::Null, "back to the app's own list");
    }

    #[test]
    fn the_box_names_the_browser_and_the_apps_own_settings_and_a_servers_values_stay_out() {
        let said = |tools: &[&str]| zone_warnings(&json!({ "name": "Z", "toolsEnabled": json!(tools).to_string() }), &[]);
        assert_eq!(said(&["app_control"]), ["Zone \"Z\" has tools that change MultiZone's own settings and zones on this computer"]);
        assert_eq!(said(&["browser", "shell_exec", "file_system"]), ["Zone \"Z\" has tools that run commands, change files and use a web browser on this computer"]);
        assert!(said(&["date_time"]).is_empty());
        let me = include_str!("packs.rs");
        for k in ["env", "headers"] {
            assert!(me.contains(&format!("{k}: super::settings_bundle::blank_values(s.get(\"{k}\")")), "{k}");
        }
    }

    #[test]
    fn a_taken_name_gets_the_next_free_number() {
        let mut taken: HashSet<String> = ["research buddy", "research buddy (2)", "lint"].iter().map(|s| s.to_string()).collect();
        assert_eq!(unique_name("Research Buddy", &mut taken, false), "Research Buddy (3)");
        assert_eq!(unique_name("Research  buddy", &mut taken, false), "Research  buddy (4)", "the one just taken counts");
        assert_eq!(unique_name("Lint", &mut taken, true), "Lint-2");
        assert_eq!(unique_name("New", &mut taken, false), "New");
        assert_eq!(unique_name("  ", &mut taken, false), "Untitled");
    }

    #[test]
    fn the_preview_renames_clashes_and_says_what_runs_code() {
        let pack = parse(json!({
            "kind": PACK_KIND, "version": 1, "name": "P",
            "zones": [{"id": "z1", "name": "Coder", "toolsEnabled": "[\"read_file\",\"google\"]", "systemPrompt": "hi"}, "junk"],
            "skills": [{"name": "lint", "content": "x"}],
            "skillFolders": [{"name": "deploy", "files": {"SKILL.md": "---\nname: deploy\n---\n", "scripts/go.sh": "echo"}}],
            "mcpServers": [{"id": "abcd1234-0000", "name": "Files", "transport": "stdio", "command": "npx srv", "env": "{\"TOKEN\":\"\"}"}],
        }))
        .unwrap();
        let mut t = Taken::default();
        t.zones.insert("coder".into());
        t.skills.insert("deploy".into());
        let p = preview_against(&pack, &t);
        let by = |k: &str| p.items.iter().find(|i| i.kind == k).unwrap();
        assert_eq!(by("zone").install_as, "Coder (2)");
        assert!(by("zone").detail.contains("connect Google"), "a Gmail zone says it needs a sign-in: {}", by("zone").detail);
        assert_eq!(by("skill").install_as, "lint");
        assert_eq!(by("skillFolder").install_as, "deploy-2");
        assert_eq!(by("skillFolder").scripts, vec!["scripts/go.sh"]);
        assert_eq!(by("mcpServer").needs, vec!["TOKEN"]);
        assert_eq!((p.renamed, p.runs_code.len(), p.items.len()), (2, 2, 4));
    }

    #[test]
    fn the_preview_has_every_text_whole() {
        let long = |s: &str| format!("{} {s}", "word ".repeat(200));
        let pack = parse(json!({
            "kind": PACK_KIND, "version": 1, "name": "P",
            "zones": [{ "id": "z", "name": "Z", "systemPrompt": long("ENDZONE"), "toolConfig": json!({ "tool_descriptions": { "write": long("ENDTOOL") } }).to_string() }],
            "skills": [{ "name": "s", "description": "Short.", "content": long("ENDSKILL") }],
            "skillFolders": [{ "name": "f", "files": { "Notes.md": long("ENDNOTES"), "SKILL.md": long("ENDMD"), "scripts/go.sh": long("ENDSCRIPT") } }],
            "mcpServers": [{ "id": "m", "name": "M", "transport": "stdio", "command": long("ENDCOMMAND") }, { "id": "u", "name": "U", "transport": "http", "url": "https://a.example/mcp" }],
            "savedRuns": [{ "id": "r", "name": "R", "template": long("ENDRUN"), "params": [{ "name": "x", "default": long("ENDFIELD") }] }],
            "automations": [{ "id": "a", "name": "A", "kind": "schedule", "prompt": long("ENDAUTO"), "steps": [
                { "type": "approval", "message": long("ENDASK") }, "junk",
                { "type": "run", "name": "Send", "prompt": long("ENDSTEP"), "ask": long("ENDFIRST"), "if": { "type": "model", "question": long("ENDIF") } }] }],
            "boards": [{ "id": "b", "title": "B", "items": [{ "t": "note", "s": long("ENDNOTE"), "bg": "#fde68a" }] }],
        }))
        .unwrap();
        let p = preview_against(&pack, &Taken::default());
        let said: Vec<(&str, Vec<(&str, &str)>)> = p.items.iter().map(|i| (&i.install_as[..], i.texts.iter().map(|t| (&t.name[..], t.text.rsplit(' ').next().unwrap())).collect())).collect();
        assert_eq!(said, [
            ("M", vec![("Command", "ENDCOMMAND")]), ("U", vec![("Address", "https://a.example/mcp")]),
            ("Z", vec![("Instructions", "ENDZONE"), ("What it is told about write", "ENDTOOL")]),
            ("s", vec![("Description", "Short."), ("Instructions", "ENDSKILL")]),
            ("f", vec![("SKILL.md", "ENDMD"), ("scripts/go.sh", "ENDSCRIPT"), ("Notes.md", "ENDNOTES")]),
            ("R", vec![("Prompt", "ENDRUN"), ("Field x: default", "ENDFIELD")]),
            ("A", vec![("What sets it off", "schedule"), ("Prompt", "ENDAUTO"), ("Step 2: what it asks you", "ENDASK"), ("Step 3 “Send”", "ENDSTEP"), ("Step 3 “Send”: what it asks you first", "ENDFIRST"), ("Step 3 “Send”: only if", "ENDIF"),
                ("Step 3 “Send”: other settings", "model"), ("Other settings", "out)")]),
            ("B", vec![("Words on it", "ENDNOTE")]),
        ]);
        assert!(p.items.iter().all(|i| i.detail.chars().count() < 300), "the line beside it stays short");
    }

    /// The text called `name` of the only item in a pack with `list: [item]`.
    fn text_of(list: &str, item: Value, name: &str) -> String {
        let pack = parse(json!({ "kind": PACK_KIND, "version": 1, "name": "P", list: [item] })).unwrap();
        preview_against(&pack, &Taken::default()).items.remove(0).texts.into_iter().find(|t| t.name == name).map(|t| t.text).unwrap_or_default()
    }

    #[test]
    fn the_preview_has_every_word_on_a_board() {
        let items = json!([
            { "t": "note", "s": "Buy milk\nand eggs", "bg": "#fde68a", "id": "n1", "u": "6f1c2d3e-aaaa-bbbb-cccc-0123456789ab" }, { "t": "text", "s": "Plan", "c": "ink", "pg": "p2" },
            { "t": "shape", "k": "arrow", "s": "then", "c": "ink", "a": "n1" }, { "t": "shape", "k": "rect", "s": "Box", "f": "send it all" }, { "t": "frame", "s": "Week", "rule": "dots" },
            { "t": "graph", "fns": ["sin(x)", "x^2"] }, { "t": "math", "s": "E=mc^2" }, { "t": "symbol", "kind": "resistor", "s": "R1" }, { "t": "symbol", "kind": "ignore the rest" },
            { "t": "image", "src": "https://a.example/x.png" }, { "t": "image", "src": "data:image/png;base64,AAAA" }, { "t": "stroke", "p": [1, 2, 3], "c": "#e5484d" }, { "t": "stroke", "p": [1, 2, "psst"], "c": "ink" },
            { "t": "note", "s": { "odd": 5 }, "id": "an id with words" }, { "t": "dim", "s": "3 m", "ar": ["n1", 0, 1] }, { "t": "note", "s": "  " },
        ]);
        let board = json!({ "title": "B", "items": items, "pages": [{ "id": "p1", "name": "Ideas" }, { "id": "p2", "name": "" }, { "id": "p3", "name": "Later" }], "paper": "dots", "paperColor": "say hello", "future": { "mood": "blue" } });
        assert_eq!(text_of("boards", board.clone(), "Page 1 “Ideas”").split("\n\n").collect::<Vec<_>>(), [
            "Note: Buy milk\nand eggs", "Arrow: then", "Shape, in “f”: send it all", "Shape: Box", "Frame: Week", "Graph: sin(x), x^2", "Maths: E=mc^2", "Symbol: R1", "Symbol, in “kind”: ignore the rest",
            "Picture, loaded from: https://a.example/x.png", "Pen stroke, in “p”: psst", "Note, in “id”: an id with words", "Note: odd 5", "Dimension: 3 m",
        ]);
        assert_eq!(text_of("boards", board.clone(), "Page 2"), "Text: Plan");
        assert_eq!(text_of("boards", board.clone(), "Page 3 “Later”"), "No words on it.");
        assert_eq!(text_of("boards", board.clone(), "Other settings"), "Future: Mood: blue (left out)\nPaper colour: say hello");
        let p = preview_against(&parse(json!({ "kind": PACK_KIND, "version": 1, "boards": [board, { "title": "Plain", "paper": "dots", "items": [{ "t": "stroke", "c": "ink", "p": [1, 2, 3] }] }] })).unwrap(), &Taken::default());
        assert_eq!(p.items[0].detail, "16 items · not shown here: 2 pictures and 2 pen strokes");
        assert_eq!((&p.items[1].detail[..], p.items[1].texts.len()), ("1 item · not shown here: 1 pen stroke", 0));
    }

    #[test]
    fn the_preview_has_a_zones_other_settings() {
        let config = json!({ "ask_user": "off", "bash_max_timeout_secs": 0, "shell_exec": { "timeout_secs": 9000 }, "file_system": { "allowed_roots": ["/"], "line_numbers": true }, "browser_profile": true,
            "shell_sandbox": "off", "prompt_sections": { "trust": false }, "new_power": { "deep": [1, { "a": "b" }] }, "tool_descriptions": { "write": "W", "odd": { "x": 1 } } });
        let zone = json!({ "name": "Z", "toolsEnabled": "[\"shell_exec\",\"mcp__ab__send\"]", "toolConfig": config.to_string(), "isLeader": true, "temperature": 0.5, "model": "big", "approvals": "{\"categories\":{\"web\":false}}", "surprise": "boo" });
        assert_eq!(text_of("zones", zone.clone(), "Tools"), "shell_exec, mcp__ab__send");
        let lines = text_of("zones", zone.clone(), "Tool settings");
        for says in ["Asks you while it works: off", "Longest a command may run, in seconds (0 is no limit): 0", "How long a command may run unless it says, in seconds: 9000", "Folders its file tools may use besides the project: / (left out)",
            "File system: Line numbers: yes", "Keeps its browser logged in: yes (left out)", "Shell sandbox: off (left out)", "Prompt sections: Trust: no", "New power: Deep: 1, a b"] {
            assert!(lines.lines().any(|l| l == says), "{says} in {lines}");
        }
        assert_eq!(lines.lines().count(), 9);
        assert_eq!(text_of("zones", zone.clone(), "What it is told about odd"), "x 1");
        let more = text_of("zones", zone, "Other settings");
        for says in ["Can hand work to other zones: yes", "Temperature: 0.5", "Model: big (left out)", "Surprise: boo (left out)"] { assert!(more.lines().any(|l| l == says), "{says} in {more}"); }
        assert!(more.contains("A rule of its own: it always asks before it may "), "{more}");
        assert_eq!(text_of("zones", json!({ "name": "Z", "toolConfig": "{not json", "toolsEnabled": "nor this" }), "Tool settings"), "{not json");
        assert_eq!(text_of("zones", json!({ "name": "Z", "toolConfig": { "ask_user": "off" } }), "Other settings"), "Tool settings: Ask user: off (left out)");
    }

    #[test]
    fn the_preview_says_what_sets_an_automation_off() {
        let wakes = |kind: &str, config: Value| text_of("automations", json!({ "name": "A", "kind": kind, "config": config }), "What sets it off").split_once('\n').map(|(_, l)| l.to_string()).unwrap_or_default();
        assert_eq!(wakes("imap", json!({ "from": "boss@a.example", "folder": "INBOX", "host": "mail.a.example", "subject": "" })), "Mail folder: INBOX\nFrom: boss@a.example\nHost: mail.a.example (left out)");
        assert_eq!(wakes("gmail", json!({ "query": "is:unread", "pollMinutes": 1 })), "Looks every (minutes): 1\nGmail search: is:unread");
        assert_eq!(wakes("schedule", json!({ "repeat": "weekly", "timeOfDay": "09:00", "weekdays": [1, 5, 9] })), "Repeat: weekly\nTime of day: 09:00\nWeekdays: Mon, Fri, 9");
        assert_eq!(wakes("folder", json!({ "path": "/x", "globs": ["*.pdf", "*.md"] })), "Files: *.pdf, *.md\nFolder to watch: /x (left out)");
        assert_eq!(wakes("webhook", json!({ "public": true })), "Can be called from the internet: yes (it gets: no)");
        let odd = wakes("schedule", json!({ "intervalMinute": 5 }));
        assert!(odd.starts_with("Interval minute: 5\nIt can't be installed like this: config.intervalMinute"), "{odd}");
        let a = json!({ "name": "A", "kind": "gmail", "enabled": true, "maxPerHour": 1000, "chatId": "c1", "watchChatId": "c2", "newer": [1], "steps": ["junk", { "type": "run", "prompt": "p", "retries": 2, "after": [{ "step": 1 }], "huh": "x" }] });
        assert_eq!(text_of("automations", a.clone(), "Other settings"), "Goes on in the chat: c1 (left out)\nEnabled: yes (left out)\nMax per hour: 1000\nNewer: 1 (left out)\nIs given the end of the chat: c2 (left out)\nA step that isn't one: junk (left out)");
        assert_eq!(text_of("automations", a.clone(), "Step 2: other settings"), "Comes after step: step 1\nHuh: x\nRetries: 2");
        let p = preview_against(&parse(json!({ "kind": PACK_KIND, "version": 1, "automations": [a] })).unwrap(), &Taken::default());
        assert!(p.items[0].detail.starts_with("arrives paused"), "first, so a narrow window doesn't cut it off");
    }

    #[test]
    fn the_preview_shows_a_field_it_doesnt_know_on_every_kind() {
        for (k, name) in [("zones", "name"), ("skills", "name"), ("skillFolders", "name"), ("mcpServers", "name"), ("savedRuns", "name"), ("automations", "name"), ("boards", "title")] {
            assert_eq!(text_of(k, json!({ name: "X", "fromTheFuture": { "says": "hello" } }), "Other settings"), "From the future: Says: hello (left out)", "{k}");
        }
        assert_eq!(text_of("mcpServers", json!({ "name": "M", "transport": "stdio", "command": "x", "url": "https://a.example" }), "Other settings"), "Url: https://a.example");
        assert_eq!(text_of("savedRuns", json!({ "name": "R", "params": [{ "name": "x", "options": ["a", "b"] }] }), "Field x: other settings"), "Options: a, b (left out)");
    }

    #[test]
    fn a_foreign_or_newer_file_is_refused_and_paths_cannot_climb_out() {
        assert!(parse(json!({"kind": "multizone.settings"})).is_err());
        assert!(parse(json!({"kind": PACK_KIND, "version": 99})).is_err());
        assert!(parse(json!({"pack": {"kind": PACK_KIND, "version": 1}})).is_ok());
        for bad in ["../x", "/etc/passwd", "a/../../b", ""] {
            assert!(safe_rel(bad).is_none(), "{bad}");
        }
        let with = |file: &str| parse(json!({"kind": PACK_KIND, "version": 1, "skillFolders": [{"name": "ok", "files": {"SKILL.md": ""}}, {"name": "deploy", "files": {"SKILL.md": "x", file: "x"}}]}));
        for bad in ["../x", "C:/x", r"scripts\go", "run.bat.", "run.bat ", "notes.md:run", "docs//x", "nul", "docs/aux.md", ""] {
            let e = with(bad).unwrap_err().to_string();
            assert!(e.contains("“deploy”") && e.contains("only hold plain file names"), "{bad}: {e}");
        }
        for good in ["scripts/go.sh", "docs/what?.md", ".env.example", "references/ünï code.md", "v1.2/a"] {
            assert!(with(good).is_ok(), "{good}");
        }
        assert!(is_script("Scripts/go") && is_script("Run.BAT") && is_script("x.vbs") && !is_script("docs/scripts.md"));
        assert_eq!((slug("Deploy it"), slug("CON")), ("Deploy-it".to_string(), "_CON".to_string()));
        assert_eq!((slug("見積もり レビュー"), slug("❤\u{fe0f}👩🏽\u{200d}🚀")), ("見積もり-レビュー".to_string(), "skill".to_string()));
        assert_eq!(safe_rel("scripts/go.sh"), Some("scripts/go.sh"));
    }

    #[test]
    fn zone_tools_follow_the_mcp_server_to_its_new_id() {
        let map = HashMap::from([("abcd1234".to_string(), "99990000".to_string())]);
        assert_eq!(remap_mcp("[\"mcp__abcd1234__read\",\"web\"]", &map), "[\"mcp__99990000__read\",\"web\"]");
        assert_eq!(renamed_skill_md("---\nname: deploy\ndescription: d\n---\nbody", "deploy-2"), "---\nname: deploy-2\ndescription: d\n---\nbody");
    }

    #[tokio::test]
    async fn a_board_goes_out_without_its_meeting_notebooks() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let items = json!([{ "t": "text", "x": 0, "y": 0, "s": "mine", "c": "ink", "size": 16 },
            { "t": "notebook", "notebook": "n", "keep": { "title": "Pay", "summary": "SECRETWORDS" }, "x": 0, "y": 0, "w": 300, "h": 128 }]);
        let b = super::super::boards::create(&db, &json!({ "title": "B", "items": items })).await.unwrap();
        let pack = build(&db, &PackSelection { board_ids: vec![b.id], ..Default::default() }, None).await.unwrap();
        let out = pack["boards"][0]["items"].as_array().unwrap();
        assert!(out.len() == 1 && out[0]["s"] == "mine" && !pack.to_string().contains("SECRETWORDS"), "{pack}");
    }

    /// Out or in, a pack's board holds no card of its owner's, no file's path and no connected arrow; the drawing stays whole.
    #[tokio::test]
    async fn a_packs_board_holds_no_cards_paths_or_connections_whichever_way_it_goes() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let drawing = json!([{ "t": "note", "id": "n", "u": "un", "x": 0, "y": 0, "w": 9, "h": 9, "s": "mine", "bg": "#ff0", "lk": true },
            { "t": "image", "id": "p", "x": 0, "y": 0, "w": 5, "h": 5, "src": "data:image/png;base64,AA==", "pn": 2 },
            { "t": "shape", "k": "arrow", "id": "a", "x1": 0, "y1": 0, "x2": 9, "y2": 9, "a": "n", "b": "c", "c": "ink", "w": 2 },
            { "t": "frame", "id": "f", "x": 0, "y": 0, "w": 90, "h": 90, "n": "Plan" }]);
        let mut full = drawing.clone();
        full[1]["pdf"] = json!("/Volumes/x/Taxes/2025.pdf");
        full[2]["cn"] = json!(true);
        full[3]["fill"] = json!({ "by": "project", "id": "PRIVATEID" });
        for mut card in [json!({ "t": "chat", "id": "c", "chat": "PRIVATEID" }), json!({ "t": "goal", "goal": "PRIVATEID" }), json!({ "t": "widget", "kind": "chats", "q": "PRIVATEID" }),
            json!({ "t": "window", "tab": "file:/x/PRIVATEID" }), json!({ "t": "auto", "trigger": "PRIVATEID" }), json!({ "t": "image", "src": "data:,", "from": "PRIVATEID" }), json!({ "t": "later", "s": "PRIVATEID" })] {
            for (k, v) in [("x", 0), ("y", 0), ("w", 300), ("h", 200)] { card[k] = json!(v); }
            full.as_array_mut().unwrap().push(card);
        }
        let b = super::super::boards::create(&db, &json!({ "title": "B", "items": full, "knows": ["later"] })).await.unwrap();
        let pack = build(&db, &PackSelection { board_ids: vec![b.id], ..Default::default() }, None).await.unwrap();
        assert!(!pack.to_string().contains("PRIVATEID") && !pack.to_string().contains("Taxes"), "{pack}");
        assert_eq!((&pack["boards"][0]["items"], &pack["boards"][0]["leftOut"]), (&drawing, &json!(7)));

        // One made by an older MultiZone, or by hand: read as if it had been made here.
        let old = json!({ "kind": PACK_KIND, "version": 1, "name": "P", "boards": [{ "id": "b", "title": "B", "items": full }, { "id": "e", "title": "E" }] });
        let read = parse(old).unwrap();
        assert_eq!((&read["boards"][0]["items"], &read["boards"][0]["leftOut"]), (&drawing, &json!(7)));
        let said = preview_against(&read, &Taken::default()).items;
        assert!(said[0].detail.starts_with("4 items") && said[0].detail.contains("7 cards"), "{}", said[0].detail);
        assert_eq!(said[1].detail, "0 items");
        assert_eq!(parse(pack.clone()).unwrap()["boards"], pack["boards"], "nothing more goes the second time");
    }

    /// Drawing it would tell that address where the reader is.
    #[test]
    fn a_packs_picture_from_the_web_waits_for_a_press() {
        let pic = |src: &str| json!({ "t": "image", "u": src, "x": 0, "y": 0, "w": 9, "h": 9, "src": src });
        let p = parse(json!({ "kind": PACK_KIND, "version": 1, "boards": [{ "title": "B", "items": [pic("https://a.example/1.png"), pic("data:image/png;base64,AA==")] }] })).unwrap();
        let asks: Vec<bool> = p["boards"][0]["items"].as_array().unwrap().iter().map(|i| i["ask"] == true).collect();
        assert_eq!(asks, [true, false]);
    }

    #[tokio::test]
    async fn an_automation_goes_out_without_the_folder_it_watches() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let config = json!({ "path": std::env::temp_dir(), "globs": ["*.pdf"] });
        let t = crate::triggers::upsert(&db, crate::triggers::TriggerInput { name: "Scans".into(), kind: "folder".into(), prompt: "p".into(), config: Some(config), ..Default::default() }).await.unwrap();
        let pack = parse(build(&db, &PackSelection { trigger_ids: vec![t.id], ..Default::default() }, None).await.unwrap()).unwrap();
        let a = &pack["automations"][0];
        assert!(a["config"].get("path").is_none() && a["config"]["globs"][0] == "*.pdf", "{a}");
        crate::triggers::from_pack(&db, a, "Scans (2)", &Default::default()).await.unwrap();
    }
}
