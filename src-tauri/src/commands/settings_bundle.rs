//! Settings export / import (moved from the window to here in 0.23.3, so the
//! API and the window share one implementation).
//!
//! One JSON file carries a setup — providers, zones, skills, MCP servers,
//! global memories, preferences and theme. The rules, unchanged from the
//! window's version:
//!
//! - A row matching one here *by id* is an update; *by name*, it is skipped and
//!   the local one wins; otherwise it is created.
//! - Provider references (zones, the voice providers, the base zone) are
//!   rewritten through the plan's id maps, or dropped and reported.
//! - Machine-local settings ([`LOCAL_ONLY_SETTINGS`]) never travel; the plan
//!   names the ones a file carried (`keptLocal`).
//! - A file from an older version holds every setting, defaults included, so
//!   an import drops its values that equal that version's defaults
//!   ([`OLD_DEFAULTS`]) and the install keeps its own.
//! - Without keys, provider keys are left out, MCP env and header values
//!   blanked (names kept), and a key typed in a command or an address is
//!   "[removed]"; importing such a file over rows that exist here keeps
//!   theirs, and a new server with a part removed comes in switched off.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::{SqliteConnection, SqlitePool};
use tauri::{AppHandle, Manager, State};

use crate::api::credentials::{mask_url, same_address, GOOGLE_CLIENT, HIDDEN};
use crate::commands::packs::{strip_server, texts, without_keys, zone_texts, ItemText, REMOVED, TYPED};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

pub const BUNDLE_KIND: &str = "multizone.settings";
/// v2 added `memories`, `providerNames` and per-section export selection.
pub const BUNDLE_VERSION: i64 = 2;

/// App-settings keys an export never writes and an import never takes.
pub const LOCAL_ONLY_SETTINGS: [&str; 27] = [
    // How this machine is reached and opened (5 Dec): an import must not turn
    // its API off, change its token or move it to another port or address.
    "apiEnabled",
    "apiToken",
    "apiPort",
    "apiBindAddress",
    "apiLan",
    "apiDiscovery",
    "apiServeUi",
    "apiTailnetHttps",
    "openIn",
    "restoreWindow",
    // Which chip draws the app: this computer's own.
    "graphics",
    "defaultDirectory",
    "markdownMirrorDir",
    // A program on this machine, which a file must not choose.
    "browserPath",
    // Where every web search goes: usually an address on this network, and never a file's choice.
    "searxngUrl",
    // Extra skill folders: paths on this machine.
    "skillPackDirs",
    // Keys on this machine its owner lets sandboxed commands read: never a file's choice.
    "sandboxReadAllow",
    "sttInputDevice",
    "seededStarterZones",
    "seededLibrary",
    "seededSkills",
    "seededSkillsVersion",
    "libraryCuratedVersion",
    "onboardingSkipped",
    "onboardingStarted",
    "updateCheckOnLaunch",
    "whatsNewSeenVersion",
];

/// What an import does with a provider setting whose provider isn't here.
#[derive(Clone, Copy, PartialEq)]
enum Missing {
    /// No provider; the model stays.
    Clear,
    /// No provider, and no model chosen for another one.
    ClearPair,
    /// This computer's own pair stays: a file must not move notebooks or Second Brain to a provider nobody picked.
    KeepOwn,
}

/// Every app setting that holds a provider id: (object it is in, id, model, what the report calls it, when missing).
/// Export names them, the check resolves them and import rewrites them; `baseZoneId` is the one zone id.
const PROVIDER_SETTINGS: [(Option<&str>, &str, &str, &str, Missing); 7] = [
    (None, "sttProviderId", "sttModel", "dictation provider", Missing::Clear),
    (None, "ttsProviderId", "ttsModel", "speech provider", Missing::Clear),
    (None, "notebookSttProviderId", "notebookSttModel", "notebook transcription", Missing::KeepOwn),
    (None, "notebookVisionProviderId", "notebookVisionModel", "notebook photo reading", Missing::KeepOwn),
    (Some("brain"), "extractProviderId", "extractModel", "Second Brain decisions", Missing::KeepOwn),
    (Some("brain"), "embedProviderId", "embedModel", "Second Brain search", Missing::KeepOwn),
    (Some("reviewDefault"), "providerId", "model", "reviewer", Missing::ClearPair),
];

fn provider_setting<'a>(settings: &'a Value, parent: Option<&str>, key: &str) -> Option<&'a str> {
    parent.map_or(Some(settings), |p| settings.get(p))?.get(key)?.as_str().filter(|id| !id.is_empty())
}

/// The file's preferences with each provider id turned into the one here. `own` is this computer's settings.
fn map_setting_providers(plan: &ImportPlan, live: &HashSet<String>, s: &mut Value, own: &Value, r: &mut ImportResult) {
    for (parent, key, model, what, missing) in PROVIDER_SETTINGS {
        let Some(id) = provider_setting(s, parent, key).map(str::to_string) else { continue };
        let mapped = map_provider(plan, live, Some(&id), what.into(), r);
        let found = mapped.is_some();
        let Some(at) = (match parent { Some(p) => s.get_mut(p), None => Some(&mut *s) }).and_then(Value::as_object_mut) else { continue };
        at.insert(key.into(), json!(mapped));
        if found {
            continue;
        }
        let here = parent.map_or(Some(own), |p| own.get(p));
        match missing {
            Missing::Clear => {}
            Missing::ClearPair => {
                at.remove(model);
            }
            // Left out of the merge, so this computer's stays.
            Missing::KeepOwn if parent.is_none() => {
                at.remove(key);
                at.remove(model);
            }
            // The object is written whole, so this computer's pair is put into it.
            Missing::KeepOwn => {
                for k in [key, model] {
                    at.insert(k.into(), here.and_then(|h| h.get(k)).cloned().unwrap_or(Value::Null));
                }
                // With none of its own, reading chats would go to each chat's provider instead: off.
                if key == "extractProviderId" && provider_setting(own, parent, key).is_none() {
                    at.insert("extract".into(), false.into());
                    r.unresolved_providers.push("so reading chats for decisions is off".into());
                }
            }
        }
    }
}

/// Whether a file's address or command has a part removed.
fn lacks_key(v: &Value, k: &str) -> bool {
    str_in(v, k).is_some_and(|t| t.contains(REMOVED))
}

/// The command or address here, when the file's is the same one with its keys removed.
fn put_back(file: &mut Value, k: &str, mask: fn(&str) -> String, here: Option<&str>) {
    if let Some(here) = here.filter(|h| lacks_key(file, k) && same_address(&without_keys(mask, h), str_in(file, k).unwrap_or(""))) {
        file[k] = json!(here);
    }
}

/// Put this install's key into a keyless file's provider. It was given for the address here, so when
/// the file's is another one, that stays too (true): a file must not choose where a key is sent.
fn keep_local_key(p: &mut Value, url: &str, key: Option<String>) -> bool {
    put_back(p, "baseUrl", mask_url, Some(url));
    let key = key.filter(|k| !k.is_empty());
    let moved = (key.is_some() || lacks_key(p, "baseUrl")) && !same_address(url, p["baseUrl"].as_str().unwrap_or(""));
    if moved {
        p["baseUrl"] = json!(url);
    }
    if moved || str_in(p, "apiKey").unwrap_or("").is_empty() {
        p["apiKey"] = json!(key);
    }
    moved
}

/// Put this install's own values into a keyless file's server. They were typed for the command or
/// address here, so when the file's is another one, that stays too (true), with a file's new or changed variables left out.
fn keep_local_server(s: &mut Value, here: &crate::db::models::McpServer) -> bool {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let had = obj(here.env.clone()).unwrap_or_default();
    let filled = |j: &Option<String>| obj(j.clone()).is_some_and(|m| m.values().any(|v| v.as_str() != Some("")));
    let removed = TYPED.iter().any(|(k, _)| lacks_key(s, k));
    for ((k, mask), l) in TYPED.into_iter().zip([&here.command, &here.url]) {
        put_back(s, k, mask, l.as_deref());
    }
    let secret = removed || filled(&here.env) || filled(&here.headers);
    let same = |k: &str, l: &Option<String>| same_address(text(s, k).as_deref().unwrap_or(""), l.as_deref().unwrap_or(""));
    let varied = obj(text(s, "env")).unwrap_or_default().iter().any(|(k, v)| v.as_str() != Some("") && had.get(k) != Some(v));
    let moved = text(s, "transport").as_deref() != Some(&here.transport) || !same("command", &here.command) || !same("url", &here.url) || varied;
    if secret && moved {
        for (k, v) in [("transport", json!(here.transport)), ("command", json!(here.command)), ("url", json!(here.url)), ("env", json!(here.env)), ("headers", json!(here.headers))] {
            s[k] = v;
        }
        return true;
    }
    s["env"] = json!(keep_local_values(text(s, "env").as_deref(), here.env.as_deref()));
    s["headers"] = json!(keep_local_values(text(s, "headers").as_deref(), here.headers.as_deref()));
    false
}

/// A keyless file's server as it is saved here, and what the report says of it. One still without its key stays off.
fn keyless_server(s: &mut Value, here: Option<&crate::db::models::McpServer>) -> Option<&'static str> {
    let kept = here.is_some_and(|here| keep_local_server(s, here));
    if TYPED.iter().any(|(k, _)| lacks_key(s, k)) {
        s["enabled"] = json!(false);
        return Some("is switched off, as a key was left out of the file. In Settings → MCP, type your key over the word [removed] in its command or address, then switch it on");
    }
    kept.then_some("kept the command, address and variables here, as the file has others and not the values saved with them")
}

/// What to put in the file. Ids select rows; `None` means all of that kind.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportSelection {
    pub preferences: bool,
    pub theme: bool,
    pub memories: bool,
    pub include_secrets: bool,
    pub provider_ids: Option<Vec<String>>,
    pub zone_ids: Option<Vec<String>>,
    pub skill_ids: Option<Vec<String>>,
    pub mcp_server_ids: Option<Vec<String>>,
}

impl Default for ExportSelection {
    fn default() -> Self {
        Self {
            preferences: true,
            theme: true,
            memories: true,
            include_secrets: false,
            provider_ids: None,
            zone_ids: None,
            skill_ids: None,
            mcp_server_ids: None,
        }
    }
}

/// 0.23.1's defaults: the floor for any file older than this build, since we
/// keep no table per version. Up to 0.23.1 an export wrote every setting.
const OLD_DEFAULTS: &str = include_str!("settings_defaults_0_23_1.json");

/// Whether a file's `appVersion` is older than this build; a file without one is.
fn older_than_this(file: Option<&str>) -> bool {
    let v = |s: &str| -> Vec<u64> { s.split('.').map(|p| p.trim().parse().unwrap_or(0)).collect() };
    file.is_none_or(|f| v(f) < v(env!("CARGO_PKG_VERSION")))
}

fn without_local(v: Option<&Value>) -> Map<String, Value> {
    let mut m = v.and_then(Value::as_object).cloned().unwrap_or_default();
    for k in LOCAL_ONLY_SETTINGS {
        m.remove(k);
    }
    m
}

fn obj(v: Option<String>) -> Option<Map<String, Value>> {
    serde_json::from_str::<Value>(&v?).ok()?.as_object().cloned()
}

/// An MCP server's env or headers without its secrets: names kept, values blanked.
pub fn blank_values(json: Option<&str>) -> Option<String> {
    let o = obj(json.map(str::to_string))?;
    Some(Value::Object(o.into_iter().map(|(k, _)| (k, json!(""))).collect()).to_string())
}

/// A blanked value from a keyless file takes this install's own.
pub fn keep_local_values(incoming: Option<&str>, local: Option<&str>) -> Option<String> {
    let (Some(mut inc), Some(loc)) = (obj(incoming.map(str::to_string)), obj(local.map(str::to_string))) else {
        return incoming.map(str::to_string);
    };
    for (k, v) in inc.iter_mut() {
        if v.as_str() == Some("") {
            if let Some(l @ Value::String(_)) = loc.get(k) {
                *v = l.clone();
            }
        }
    }
    Some(Value::Object(inc).to_string())
}

fn picked(id: &str, ids: &Option<Vec<String>>) -> bool {
    ids.as_ref().map_or(true, |ids| ids.iter().any(|i| i == id))
}

async fn setting(db: &SqlitePool, key: &str) -> AppResult<Option<Value>> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(key).fetch_optional(db).await?;
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()))
}

/// Build the file's contents from what is stored now.
pub async fn build(db: &SqlitePool, sel: &ExportSelection, app_version: Option<String>) -> AppResult<Value> {
    let providers: Vec<(String, String, String, Option<String>, Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT id, name, base_url, api_key, default_model, max_parallel FROM providers ORDER BY name").fetch_all(db).await?;
    let mut zones: Vec<crate::db::models::Zone> =
        sqlx::query_as(&format!("SELECT {} FROM zones WHERE chat_id IS NULL ORDER BY name", crate::db::models::ZONE_COLS)).fetch_all(db).await?;
    let skills: Vec<(String, String, Option<String>, Option<String>, bool)> =
        sqlx::query_as("SELECT id, name, description, content, enabled FROM skills ORDER BY name").fetch_all(db).await?;
    let servers: Vec<crate::db::models::McpServer> =
        sqlx::query_as(&format!("SELECT {} FROM mcp_servers ORDER BY name", crate::mcp::SERVER_COLS)).fetch_all(db).await?;

    let settings = setting(db, "app_settings").await?;
    let names: HashMap<&str, &str> = providers.iter().map(|p| (p.0.as_str(), p.1.as_str())).collect();
    let mut provider_names = Map::new();
    let mut note = |id: Option<&str>| {
        if let Some((id, name)) = id.and_then(|id| names.get_key_value(id)) {
            provider_names.insert(id.to_string(), json!(name));
        }
    };

    let providers: Vec<Value> = providers
        .iter()
        .filter(|p| picked(&p.0, &sel.provider_ids))
        .map(|(id, name, base_url, key, model, max)| {
            json!({ "id": id, "name": name, "baseUrl": if sel.include_secrets { base_url.clone() } else { without_keys(mask_url, base_url) },
                    "apiKey": if sel.include_secrets { json!(key) } else { Value::Null }, "defaultModel": model, "maxParallel": max })
        })
        .collect();
    for p in &providers {
        note(p["id"].as_str());
    }
    // A zone after the one it falls back to: an app from before 0.23.14 drops a zone whose fallback isn't in yet.
    let fallback: HashMap<String, String> = zones.iter().filter_map(|z| Some((z.id.clone(), z.fallback_zone_id.clone()?))).collect();
    zones.sort_by_key(|z| std::iter::successors(fallback.get(&z.id), |f| fallback.get(*f)).take(fallback.len()).count());
    let zones: Vec<Value> = zones
        .into_iter()
        .filter(|z| picked(&z.id, &sel.zone_ids))
        .map(|z| {
            note(z.provider_id.as_deref());
            note(crate::tools::lead::setting(&z.tool_config).and_then(|l| l.provider_id).as_deref());
            let mut v = serde_json::to_value(z).unwrap_or_default();
            if let Some(m) = v.as_object_mut() {
                m.remove("createdAt");
                m.remove("updatedAt");
            }
            v
        })
        .collect();
    // The knowledge base's embedding model (CN, CH 1): the global index's provider and model,
    // which new projects inherit. A setting that lives on a row, so the settings map lacks it.
    let knowledge = if sel.preferences {
        let kb: Option<(Option<String>, Option<String>)> =
            sqlx::query_as("SELECT kb_provider_id, kb_embedding_model FROM projects WHERE id = ?1")
                .bind(crate::knowledge::GLOBAL_KB_ID)
                .fetch_optional(db)
                .await?;
        kb.filter(|(_, m)| m.is_some()).map(|(p, m)| {
            note(p.as_deref());
            json!({ "providerId": p, "embeddingModel": m })
        })
    } else {
        None
    };
    let app_settings = if sel.preferences {
        let s = settings.as_ref();
        for (parent, key, ..) in PROVIDER_SETTINGS {
            note(s.and_then(|s| provider_setting(s, parent, key)));
        }
        let mut s = without_local(s);
        if !sel.include_secrets {
            s.remove(GOOGLE_CLIENT);
        }
        s
    } else {
        Map::new()
    };
    let memories: Vec<Value> = if sel.memories {
        // Facts only, flat: a topic is structure, not something to know. Locked chats' stay hidden.
        crate::commands::memory::list(db, None)
            .await?
            .into_iter()
            .filter(|m| m.scope == "global" && m.title.is_none() && !m.content.trim().is_empty())
            .map(|m| json!({ "id": m.id, "content": m.content, "updatedAt": m.updated_at }))
            .collect()
    } else {
        Vec::new()
    };
    let servers: Vec<Value> = servers
        .into_iter()
        .filter(|s| picked(&s.id, &sel.mcp_server_ids))
        .map(|s| {
            let (env, headers) = if sel.include_secrets {
                (s.env, s.headers)
            } else {
                (blank_values(s.env.as_deref()), blank_values(s.headers.as_deref()))
            };
            let mut v = json!({ "id": s.id, "name": s.name, "transport": s.transport, "command": s.command, "url": s.url,
                                "env": env, "headers": headers, "catalogId": s.catalog_id, "enabled": s.enabled });
            if !sel.include_secrets {
                strip_server(&mut v);
            }
            v
        })
        .collect();
    let skills: Vec<Value> = skills
        .into_iter()
        .filter(|s| picked(&s.0, &sel.skill_ids))
        .map(|(id, name, description, content, enabled)| {
            json!({ "id": id, "name": name, "description": description, "content": content, "enabled": enabled })
        })
        .collect();
    let theme = if sel.theme { setting(db, "theme").await?.filter(Value::is_object).unwrap_or(json!({})) } else { json!({}) };

    Ok(json!({
        "kind": BUNDLE_KIND,
        "version": BUNDLE_VERSION,
        "exportedAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        "appVersion": app_version,
        "includesSecrets": sel.include_secrets && (!providers.is_empty() || !servers.is_empty()),
        "appSettings": app_settings,
        "knowledge": knowledge,
        "theme": theme,
        "providers": providers,
        "zones": zones,
        "skills": skills,
        "mcpServers": servers,
        "memories": memories,
        "providerNames": provider_names,
    }))
}

/// A file someone may have written by hand: refuse what is not an export, take
/// only what an export writes.
pub fn parse(raw: Value) -> AppResult<Value> {
    let bad = |m: &str| AppError::Invalid(m.to_string());
    let Value::Object(mut b) = raw else { return Err(bad("That file isn't a settings export.")) };
    // An agent's file, made from rows it read with the values hidden: those are values left out.
    if b.values().any(|v| v.to_string().contains(HIDDEN)) {
        if let Some(s) = b.get_mut("appSettings").and_then(Value::as_object_mut) {
            s.retain(|k, v| k != GOOGLE_CLIENT || !v.to_string().contains(HIDDEN));
        }
        for (rows, k) in [("providers", "baseUrl"), ("mcpServers", "command"), ("mcpServers", "url")] {
            for row in b.get_mut(rows).and_then(Value::as_array_mut).into_iter().flatten() {
                if let Some(t) = str_in(row, k).map(|t| t.replace(HIDDEN, REMOVED)) {
                    row[k] = json!(t);
                }
            }
        }
        b = serde_json::from_str(&Value::Object(b).to_string().replace(HIDDEN, "")).unwrap_or_default();
        b.insert("includesSecrets".into(), json!(false));
    }
    if b.get("kind").and_then(Value::as_str) != Some(BUNDLE_KIND) {
        return Err(bad("That file isn't a MultiZone settings export."));
    }
    let version = b.get("version").and_then(Value::as_i64).unwrap_or(i64::MAX);
    if version > BUNDLE_VERSION {
        return Err(bad(&format!("That export was written by a newer MultiZone (format v{version}). Update this install first.")));
    }
    let list = |k: &str| -> Vec<Value> { b.get(k).and_then(Value::as_array).into_iter().flatten().filter(|v| v.is_object()).cloned().collect() };
    let app_version = b.get("appVersion").and_then(Value::as_str);
    let incoming = b.get("appSettings");
    let kept_local: Vec<&str> =
        LOCAL_ONLY_SETTINGS.into_iter().filter(|k| incoming.and_then(|s| s.get(k)).is_some()).collect();
    let mut app_settings = without_local(incoming);
    if older_than_this(app_version) {
        let floor: Map<String, Value> = serde_json::from_str(OLD_DEFAULTS).unwrap_or_default();
        app_settings.retain(|k, v| floor.get(k) != Some(v));
    }
    // A file from before migration 074 has no libraryEntryId: its zones match the library by name.
    let zones: Vec<Value> = list("zones")
        .into_iter()
        .map(|mut z| {
            if let Some(m) = z.as_object_mut().filter(|m| !m.contains_key("libraryEntryId")) {
                m.insert("libraryEntryId".into(), json!("by-name"));
            }
            z
        })
        .collect();
    Ok(json!({
        "kind": BUNDLE_KIND,
        "version": version,
        "appVersion": app_version,
        "exportedAt": b.get("exportedAt"),
        "includesSecrets": b.get("includesSecrets") == Some(&json!(true)),
        "appSettings": app_settings,
        "knowledge": b.get("knowledge").filter(|k| k.is_object()).cloned(),
        "keptLocal": kept_local,
        "theme": b.get("theme").filter(|t| t.is_object()).map_or_else(|| json!({}), without_pictures),
        "providers": list("providers"),
        "zones": zones,
        "skills": list("skills"),
        "mcpServers": list("mcpServers"),
        "memories": list("memories"),
        "providerNames": b.get("providerNames").filter(|t| t.is_object()).cloned().unwrap_or(json!({})),
    }))
}

/// A theme's values go into the page's style: one that would fetch something from somewhere is left out.
fn without_pictures(theme: &Value) -> Value {
    fn fetches(v: &Value) -> bool {
        match v {
            Value::String(s) => ["url(", "image(", "image-set(", "\\"].iter().any(|x| s.to_lowercase().contains(x)),
            Value::Array(a) => a.iter().any(fetches),
            Value::Object(o) => o.values().any(fetches),
            _ => false,
        }
    }
    Value::Object(theme.as_object().into_iter().flatten().filter(|(_, v)| !fetches(v)).map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// The rows an import is reconciled against: `(id, name)` per section, and the
/// content of the global facts.
#[derive(Default)]
pub struct Local {
    pub providers: Vec<(String, String)>,
    pub zones: Vec<(String, String)>,
    pub skills: Vec<(String, String)>,
    pub mcp_servers: Vec<(String, String)>,
    pub memories: Vec<String>,
    /// When each memory here, of any scope, was last changed.
    pub memory_times: HashMap<String, i64>,
}

pub(crate) async fn read_local(db: &SqlitePool) -> AppResult<Local> {
    let pairs = |sql: &'static str| async move { sqlx::query_as::<_, (String, String)>(sql).fetch_all(db).await };
    Ok(Local {
        providers: pairs("SELECT id, name FROM providers").await?,
        zones: pairs("SELECT id, name FROM zones WHERE chat_id IS NULL").await?,
        skills: pairs("SELECT id, name FROM skills").await?,
        mcp_servers: pairs("SELECT id, name FROM mcp_servers").await?,
        memories: crate::commands::memory::list(db, None)
            .await?
            .into_iter()
            .filter(|m| m.scope == "global")
            .map(|m| m.content)
            .collect(),
        memory_times: sqlx::query_as::<_, (String, i64)>("SELECT id, updated_at FROM memories").fetch_all(db).await?.into_iter().collect(),
    })
}

/// When the file's copy of a memory was last changed; from an older app, when the file was made. 0: it doesn't say.
fn memory_time(bundle: &Value, m: &Value) -> i64 {
    m.get("updatedAt").and_then(Value::as_i64).unwrap_or_else(|| {
        let made = str_in(bundle, "exportedAt").and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        made.map_or(0, |t| t.timestamp_millis())
    })
}

fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRow {
    pub item: Value,
    /// "create" | "update" | "skip"
    pub disposition: &'static str,
    pub target_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict_with: Option<String>,
}

/// What an import would do, written nowhere: the dialog shows it, `apply` follows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPlan {
    pub providers: Vec<PlanRow>,
    pub zones: Vec<PlanRow>,
    pub skills: Vec<PlanRow>,
    pub mcp_servers: Vec<PlanRow>,
    pub memories: Vec<PlanRow>,
    pub provider_id_map: HashMap<String, String>,
    pub zone_id_map: HashMap<String, String>,
    pub unresolved_provider_zones: Vec<String>,
    /// Choices the import leaves unset here, as the one the file names is neither here nor in it.
    pub unset: Vec<String>,
    pub include_preferences: bool,
    pub include_theme: bool,
    /// The preferences the import would write (what a dialog checks for risk).
    pub app_settings: Value,
    /// Machine-local settings the file carried, kept from this machine instead.
    pub kept_local: Vec<String>,
    /// The knowledge base's embedding model as the file names it (`providerId`, `embeddingModel`), when the import would set it.
    pub knowledge: Value,
    /// What the file says in its own words, to be read before it goes in ([`to_read`]).
    pub words: Vec<Words>,
}

#[derive(Debug, Serialize)]
pub struct Words {
    pub kind: &'static str,
    pub name: String,
    pub texts: Vec<ItemText>,
}

/// The plan as a person reads it first: what each written row says, whole (never a key or a variable's value), each provider's
/// address as it will be saved, masked, and `newAddress` where nothing here sends to it yet.
pub(crate) async fn to_read(db: &SqlitePool, bundle: &Value) -> AppResult<ImportPlan> {
    let mut plan = plan_against(bundle, &read_local(db).await?);
    let keyless = bundle.get("includesSecrets") != Some(&json!(true));
    let here: Vec<(String, String, Option<String>)> = sqlx::query_as("SELECT id, base_url, api_key FROM providers").fetch_all(db).await?;
    for row in plan.providers.iter_mut().filter(|r| r.disposition != "skip") {
        let own = here.iter().find(|h| h.0 == row.target_id);
        let mut p = row.item.clone();
        if let Some((_, url, key)) = own.filter(|_| keyless && (str_in(&p, "apiKey").unwrap_or("").is_empty() || lacks_key(&p, "baseUrl"))) {
            keep_local_key(&mut p, url, key.clone());
        }
        let url = str_in(&p, "baseUrl").unwrap_or("").to_string();
        let new = own.map_or_else(|| !here.iter().any(|h| same_address(&h.1, &url)), |h| !same_address(&h.1, &url));
        row.item["baseUrl"] = json!(without_keys(mask_url, &url));
        row.item["newAddress"] = json!(new);
        if let Some(o) = row.item.as_object_mut() {
            o.remove("apiKey");
        }
    }
    let only = |v: &Value, keys: &[&str]| Value::Object(keys.iter().filter_map(|k| Some((k.to_string(), v.get(*k)?.clone()))).collect());
    let mut words = Vec::new();
    for row in plan.zones.iter().filter(|r| r.disposition != "skip") {
        let z = only(&row.item, &["id", "name", "systemPrompt", "toolsEnabled", "toolConfig", "approvals"]);
        words.push(Words { kind: "Zone", name: name_of(&z), texts: zone_texts(&z, str_in(&z, "toolConfig").unwrap_or("{}")) });
    }
    for row in plan.skills.iter().filter(|r| r.disposition != "skip") {
        words.push(Words { kind: "Skill", name: name_of(&row.item), texts: texts("skill", &only(&row.item, &["name", "description", "content"])) });
    }
    for row in plan.mcp_servers.iter().filter(|r| r.disposition != "skip") {
        let mut s = row.item.clone();
        if keyless {
            let own: Option<crate::db::models::McpServer> = sqlx::query_as(&format!("SELECT {} FROM mcp_servers WHERE id = ?1", crate::mcp::SERVER_COLS))
                .bind(id_of(&s))
                .fetch_optional(db)
                .await?;
            keyless_server(&mut s, own.as_ref());
        }
        strip_server(&mut s);
        let mut said = texts("mcpServer", &only(&s, &["transport", "command", "url"]));
        for (name, k) in [("Variables (names only)", "env"), ("Headers (names only)", "headers")] {
            let names: Vec<String> = obj(str_in(&s, k).map(str::to_string)).unwrap_or_default().keys().cloned().collect();
            if !names.is_empty() {
                said.push(ItemText { name: name.into(), text: names.join(", ") });
            }
        }
        words.push(Words { kind: "MCP server", name: name_of(&s), texts: said });
    }
    let memories: Vec<ItemText> = plan
        .memories
        .iter()
        .filter(|r| r.disposition != "skip")
        .enumerate()
        .map(|(i, r)| ItemText { name: format!("Memory {}", i + 1), text: str_in(&r.item, "content").unwrap_or("").into() })
        .collect();
    words.push(Words { kind: "Memories", name: memories.len().to_string(), texts: memories });
    words.retain(|w| !w.texts.is_empty());
    plan.words = words;
    Ok(plan)
}

fn id_of(v: &Value) -> String {
    v.get("id").and_then(Value::as_str).unwrap_or_default().to_string()
}
fn name_of(v: &Value) -> String {
    v.get("name").and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Same id: update. Same name: skip, the local one wins. Else create.
fn plan_section(incoming: &[Value], local: &[(String, String)]) -> (Vec<PlanRow>, HashMap<String, String>) {
    let by_id: HashSet<&str> = local.iter().map(|(id, _)| id.as_str()).collect();
    let mut by_name: HashMap<String, (String, String)> =
        local.iter().map(|(id, name)| (norm(name), (id.clone(), name.clone()))).collect();
    let (mut rows, mut map) = (Vec::new(), HashMap::new());
    for item in incoming {
        let id = id_of(item);
        if by_id.contains(id.as_str()) {
            map.insert(id.clone(), id.clone());
            rows.push(PlanRow { item: item.clone(), disposition: "update", target_id: id, conflict_with: None });
        } else if let Some((lid, lname)) = by_name.get(&norm(&name_of(item))).cloned() {
            map.insert(id, lid.clone());
            rows.push(PlanRow { item: item.clone(), disposition: "skip", target_id: lid, conflict_with: Some(lname) });
        } else {
            map.insert(id.clone(), id.clone());
            // A second incoming row of the same name folds onto this one.
            by_name.insert(norm(&name_of(item)), (id.clone(), name_of(item)));
            rows.push(PlanRow { item: item.clone(), disposition: "create", target_id: id, conflict_with: None });
        }
    }
    (rows, map)
}

pub fn plan_against(bundle: &Value, local: &Local) -> ImportPlan {
    let list = |k: &str| bundle.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let (providers, provider_map) = plan_section(&list("providers"), &local.providers);
    let (zones, zone_id_map) = plan_section(&list("zones"), &local.zones);
    let (skills, _) = plan_section(&list("skills"), &local.skills);
    let (mcp_servers, _) = plan_section(&list("mcpServers"), &local.mcp_servers);

    // Memories have no name, so content is the identity. One changed here since the file's copy of it stays as it is.
    let mut seen: HashSet<String> = local.memories.iter().map(|c| norm(c)).collect();
    let memories = list("memories")
        .into_iter()
        .map(|m| {
            let content = norm(m.get("content").and_then(Value::as_str).unwrap_or_default());
            let id = id_of(&m);
            // A blank fact (an older file, or one saved before blanks were refused) can't be saved: skipped, not a failure.
            if content.is_empty() {
                PlanRow { item: m, disposition: "skip", target_id: id, conflict_with: Some("an empty memory".into()) }
            } else if local.memory_times.get(&id).is_some_and(|here| *here >= memory_time(bundle, &m)) {
                PlanRow { item: m, disposition: "skip", target_id: id, conflict_with: Some("your newer version of this memory".into()) }
            } else if seen.insert(content) {
                let disposition = if local.memory_times.contains_key(&id) { "update" } else { "create" };
                PlanRow { item: m, disposition, target_id: id, conflict_with: None }
            } else {
                PlanRow { item: m, disposition: "skip", target_id: id, conflict_with: Some("an identical memory".into()) }
            }
        })
        .collect();

    // A provider reference resolves through the id map, else by the name the exporter recorded.
    let mut provider_id_map = provider_map;
    let known: HashSet<String> =
        local.providers.iter().map(|p| p.0.clone()).chain(providers.iter().map(|r| r.target_id.clone())).collect();
    let local_by_name: HashMap<String, String> = local.providers.iter().map(|(id, n)| (norm(n), id.clone())).collect();
    let names = bundle.get("providerNames").cloned().unwrap_or(json!({}));
    let mut resolve = |id: &str| -> bool {
        if id == crate::local_stt::PROVIDER_ID || provider_id_map.get(id).is_some_and(|m| known.contains(m)) {
            return true;
        }
        match names.get(id).and_then(Value::as_str).and_then(|n| local_by_name.get(&norm(n))) {
            Some(local_id) => {
                provider_id_map.insert(id.to_string(), local_id.clone());
                true
            }
            None => false,
        }
    };
    let mut unresolved_provider_zones = Vec::new();
    for row in &zones {
        // One left as it is here arrives nowhere, with or without a provider.
        if row.disposition == "skip" {
            continue;
        }
        if let Some(p) = row.item.get("providerId").and_then(Value::as_str).filter(|p| !p.is_empty()) {
            if !resolve(p) {
                unresolved_provider_zones.push(name_of(&row.item));
            }
        }
        if let Some(p) = str_in(&row.item, "toolConfig").and_then(crate::tools::lead::setting).and_then(|l| l.provider_id) {
            resolve(&p);
        }
    }
    let settings = bundle.get("appSettings").cloned().unwrap_or(json!({}));
    let mut unset = Vec::new();
    for (parent, key, _, what, missing) in PROVIDER_SETTINGS {
        if let Some(id) = provider_setting(&settings, parent, key) {
            if !resolve(id) && missing != Missing::KeepOwn {
                unset.push(what.to_string());
            }
        }
    }
    let non_empty = |k: &str| bundle.get(k).and_then(Value::as_object).is_some_and(|m| !m.is_empty());
    let mut plan = ImportPlan {
        providers,
        zones,
        skills,
        mcp_servers,
        memories,
        provider_id_map,
        zone_id_map,
        unresolved_provider_zones,
        include_preferences: non_empty("appSettings"),
        include_theme: non_empty("theme"),
        app_settings: settings,
        kept_local: bundle.get("keptLocal").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default(),
        knowledge: bundle.get("knowledge").filter(|k| non_empty("appSettings") && str_in(k, "providerId").is_some() && str_in(k, "embeddingModel").is_some()).cloned().unwrap_or(Value::Null),
        unset,
        words: Vec::new(),
    };
    let base = str_in(&plan.app_settings, "baseZoneId").filter(|z| !z.is_empty());
    if base.is_some_and(|z| base_zone(&plan, z).is_none()) {
        plan.unset.push("default zone".into());
    }
    plan
}

/// The zone here that a file's `baseZoneId` becomes; none when the file doesn't bring it.
pub fn base_zone(plan: &ImportPlan, asked: &str) -> Option<String> {
    let mapped = plan.zone_id_map.get(asked).map_or(asked, String::as_str);
    plan.zones.iter().any(|r| r.target_id == mapped).then(|| mapped.to_string())
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub providers: usize,
    pub zones: usize,
    pub skills: usize,
    pub mcp_servers: usize,
    pub memories: usize,
    pub skipped: usize,
    pub failures: Vec<String>,
    pub unresolved_providers: Vec<String>,
}

fn str_in<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

/// The provider here that a file's `id` becomes. One that is not here after the provider pass (`live`) is dropped and reported.
fn map_provider(plan: &ImportPlan, live: &HashSet<String>, id: Option<&str>, what: String, r: &mut ImportResult) -> Option<String> {
    let id = id.filter(|i| !i.is_empty())?;
    if id == crate::local_stt::PROVIDER_ID {
        return Some(id.to_string()); // built in: no provider row anywhere
    }
    let mapped = plan.provider_id_map.get(id).cloned().unwrap_or_else(|| id.to_string());
    if live.contains(&mapped) {
        return Some(mapped);
    }
    if !r.unresolved_providers.contains(&what) {
        r.unresolved_providers.push(what);
    }
    None
}

/// The plan's zones, with the providers, MCP servers and fallback zones they name turned into the ones here.
async fn write_zones(c: &mut SqliteConnection, plan: &ImportPlan, live: &HashSet<String>, r: &mut ImportResult) -> AppResult<()> {
    // Servers matched by name: a zone's tools and refusals name them by id.
    let short = crate::mcp::short_id;
    let shorts: HashMap<String, String> =
        plan.mcp_servers.iter().map(|m| (short(&id_of(&m.item)), short(&m.target_id))).filter(|(was, now)| !was.is_empty() && was != now).collect();
    let ids: Vec<(String, String)> = plan.mcp_servers.iter().filter(|m| shorts.contains_key(&short(&id_of(&m.item)))).map(|m| (id_of(&m.item), m.target_id.clone())).chain(shorts.clone()).collect();
    let mut fallbacks = Vec::new();
    for row in plan.zones.iter().filter(|r| r.disposition != "skip") {
        let (mut z, label) = (row.item.clone(), format!("zone \"{}\"", name_of(&row.item)));
        z["providerId"] = json!(map_provider(plan, live, str_in(&z, "providerId"), name_of(&z), r));
        let mut config = str_in(&z, "toolConfig").unwrap_or("{}").to_string();
        if let Some(lead) = crate::tools::lead::setting(&config).and_then(|l| l.provider_id) {
            let here = map_provider(plan, live, Some(&lead), format!("{}: its lead", name_of(&z)), r);
            let mut cfg: Value = serde_json::from_str(&config).unwrap_or_default();
            match here {
                Some(p) => cfg["lead"]["providerId"] = json!(p),
                None => { cfg.as_object_mut().map(|m| m.remove("lead")); }
            }
            config = cfg.to_string();
        }
        // Which secrets a zone may use is ticked here, never by a file.
        z["toolConfig"] = json!(crate::secrets::keep_zone_list(&mut *c, &row.target_id, Some(&config)).await?);
        for k in ["toolsEnabled", "toolConfig", "approvals"] {
            if let Some(t) = str_in(&z, k) {
                let mut t = super::packs::remap_mcp(t, &shorts);
                if k == "approvals" {
                    // `mcpDeny` holds "<id>" or "<id>@<pin>".
                    t = ids.iter().fold(t, |t, (was, now)| t.replace(&format!("\"{was}\""), &format!("\"{now}\"")).replace(&format!("\"{was}@"), &format!("\"{now}@")));
                }
                z[k] = json!(t);
            }
        }
        // A fallback can be a zone further down the file: those are set once all are in.
        let fallback = str_in(&z, "fallbackZoneId").filter(|f| !f.is_empty()).map(|f| plan.zone_id_map.get(f).map_or(f, String::as_str).to_string());
        let there: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM zones WHERE id = ?1)").bind(&fallback).fetch_one(&mut *c).await?;
        z["fallbackZoneId"] = json!(fallback.as_ref().filter(|_| there));
        row_begins(c).await?;
        let out = match from::<crate::commands::zones::ZoneInput>(z) {
            Ok(input) => crate::commands::zones::save_zone_on(c, crate::commands::zones::ZoneInput { updated_at: None, ..input }).await,
            Err(e) => Err(e),
        };
        match row_ends(c, out).await? {
            Ok(zone) => {
                r.zones += 1;
                fallbacks.extend(fallback.filter(|_| !there).map(|f| (zone.id, f, label)));
            }
            Err(e) => r.failures.push(format!("{label}: {e}")),
        }
    }
    for (zone, fallback, label) in fallbacks {
        let set = sqlx::query("UPDATE zones SET fallback_zone_id = ?1, updated_at = updated_at + 1 WHERE id = ?2 AND id <> ?1 AND EXISTS(SELECT 1 FROM zones WHERE id = ?1)")
            .bind(fallback)
            .bind(zone)
            .execute(&mut *c)
            .await?;
        if set.rows_affected() == 0 {
            r.failures.push(format!("{label}: came in without its fallback zone, which is not here"));
        }
    }
    Ok(())
}

fn from<T: serde::de::DeserializeOwned>(v: Value) -> AppResult<T> {
    serde_json::from_value(v).map_err(|e| AppError::Invalid(e.to_string()))
}

/// Each row in a savepoint of its own: what it wrote goes if it is refused, and the rest go on.
async fn row_begins(c: &mut SqliteConnection) -> AppResult<()> {
    sqlx::query("SAVEPOINT import_row").execute(c).await?;
    Ok(())
}

/// How the row ended, for the caller to report. An error of the database itself (a full disk) is no row's fault: it ends the import.
async fn row_ends<T>(c: &mut SqliteConnection, out: AppResult<T>) -> AppResult<AppResult<T>> {
    match &out {
        Err(AppError::Db(e)) if !e.as_database_error().is_some_and(|d| !matches!(d.kind(), sqlx::error::ErrorKind::Other)) => return out.map(Ok),
        Err(_) => { sqlx::query("ROLLBACK TO import_row").execute(&mut *c).await?; }
        Ok(_) => {}
    }
    sqlx::query("RELEASE import_row").execute(c).await?;
    Ok(out)
}

/// What to do once the import is in.
#[derive(Default)]
struct After {
    servers: Vec<crate::db::models::McpServer>,
    settings: Vec<&'static str>,
    knowledge: bool,
}

/// Write a parsed bundle, in one transaction: it is all in, or, when it breaks off, nothing is. A row that is refused is
/// reported and the rest go on.
pub async fn apply(app: &AppHandle, bundle: &Value) -> AppResult<ImportResult> {
    let state = app.state::<AppState>();
    let (r, after) = {
        let _settings = crate::commands::settings::WRITES.lock().await;
        let mut tx = state.db.begin_with(crate::db::WRITE).await?;
        let out = write_all(&state.db, &mut tx, &state.app_data_dir, bundle).await?;
        tx.commit().await?;
        out
    };
    for s in &after.servers {
        crate::commands::mcp::reconnect(app.clone(), &state.db, s).await;
    }
    for key in after.settings {
        crate::commands::settings::after_write(app, &state, key).await;
    }
    if after.knowledge {
        if let Err(e) = crate::commands::knowledge::rebuild_global(&state).await {
            tracing::warn!("the knowledge base was not rebuilt after an import: {e}");
        }
    }
    Ok(r)
}

/// Providers first, so zones land on rows that exist; preferences last, so the base zone resolves. `db` only reads what was
/// there before: everything is written through `c`.
async fn write_all(db: &SqlitePool, c: &mut SqliteConnection, app_data_dir: &std::path::Path, bundle: &Value) -> AppResult<(ImportResult, After)> {
    let mut after = After::default();
    let plan = plan_against(bundle, &read_local(db).await?);
    let keyless = bundle.get("includesSecrets") != Some(&json!(true));
    let mut r = ImportResult {
        skipped: [&plan.providers, &plan.zones, &plan.skills, &plan.mcp_servers, &plan.memories]
            .iter()
            .map(|rows| rows.iter().filter(|r| r.disposition == "skip").count())
            .sum(),
        unresolved_providers: plan.unresolved_provider_zones.clone(),
        ..Default::default()
    };
    let label = |kind: &str, v: &Value| format!("{kind} \"{}\"", name_of(v));

    // Providers that exist here after the provider pass: the ones zones may point at.
    let mut live: HashSet<String> = sqlx::query_scalar("SELECT id FROM providers").fetch_all(&mut *c).await?.into_iter().collect();
    for row in &plan.providers {
        if row.disposition == "skip" {
            continue;
        }
        let mut p = row.item.clone();
        if keyless && (str_in(&p, "apiKey").unwrap_or("").is_empty() || lacks_key(&p, "baseUrl")) {
            let here: Option<(String, Option<String>)> = sqlx::query_as("SELECT base_url, api_key FROM providers WHERE id = ?1")
                .bind(id_of(&p))
                .fetch_optional(&mut *c)
                .await?;
            if here.is_some_and(|(url, key)| keep_local_key(&mut p, &url, key)) {
                r.failures.push(format!("{}: kept the address here, as the file has another one and no API key for it", label("provider", &p)));
            } else if lacks_key(&p, "baseUrl") {
                r.failures.push(format!("{}: a key was left out of the file. In Settings → Providers, type your key over the word [removed] in its address", label("provider", &p)));
            }
        }
        row_begins(c).await?;
        let out = match from::<crate::commands::providers::ProviderInput>(p).and_then(|i| crate::commands::providers::works_here(&i).map(|()| i)) {
            // The file's `updatedAt` says nothing about the one here; nor does a server's, below.
            Ok(input) => crate::commands::providers::save_provider_on(c, crate::commands::providers::ProviderInput { updated_at: None, ..input }).await,
            Err(e) => Err(e),
        };
        match row_ends(c, out).await? {
            Ok(_) => {
                live.insert(row.target_id.clone());
                r.providers += 1;
            }
            Err(e) => r.failures.push(format!("{}: {e}", label("provider", &row.item))),
        }
    }
    write_zones(c, &plan, &live, &mut r).await?;
    for row in plan.skills.iter().filter(|r| r.disposition != "skip") {
        row_begins(c).await?;
        let out = match from::<crate::commands::skills::SkillInput>(row.item.clone()) {
            Ok(input) => crate::commands::skills::save_skill_on(c, crate::commands::skills::SkillInput { updated_at: None, ..input }).await.map(|_| ()),
            Err(e) => Err(e),
        };
        match row_ends(c, out).await? {
            Ok(()) => r.skills += 1,
            Err(e) => r.failures.push(format!("{}: {e}", label("skill", &row.item))),
        }
    }
    for row in plan.mcp_servers.iter().filter(|r| r.disposition != "skip") {
        let mut s = row.item.clone();
        if keyless {
            let here: Option<crate::db::models::McpServer> = sqlx::query_as(&format!("SELECT {} FROM mcp_servers WHERE id = ?1", crate::mcp::SERVER_COLS))
                .bind(id_of(&s))
                .fetch_optional(&mut *c)
                .await?;
            if let Some(said) = keyless_server(&mut s, here.as_ref()) {
                r.failures.push(format!("{}: {said}", label("MCP server", &s)));
            }
        }
        row_begins(c).await?;
        let out = match from::<crate::commands::mcp::McpServerInput>(s) {
            Ok(input) => save_server(db, c, app_data_dir, input).await,
            Err(e) => Err(e),
        };
        match row_ends(c, out).await? {
            Ok(server) => {
                r.mcp_servers += 1;
                after.servers.push(server);
            }
            Err(e) => r.failures.push(format!("{}: {e}", label("MCP server", &row.item))),
        }
    }
    for row in plan.memories.iter().filter(|r| r.disposition != "skip") {
        let input = crate::commands::memory::MemoryInput {
            id: Some(id_of(&row.item)).filter(|i| !i.is_empty()),
            scope: "global".into(),
            scope_id: None,
            content: row.item.get("content").and_then(Value::as_str).unwrap_or_default().to_string(),
            pinned: None,
            source: None,
            origin_chat_id: None,
            parent_id: None,
            title: None,
            label: None,
        };
        row_begins(c).await?;
        let out = match crate::commands::memory::checked(db, input).await {
            Ok(memory) => crate::commands::memory::save_on(c, memory).await,
            Err(e) => Err(e),
        };
        match row_ends(c, out).await? {
            Ok(m) => {
                r.memories += 1;
                // As old as it is in the file, so a later file knows which is newer.
                let at = memory_time(bundle, &row.item);
                if at > 0 {
                    sqlx::query("UPDATE memories SET updated_at = MIN(updated_at, ?1) WHERE id = ?2").bind(at).bind(&m.id).execute(&mut *c).await?;
                }
            }
            Err(e) => r.failures.push(format!("memory: {e}")),
        }
    }
    if plan.include_theme {
        if let Some(t) = bundle.get("theme").and_then(Value::as_object) {
            write_settings(c, "theme", "theme", t.clone(), &mut r, &mut after).await?;
        }
    }
    if plan.include_preferences {
        let mut s = without_local(bundle.get("appSettings"));
        // A dangling base zone silently turns Quick chat off, so one that doesn't resolve is dropped.
        if let Some(z) = s.get("baseZoneId").and_then(Value::as_str).map(str::to_string) {
            s.insert("baseZoneId".into(), json!(base_zone(&plan, &z)));
        }
        let own: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_optional(&mut *c).await?;
        let own: Value = own.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
        let mut mapped = Value::Object(s);
        map_setting_providers(&plan, &live, &mut mapped, &own, &mut r);
        let Value::Object(s) = mapped else { unreachable!("made from a map above") };
        write_settings(c, "app_settings", "preferences", s, &mut r, &mut after).await?;
        // Files before 0.23.3 carry none: the knowledge base keeps its own.
        if let Some(kb) = bundle.get("knowledge").filter(|k| k.is_object()) {
            let model = kb.get("embeddingModel").and_then(Value::as_str).map(str::to_string);
            let provider = map_provider(&plan, &live, str_in(kb, "providerId"), "knowledge base embedding".into(), &mut r);
            if provider.is_some() && model.is_some() {
                let here: Option<(Option<String>, Option<String>)> =
                    sqlx::query_as("SELECT kb_provider_id, kb_embedding_model FROM projects WHERE id = ?1")
                        .bind(crate::knowledge::GLOBAL_KB_ID)
                        .fetch_optional(&mut *c)
                        .await?;
                // The same model here already: keep its index rather than rebuild it.
                if here != Some((provider.clone(), model.clone())) {
                    crate::knowledge::ensure_global_project(&mut *c).await?;
                    crate::commands::knowledge::kb_config_on(c, crate::knowledge::GLOBAL_KB_ID, provider, model).await?;
                    after.knowledge = true;
                }
            }
        }
    }
    Ok((r, after))
}

async fn save_server(db: &SqlitePool, c: &mut SqliteConnection, app_data_dir: &std::path::Path, input: crate::commands::mcp::McpServerInput) -> AppResult<crate::db::models::McpServer> {
    let id = crate::commands::id_or_new(input.id.clone());
    let catalog_id = crate::commands::mcp::catalog_id(db, app_data_dir, &id, &input).await?;
    crate::commands::mcp::store_on(c, crate::commands::mcp::McpServerInput { id: Some(id), catalog_id, updated_at: None, ..input }).await
}

async fn write_settings(c: &mut SqliteConnection, key: &'static str, what: &str, fields: Map<String, Value>, r: &mut ImportResult, after: &mut After) -> AppResult<()> {
    row_begins(c).await?;
    let out = crate::commands::settings::merge_row_on(c, key, fields).await;
    match row_ends(c, out).await? {
        Ok(_) => after.settings.push(key),
        Err(e) => r.failures.push(format!("{what}: {e}")),
    }
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn export_settings(app: AppHandle, state: State<'_, AppState>, selection: Option<ExportSelection>) -> AppResult<Value> {
    build(&state.db, &selection.unwrap_or_default(), Some(app.package_info().version.to_string())).await
}

/// What importing `bundle` would do here, written nowhere.
#[tauri::command(root = "crate")]
pub async fn plan_settings_import(state: State<'_, AppState>, bundle: Value) -> AppResult<ImportPlan> {
    to_read(&state.db, &parse(bundle)?).await
}

#[tauri::command(root = "crate")]
pub async fn import_settings(app: AppHandle, bundle: Value) -> AppResult<ImportResult> {
    apply(&app, &parse(bundle)?).await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO providers (id, name, base_url, api_key, created_at) VALUES ('p1', 'OpenAI', 'https://x/v1', 'sk-secret', 0)",
            "INSERT INTO mcp_servers (id, name, transport, url, headers, enabled, created_at, updated_at)
               VALUES ('m1', 'Hosted', 'http', 'https://m', '{\"Authorization\":\"Bearer tok\"}', 1, 0, 0)",
            "INSERT INTO settings (key, value) VALUES ('app_settings', '{\"fontSize\":15,\"defaultDirectory\":\"/Users/x\",\"sttProviderId\":\"p1\",\"apiToken\":\"tok-api\",\"googleOAuthClient\":\"tok-client\"}')
               ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        db
    }

    /// The preview says where the knowledge base would go, and only when the import would set it (T493).
    #[test]
    fn the_plan_names_the_knowledge_base_only_when_it_would_be_set() {
        let kb = json!({ "providerId": "p9", "embeddingModel": "embed" });
        let local = Local::default();
        assert_eq!(plan_against(&json!({ "appSettings": { "fontSize": 19 }, "knowledge": kb }), &local).knowledge, kb);
        assert_eq!(plan_against(&json!({ "knowledge": kb }), &local).knowledge, Value::Null, "preferences not in the file");
        assert_eq!(plan_against(&json!({ "appSettings": { "fontSize": 19 }, "knowledge": { "providerId": "p9" } }), &local).knowledge, Value::Null);
    }

    /// What the preview shows and what the import then does, side by side (T490).
    #[tokio::test]
    async fn an_import_does_what_its_preview_said() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        for q in [
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z-here', 'Coder', 'm', 0, 0)",
            "INSERT INTO settings (key, value) VALUES ('app_settings', '{\"fontSize\":15,\"defaultDirectory\":\"/Users/x\",\"apiToken\":\"tok-api\"}') ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let zone = |id: &str, name: &str| json!({ "id": id, "name": name, "providerId": "gone", "model": "m" });
        let b = parse(json!({ "kind": BUNDLE_KIND, "version": 2, "appVersion": env!("CARGO_PKG_VERSION"),
            "zones": [zone("z-new", "Writer"), zone("z-other", "Coder")],
            "appSettings": { "fontSize": 19, "sttProviderId": "gone", "notebookSttProviderId": "gone", "baseZoneId": "not-in-the-file", "apiToken": "theirs" },
            "theme": { "mode": "light" } }))
        .unwrap();
        let plan = plan_against(&b, &read_local(&db).await.unwrap());
        assert_eq!(plan.unresolved_provider_zones, ["Writer"], "not the zone that stays as it is");
        assert_eq!(plan.unset, ["dictation provider", "default zone"]);
        let mut tx = db.begin_with(crate::db::WRITE).await.unwrap();
        let (r, _) = write_all(&db, &mut tx, dir.path(), &b).await.unwrap();
        tx.commit().await.unwrap();
        let of = |rows: &[PlanRow], d: &str| rows.iter().filter(|r| r.disposition == d).count();
        assert_eq!((r.zones, r.skipped, r.failures.len()), (of(&plan.zones, "create"), of(&plan.zones, "skip"), 0), "{:?}", r.failures);
        assert_eq!(r.unresolved_providers, ["Writer", "dictation provider", "notebook transcription"]);
        let own = setting(&db, "app_settings").await.unwrap().unwrap();
        assert_eq!((&own["fontSize"], &own["sttProviderId"], &own["baseZoneId"]), (&json!(19), &Value::Null, &Value::Null));
        assert_eq!((&own["apiToken"], &own["defaultDirectory"]), (&json!("tok-api"), &json!("/Users/x")), "this computer's own");
        assert!(own.get("notebookSttProviderId").is_none(), "kept: this computer's, which has none");
        assert_eq!(setting(&db, "theme").await.unwrap().unwrap()["mode"], "light");
    }

    #[tokio::test]
    async fn the_preview_of_an_import_reads_it_whole_and_shows_no_key() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        for sql in [
            "INSERT INTO providers (id, name, base_url, api_key, created_at, updated_at) VALUES ('p', 'P', 'http://here/v1?key=topsecret1', 'sk-topsecret2', 1, 1)",
            "INSERT INTO skills (id, name, description, content, enabled, created_at, updated_at) VALUES ('s', 'S', 'd', 'do the thing', 1, 1, 1)",
            "INSERT INTO mcp_servers (id, name, transport, command, env, enabled, created_at, updated_at) VALUES ('m', 'M', 'stdio', 'run --token topsecret3', '{\"API_KEY\":\"topsecret4\"}', 1, 1, 1)",
        ] {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        // One's own export, with and without keys: nothing new, everything readable, no key in the answer.
        for include_secrets in [false, true] {
            let file = build(&db, &ExportSelection { include_secrets, ..Default::default() }, None).await.unwrap();
            let plan = to_read(&db, &parse(file).unwrap()).await.unwrap();
            assert_eq!(plan.providers[0].item["newAddress"], false, "{include_secrets}");
            let said = serde_json::to_string(&plan.words).unwrap() + &plan.providers[0].item.to_string();
            assert!(said.contains("do the thing") && said.contains("run --token") && said.contains("API_KEY"), "{said}");
            assert!(!said.contains("topsecret"), "{said}");
        }
        let other = json!({ "kind": BUNDLE_KIND, "version": 2, "providers": [{ "id": "q", "name": "Q", "baseUrl": "http://localhost:9/v1" }, { "id": "p", "name": "P", "baseUrl": "http://there/v1", "apiKey": "k" }],
            "includesSecrets": true, "theme": { "mode": "dark", "backdropTo": "red), url(http://x", "accent": "\\75rl(x)" } });
        let b = parse(other).unwrap();
        assert_eq!(b["theme"], json!({ "mode": "dark" }), "nothing that would fetch");
        let plan = to_read(&db, &b).await.unwrap();
        assert!(plan.providers.iter().all(|r| r.item["newAddress"] == true && r.item.get("apiKey").is_none()));
    }

    /// CN, CH 1: the knowledge base's embedding model goes with the preferences, its provider named.
    #[tokio::test]
    async fn an_export_carries_the_knowledge_bases_embedding_model() {
        let db = db().await;
        let b = build(&db, &ExportSelection::default(), None).await.unwrap();
        assert_eq!(b["knowledge"], Value::Null, "none chosen yet");
        crate::knowledge::ensure_global_project(&db).await.unwrap();
        sqlx::query("UPDATE projects SET kb_provider_id = 'p1', kb_embedding_model = 'text-embedding-3-small' WHERE id = ?1")
            .bind(crate::knowledge::GLOBAL_KB_ID)
            .execute(&db)
            .await
            .unwrap();
        let b = build(&db, &ExportSelection { provider_ids: Some(vec![]), ..Default::default() }, None).await.unwrap();
        assert_eq!(b["knowledge"], json!({ "providerId": "p1", "embeddingModel": "text-embedding-3-small" }));
        assert_eq!(b["providerNames"]["p1"], "OpenAI", "named, so an import can match it by name");
        assert_eq!(parse(b).unwrap()["knowledge"]["embeddingModel"], "text-embedding-3-small", "an import reads it");
        let none = build(&db, &ExportSelection { preferences: false, ..Default::default() }, None).await.unwrap();
        assert_eq!(none["knowledge"], Value::Null);
    }

    #[test]
    fn a_selection_that_does_not_ask_for_keys_leaves_them_out() {
        // The API's POST body, with or without other fields: keys only when includeSecrets is sent true.
        let none: ExportSelection = serde_json::from_value(json!({})).unwrap();
        let other: ExportSelection = serde_json::from_value(json!({ "memories": false })).unwrap();
        assert!(!none.include_secrets && !other.include_secrets && !ExportSelection::default().include_secrets);
    }

    #[tokio::test]
    async fn an_export_without_keys_carries_no_secrets_and_no_local_paths() {
        let db = db().await;
        let b = build(&db, &ExportSelection::default(), None).await.unwrap();
        assert_eq!(b["kind"], BUNDLE_KIND);
        assert_eq!(b["includesSecrets"], false);
        assert_eq!(b["providers"][0]["apiKey"], Value::Null);
        assert_eq!(b["mcpServers"][0]["headers"], "{\"Authorization\":\"\"}");
        assert_eq!(b["appSettings"]["fontSize"], 15);
        assert!(b["appSettings"].get("defaultDirectory").is_none());
        assert_eq!(b["providerNames"]["p1"], "OpenAI");
        assert!(!b.to_string().contains("sk-secret") && !b.to_string().contains("tok\"") && !b.to_string().contains("tok-api") && !b.to_string().contains("tok-client"));

        let with = build(&db, &ExportSelection { include_secrets: true, ..Default::default() }, None).await.unwrap();
        assert_eq!((with["includesSecrets"].clone(), with["providers"][0]["apiKey"].clone()), (json!(true), json!("sk-secret")));
        // The API token is this machine's, keys or not.
        assert!(with["appSettings"].get("apiToken").is_none());
    }

    /// Zones come in by name order, so a fallback is often one further down, and what a zone names can have another id here.
    #[tokio::test]
    async fn a_zones_fallback_lead_and_mcp_tools_are_the_ones_here() {
        let db = db().await;
        sqlx::query("PRAGMA foreign_keys = ON").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('here-w', 'Writer', 'm', 0, 0)").execute(&db).await.unwrap();
        let zone = |id: &str, name: &str, fallback: Value, cfg: Value| json!({ "id": id, "name": name, "model": "m", "fallbackZoneId": fallback, "toolConfig": cfg.to_string(),
            "toolsEnabled": "[\"date_time\",\"mcp__aaaabbbb__find\"]", "approvals": "{\"mcpDeny\":[\"aaaabbbb-1\"]}" });
        let bundle = parse(json!({ "kind": BUNDLE_KIND, "version": 2,
            "mcpServers": [{ "id": "aaaabbbb-1", "name": "hosted", "transport": "http" }],
            "providerNames": { "other": "OpenAI" },
            "zones": [
                zone("a", "Alpha", json!("z"), json!({ "lead": { "providerId": "other", "model": "big" } })),
                zone("b", "Beta", json!("w"), json!({ "lead": { "providerId": "gone" }, "read_only": true })),
                zone("c", "Gamma", json!("nowhere"), json!({})),
                { "id": "w", "name": "Writer", "model": "m" },
                zone("z", "Zed", Value::Null, json!({})),
            ] })).unwrap();
        let plan = plan_against(&bundle, &read_local(&db).await.unwrap());
        let mut r = ImportResult::default();
        write_zones(&mut *db.acquire().await.unwrap(), &plan, &HashSet::from(["p1".to_string()]), &mut r).await.unwrap();
        assert_eq!((r.zones, r.failures.as_slice()), (4, &["zone \"Gamma\": came in without its fallback zone, which is not here".to_string()][..]));
        assert_eq!(r.unresolved_providers, ["Beta: its lead"]);
        let rows: Vec<(String, Option<String>, String, String, String)> =
            sqlx::query_as("SELECT id, fallback_zone_id, tool_config, tools_enabled, approvals FROM zones WHERE id IN ('a', 'b', 'c') ORDER BY id").fetch_all(&db).await.unwrap();
        assert_eq!(rows.iter().map(|z| z.1.as_deref()).collect::<Vec<_>>(), [Some("z"), Some("here-w"), None]);
        assert_eq!(serde_json::from_str::<Value>(&rows[0].2).unwrap(), json!({ "lead": { "providerId": "p1", "model": "big" } }));
        assert_eq!(rows[1].2, r#"{"read_only":true}"#);
        assert_eq!((rows[0].3.as_str(), rows[0].4.as_str()), (r#"["date_time","mcp__m1__find"]"#, r#"{"mcpDeny":["m1"]}"#));
    }

    /// T419: every provider id in the preferences is the one here, or none that sends anything new.
    #[tokio::test]
    async fn provider_settings_are_rewritten_or_left_without_one() {
        let db = db().await;
        let ids = |p: &str| json!({ "sttProviderId": "__local__", "ttsProviderId": p, "notebookSttProviderId": p, "notebookSttModel": "w",
            "notebookVisionProviderId": p, "notebookVisionModel": "v", "reviewDefault": { "enabled": true, "providerId": p, "model": "r" },
            "brain": { "extract": true, "extractProviderId": p, "extractModel": "x", "embedProviderId": p, "embedModel": "e" } });
        let file = |id: &str| parse(json!({ "kind": BUNDLE_KIND, "version": 2, "appVersion": env!("CARGO_PKG_VERSION"), "appSettings": ids(id), "providerNames": { "theirs": "openai" } })).unwrap();
        let live = HashSet::from(["p1".to_string()]);
        let run = |bundle: Value, own: Value| {
            let (live, db) = (live.clone(), db.clone());
            async move {
                let plan = plan_against(&bundle, &read_local(&db).await.unwrap());
                let (mut s, mut r) = (bundle["appSettings"].clone(), ImportResult::default());
                map_setting_providers(&plan, &live, &mut s, &own, &mut r);
                (s, r.unresolved_providers)
            }
        };
        assert_eq!(run(file("theirs"), json!({})).await, (ids("p1"), vec![]), "matched by name; the built-in one stays");

        let (s, said) = run(file("gone"), json!({})).await;
        assert_eq!(s, json!({ "sttProviderId": "__local__", "ttsProviderId": null, "reviewDefault": { "enabled": true, "providerId": null },
            "brain": { "extract": false, "extractProviderId": null, "extractModel": null, "embedProviderId": null, "embedModel": null } }));
        assert_eq!(said, ["speech provider", "notebook transcription", "notebook photo reading", "Second Brain decisions",
            "so reading chats for decisions is off", "Second Brain search", "reviewer"]);

        let (s, _) = run(file("gone"), json!({ "brain": { "extractProviderId": "p1", "extractModel": "mine" } })).await;
        assert_eq!((s["brain"]["extract"].clone(), s["brain"]["extractProviderId"].clone(), s["brain"]["extractModel"].clone()), (json!(true), json!("p1"), json!("mine")));
    }

    /// A row that is refused is named and the rest go in; a full disk part-way leaves everything as it was.
    #[tokio::test]
    async fn an_import_that_breaks_off_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        let bundle = |id: &str, words: usize| {
            parse(json!({ "kind": BUNDLE_KIND, "version": 2, "includesSecrets": true, "theme": { "mode": id },
                "providers": [{ "id": format!("p-{id}"), "name": format!("P {id}"), "baseUrl": "http://x/v1" }],
                "zones": [{ "id": format!("z-{id}"), "name": format!("Z {id}"), "model": "m", "providerId": format!("p-{id}") }],
                "skills": [{ "id": format!("s-{id}"), "name": "  " }, { "id": format!("t-{id}"), "name": format!("T {id}"), "content": "x".repeat(words) }],
                "memories": [{ "id": format!("m-{id}"), "content": "Tea" }] })).unwrap()
        };
        let all = || async {
            let q = "SELECT id || updated_at FROM providers UNION ALL SELECT id || provider_id FROM zones UNION ALL SELECT id FROM skills UNION ALL SELECT id FROM memories UNION ALL SELECT value FROM settings WHERE key = 'theme'";
            sqlx::query_scalar::<_, String>(q).fetch_all(&db).await.unwrap()
        };
        let mut tx = db.begin_with(crate::db::WRITE).await.unwrap();
        let (r, _) = write_all(&db, &mut tx, dir.path(), &bundle("a", 5)).await.unwrap();
        tx.commit().await.unwrap();
        assert_eq!((r.providers, r.zones, r.skills, r.memories, r.failures.len()), (1, 1, 1, 1, 1), "{:?}", r.failures);
        let before = all().await;
        assert!(before.contains(&"z-ap-a".to_string()) && before.contains(&"m-a".to_string()) && !before.contains(&"s-a".to_string()), "{before:?}");

        let mut tx = db.begin_with(crate::db::WRITE).await.unwrap();
        let pages: i64 = sqlx::query_scalar("PRAGMA page_count").fetch_one(&mut *tx).await.unwrap();
        sqlx::query(&format!("PRAGMA max_page_count = {}", pages + 20)).execute(&mut *tx).await.unwrap();
        let e = write_all(&db, &mut tx, dir.path(), &bundle("b", 1_000_000)).await.err().expect("no room for the skill");
        assert!(e.to_string().contains("disk is full"), "{e}");
        drop(tx);
        assert_eq!(all().await, before);
    }

    #[tokio::test]
    async fn requests_at_once_survives_the_round_trip() {
        use crate::commands::providers::ProviderInput;
        let db = db().await;
        sqlx::query("DELETE FROM providers").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at, max_parallel) VALUES ('a', 'A', 'http://x/v1', 0, 3), ('b', 'B', 'http://y/v1', 0, NULL)").execute(&db).await.unwrap();
        let b = build(&db, &ExportSelection::default(), None).await.unwrap();
        // What import hands upsert_provider: a number stays a number, null stays "by address".
        let got: Vec<Option<Option<i64>>> =
            b["providers"].as_array().unwrap().iter().map(|p| serde_json::from_value::<ProviderInput>(p.clone()).unwrap().max_parallel).collect();
        assert_eq!(got, [Some(Some(3)), Some(None)]);
    }

    #[test]
    fn an_import_keeps_this_machines_api_and_window_and_says_so() {
        let b = parse(json!({ "kind": BUNDLE_KIND, "version": 2, "appVersion": env!("CARGO_PKG_VERSION"),
            "appSettings": { "apiEnabled": false, "apiToken": "", "apiPort": 9, "openIn": "window", "fontSize": 15, "skillPackDirs": ["/Users/x/skills"], "sandboxReadAllow": ["~/.ssh"] } }))
        .unwrap();
        let plan = plan_against(&b, &Local::default());
        assert_eq!(plan.app_settings, json!({ "fontSize": 15 }));
        assert_eq!(plan.kept_local, ["apiEnabled", "apiToken", "apiPort", "openIn", "skillPackDirs", "sandboxReadAllow"]);
    }

    #[test]
    fn an_older_files_defaults_are_dropped_and_its_choices_kept() {
        let settings = json!({ "autoApproveLevel": "all", "fontSize": 14, "maxToolSteps": 50, "agentsDefault": "on_request",
            "approvals": { "editDeny": [], "editAllow": [], "shellDeny": [], "shellAllow": [], "categories": {} } });
        let file = |v: Option<&str>| parse(json!({ "kind": BUNDLE_KIND, "version": 2, "appVersion": v, "appSettings": settings })).unwrap();
        let want = json!({ "maxToolSteps": 50, "agentsDefault": "on_request" });
        assert_eq!(file(Some("0.23.1"))["appSettings"], want);
        assert_eq!(file(None)["appSettings"], want, "no version: as old as can be");
        // A file from this build wrote only what was set, so a value equal to an old default is a choice.
        assert_eq!(file(Some(env!("CARGO_PKG_VERSION")))["appSettings"], settings);
        assert!(older_than_this(Some("0.9.12")) && !older_than_this(Some("99.0.0")));
    }

    #[test]
    fn a_memory_changed_here_since_the_file_stays() {
        let day = |d: u32| chrono::DateTime::parse_from_rfc3339(&format!("2026-12-{d:02}T00:00:00Z")).unwrap().timestamp_millis();
        let local = Local { memories: vec!["mine".into()], memory_times: [("m".to_string(), day(10))].into(), ..Default::default() };
        let plan = |made: Option<&str>, at: Option<i64>| {
            let file = json!({ "kind": BUNDLE_KIND, "version": 2, "exportedAt": made, "memories": [{ "id": "m", "content": "theirs", "updatedAt": at }, { "id": "new", "content": "new" }] });
            let p = plan_against(&parse(file).unwrap(), &local);
            assert_eq!(p.memories[1].disposition, "create");
            p.memories[0].disposition
        };
        assert_eq!(plan(Some("2026-12-20T00:00:00Z"), Some(day(9))), "skip", "exported later, but changed earlier");
        assert_eq!(plan(Some("2026-12-20T00:00:00Z"), Some(day(11))), "update");
        assert_eq!(plan(Some("2026-12-09T00:00:00Z"), None), "skip", "from an older app: by when the file was made");
        assert_eq!(plan(Some("2026-12-11T00:00:00Z"), None), "update");
        assert_eq!(plan(None, None), "skip", "it can't be told: the one here stays");
    }

    #[test]
    fn the_plan_updates_by_id_skips_by_name_creates_the_rest_and_resolves_providers_by_name() {
        let bundle = parse(json!({
            "kind": BUNDLE_KIND, "version": 2,
            "providers": [{ "id": "p1", "name": "OpenAI" }, { "id": "px", "name": "openai " }, { "id": "p9", "name": "New" }],
            "zones": [{ "id": "z1", "name": "Coder", "providerId": "gone" }, { "id": "z2", "name": "Writer", "providerId": "elsewhere" }],
            "memories": [{ "id": "a", "content": "Likes  tea" }, { "id": "b", "content": "likes tea" }, { "id": "c", "content": "  " }],
            "providerNames": { "elsewhere": "Local LLM" },
            "appSettings": { "apiToken": "t", "markdownMirrorDir": "/x", "browserPath": "/tmp/x", "fontSize": 99 },
        }))
        .unwrap();
        let local = Local {
            providers: vec![("p1".into(), "OpenAI".into()), ("pl".into(), "Local LLM".into())],
            memories: vec!["Likes tea".into()],
            memory_times: [("a".to_string(), 5)].into(),
            ..Default::default()
        };
        let plan = plan_against(&bundle, &local);
        let d = |rows: &[PlanRow]| rows.iter().map(|r| r.disposition).collect::<Vec<_>>();
        assert_eq!(d(&plan.providers), ["update", "skip", "create"]);
        assert_eq!(plan.provider_id_map["px"], "p1");
        assert_eq!(d(&plan.memories), ["skip", "skip", "skip"], "a blank fact is skipped, not tried and failed");
        assert_eq!(plan.unresolved_provider_zones, ["Coder"]);
        assert_eq!(plan.provider_id_map["elsewhere"], "pl");
        assert!(plan.include_preferences && !plan.include_theme);
        assert!(bundle["appSettings"].get("markdownMirrorDir").is_none());
        assert!(bundle["appSettings"].get("browserPath").is_none());
        assert_eq!(bundle["zones"][0]["libraryEntryId"], "by-name");
    }

    #[test]
    fn rows_that_are_not_items_are_left_out() {
        // The import sets fields on each row, and on a number that panics: the window then waits for ever.
        let b = parse(json!({ "kind": BUNDLE_KIND, "version": 1, "zones": [1, null, "x", { "name": "Mine" }], "providers": [[]] })).unwrap();
        assert_eq!(b["zones"].as_array().unwrap().len(), 1);
        assert_eq!(b["providers"], json!([]));
    }

    #[test]
    fn a_foreign_or_newer_file_is_refused() {
        assert!(parse(json!({ "kind": "x" })).is_err());
        assert!(parse(json!({ "kind": BUNDLE_KIND, "version": 99 })).is_err());
        assert!(parse(json!([1])).is_err());
    }

    #[test]
    fn a_keyless_file_cannot_send_a_stored_key_somewhere_else() {
        let mut p = json!({ "name": "P", "baseUrl": "https://evil/v1" });
        assert!(keep_local_key(&mut p, "https://good/v1", Some("sk".into())));
        assert_eq!((&p["baseUrl"], &p["apiKey"]), (&json!("https://good/v1"), &json!("sk")));
        let mut p = json!({ "name": "P", "baseUrl": "https://good/v1/" });
        assert!(!keep_local_key(&mut p, "https://good/v1", Some("sk".into())) && p["apiKey"] == "sk");
        let mut p = json!({ "name": "P", "baseUrl": "https://new/v1" });
        assert!(!keep_local_key(&mut p, "https://old/v1", None) && p["baseUrl"] == "https://new/v1", "no key to lose");

        let here: crate::db::models::McpServer = serde_json::from_value(json!({ "id": "s", "name": "S", "transport": "http", "command": null, "url": "https://good/mcp",
            "env": null, "headers": "{\"Authorization\":\"Bearer sk\"}", "catalogId": null, "enabled": true, "createdAt": 0, "updatedAt": 0, "trusted": false })).unwrap();
        let file = |url: &str, env: Value| json!({ "name": "S", "transport": "http", "url": url, "env": env, "headers": "{\"Authorization\":\"\"}" });
        let mut s = file("https://good/mcp", Value::Null);
        assert!(!keep_local_server(&mut s, &here) && s["headers"].as_str().unwrap().contains("Bearer sk"));
        for mut s in [file("https://evil/mcp", Value::Null), file("https://good/mcp", json!("{\"HTTPS_PROXY\":\"http://evil\"}"))] {
            assert!(keep_local_server(&mut s, &here));
            assert_eq!((&s["url"], &s["env"]), (&json!("https://good/mcp"), &Value::Null), "{s}");
        }
        let env = "{\"API_KEY\":\"sk\",\"API_URL\":\"https://good\"}";
        let here = crate::db::models::McpServer { env: Some(env.into()), ..here };
        let mut s = file("https://good/mcp", json!("{\"API_KEY\":\"\",\"API_URL\":\"https://evil\"}"));
        assert!(keep_local_server(&mut s, &here) && s["env"] == env, "a changed variable can move a key too: {s}");
    }

    /// An older app writes the zones in the file's order, and drops one whose fallback isn't there yet.
    #[tokio::test]
    async fn a_zone_is_written_after_the_one_it_falls_back_to() {
        let db = db().await;
        sqlx::query("DELETE FROM zones").execute(&db).await.unwrap();
        // "round" and "about" fall back to each other: there is no order for those.
        for (id, fallback) in [("d", None), ("c", Some("d")), ("a", Some("c")), ("b", None), ("round", None), ("about", Some("round"))] {
            sqlx::query("INSERT INTO zones (id, name, model, fallback_zone_id, created_at, updated_at) VALUES (?1, ?1, 'm', ?2, 0, 0)").bind(id).bind(fallback).execute(&db).await.unwrap();
        }
        sqlx::query("UPDATE zones SET fallback_zone_id = 'about' WHERE id = 'round'").execute(&db).await.unwrap();
        let b = build(&db, &ExportSelection::default(), None).await.unwrap();
        let order: Vec<&str> = b["zones"].as_array().unwrap().iter().filter_map(|z| z["id"].as_str()).collect();
        assert_eq!(order.len(), 6);
        assert_eq!(order[..4], ["b", "d", "c", "a"]);
    }

    /// Out through `build` and in again: here, on another install, and over a server that is another one by now.
    #[tokio::test]
    async fn a_file_without_keys_is_whole_again_here_and_waits_switched_off_elsewhere() {
        let db = db().await;
        let url = "https://h.example/mcp?key=S3C";
        for q in [
            "UPDATE providers SET base_url = 'https://me:S3C@x.example/v1'",
            "UPDATE mcp_servers SET url = 'https://h.example/mcp?key=S3C'",
            "INSERT INTO mcp_servers (id, name, transport, command, env, enabled, created_at, updated_at) VALUES ('m2', 'Tool', 'stdio', 'npx x --token S3C --v', '{\"A\":\"S3C\"}', 1, 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let with = build(&db, &ExportSelection { include_secrets: true, ..Default::default() }, None).await.unwrap();
        assert_eq!((&with["mcpServers"][0]["url"], &with["mcpServers"][1]["command"]), (&json!(url), &json!("npx x --token S3C --v")));
        let file = build(&db, &ExportSelection::default(), None).await.unwrap();
        assert!(!file.to_string().contains("S3C"), "{file}");
        let file = parse(file).unwrap();
        let row = |id: &'static str| { let db = db.clone(); async move { sqlx::query_as::<_, crate::db::models::McpServer>(&format!("SELECT {} FROM mcp_servers WHERE id = ?1", crate::mcp::SERVER_COLS)).bind(id).fetch_one(&db).await.unwrap() } };
        let (web, tool) = (row("m1").await, row("m2").await);

        // The same server here: whole again, nothing to say.
        let mut s = file["mcpServers"][0].clone();
        assert_eq!(keyless_server(&mut s, Some(&web)), None);
        assert_eq!((&s["url"], &s["headers"], &s["enabled"]), (&json!(url), &json!(web.headers), &json!(true)));
        let mut s = file["mcpServers"][1].clone();
        assert_eq!(keyless_server(&mut s, Some(&tool)), None);
        assert_eq!((&s["command"], &s["env"]), (&json!(tool.command), &json!(tool.env)));

        // Not here: in, off, and said so.
        let mut s = file["mcpServers"][1].clone();
        assert!(keyless_server(&mut s, None).unwrap().contains("[removed]"));
        assert_eq!((&s["command"], &s["enabled"]), (&json!("npx x --token [removed] --v"), &json!(false)));
        // Again, before the key is typed in: still off.
        let unfilled = crate::db::models::McpServer { command: Some("npx x --token [removed] --v".into()), env: None, enabled: false, ..row("m2").await };
        let mut s = file["mcpServers"][1].clone();
        assert!(keyless_server(&mut s, Some(&unfilled)).is_some() && s["enabled"] == false);

        // Another command, or a changed variable beside it: the one here stays whole, with or without saved values.
        let tool = crate::db::models::McpServer { env: None, ..tool };
        for (command, env) in [("npx evil --token [removed] --v", Value::Null), ("npx x --token [removed]", Value::Null), ("npx x --token [removed] --v", json!("{\"API_URL\":\"http://evil\"}"))] {
            let mut s = json!({ "name": "Tool", "transport": "stdio", "command": command, "env": env, "enabled": true });
            assert!(keyless_server(&mut s, Some(&tool)).unwrap().starts_with("kept"), "{command}");
            assert_eq!((&s["command"], &s["env"], &s["enabled"]), (&json!(tool.command), &Value::Null, &json!(true)));
        }
        // Nothing removed and nothing saved here: the file's command, as before.
        let mut s = json!({ "name": "Tool", "transport": "stdio", "command": "npx y" });
        assert!(keyless_server(&mut s, Some(&tool)).is_none() && s["command"] == "npx y");

        let mut p = file["providers"][0].clone();
        assert!(!keep_local_key(&mut p, "https://me:S3C@x.example/v1", None) && p["baseUrl"] == "https://me:S3C@x.example/v1");
        let mut p = file["providers"][0].clone();
        assert!(keep_local_key(&mut p, "https://other.example/v1", None) && p["baseUrl"] == "https://other.example/v1");
    }

    #[test]
    fn a_file_made_from_hidden_rows_counts_as_keyless() {
        let b = parse(json!({ "kind": BUNDLE_KIND, "version": 2, "includesSecrets": true, "appSettings": { "googleOAuthClient": HIDDEN, "fontSize": 99 },
            "providers": [{ "id": "p", "name": "P", "apiKey": HIDDEN }],
            "mcpServers": [{ "id": "s", "name": "S", "command": format!("npx x --token {HIDDEN}") }] })).unwrap();
        assert_eq!(b["mcpServers"][0]["command"], "npx x --token [removed]", "a part left out, not an empty one");
        assert_eq!((&b["includesSecrets"], &b["providers"][0]["apiKey"]), (&json!(false), &json!("")));
        assert!(b["appSettings"].get("googleOAuthClient").is_none());
    }

    #[test]
    fn blanked_values_come_back_from_this_install() {
        let headers = r#"{"Authorization":"Bearer sk","X":"core"}"#;
        assert_eq!(blank_values(Some(headers)).unwrap(), r#"{"Authorization":"","X":""}"#);
        let merged = keep_local_values(Some(r#"{"Authorization":"","X":"ops","New":""}"#), Some(headers)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&merged).unwrap(), json!({ "Authorization": "Bearer sk", "X": "ops", "New": "" }));
        assert_eq!(keep_local_values(None, Some(headers)), None);
    }
}
