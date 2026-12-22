//! A library source (sharing phase 2, docs/PACKS.md → Library): a GitHub repo
//! the user controls, holding `index.json` and packs. Browse it, install a pack
//! with the usual preview, remember where it came from, and update it later
//! with the changes shown, keeping what the user edited.
//!
//! No server of ours: the index and packs are fetched as plain files from the
//! repo's raw URL.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tauri::{AppHandle, Manager};

use super::packs::{self, pid, safe_rel, short, str_of, Installed, PackSelection};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

pub const INDEX_KIND: &str = "multizone.library";
const SOURCE_KEY: &str = "library_source";
/// A pack bigger than this is refused: a library is text.
const MAX_BYTES: usize = 8 * 1024 * 1024;

// ─── Source, index, versions (pure) ──────────────────────────────────────────

/// Where `index.json` and the packs are fetched from, for a source URL: a
/// GitHub repo URL (`https://github.com/me/lib`, optionally `/tree/branch/sub`)
/// becomes its raw-file base; any other http(s) URL is taken as the folder.
pub fn raw_base(url: &str) -> AppResult<String> {
    let bad = |m: &str| AppError::Invalid(format!("{m} Use a GitHub repo URL such as https://github.com/you/your-library."));
    let u = url::Url::parse(url.trim()).map_err(|_| bad("That isn't a web address."))?;
    if !matches!(u.scheme(), "http" | "https") {
        return Err(bad("The library has to be on the web (https)."));
    }
    let host = u.host_str().unwrap_or_default().to_lowercase();
    let parts: Vec<&str> = u.path().trim_matches('/').split('/').filter(|p| !p.is_empty()).collect();
    if host == "github.com" || host == "www.github.com" {
        let (owner, repo) = match parts.as_slice() {
            [o, r, ..] => (*o, r.trim_end_matches(".git")),
            _ => return Err(bad("That GitHub address has no repository in it.")),
        };
        let (branch, sub) = match parts.as_slice() {
            [_, _, "tree", b, rest @ ..] => (*b, rest.join("/")),
            _ => ("HEAD", String::new()),
        };
        let sub = if sub.is_empty() { String::new() } else { format!("{sub}/") };
        return Ok(format!("https://raw.githubusercontent.com/{owner}/{repo}/{branch}/{sub}"));
    }
    let mut base = u.as_str().split(['?', '#']).next().unwrap_or_default().to_string();
    if !base.ends_with('/') {
        base.push('/');
    }
    Ok(base)
}

/// Compare dotted versions: `1.10.0 > 1.9`, a missing part is 0, and `1.2.0-beta` is before `1.2.0`.
/// shortcut: no full semver rules (build metadata, numeric prerelease ordering), upgrade if a library needs them.
pub fn version_cmp(a: &str, b: &str) -> Ordering {
    let split = |v: &str| {
        let v = v.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = v.split_once('-').map_or((v, None), |(c, p)| (c, Some(p.to_string())));
        let nums: Vec<u64> = core.split('.').map(|p| p.trim().parse().unwrap_or(0)).collect();
        (nums, pre)
    };
    let ((na, pa), (nb, pb)) = (split(a), split(b));
    for i in 0..na.len().max(nb.len()) {
        let o = na.get(i).unwrap_or(&0).cmp(nb.get(i).unwrap_or(&0));
        if o != Ordering::Equal {
            return o;
        }
    }
    match (pa, pb) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => x.cmp(&y),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexPack {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub version: String,
    /// Relative to the index's folder.
    pub path: String,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Index {
    pub name: Option<String>,
    pub packs: Vec<IndexPack>,
}

/// `index.json`: `{kind: "multizone.library", version: 1, name?, packs: [{id, name?, description?, version, path, sha256?}]}`.
/// An entry without an id, a version or a path inside the repo is skipped; the first of two with one id wins.
pub fn parse_index(v: &Value) -> AppResult<Index> {
    let bad = |m: &str| AppError::Invalid(m.to_string());
    if v.get("kind").and_then(Value::as_str) != Some(INDEX_KIND) {
        return Err(bad("That address has no MultiZone library (index.json with kind \"multizone.library\")."));
    }
    if v.get("version").and_then(Value::as_i64).unwrap_or(1) > 1 {
        return Err(bad("That library was made for a newer MultiZone. Update this install first."));
    }
    let mut seen = HashSet::new();
    let packs = v
        .get("packs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let (id, version, path) = (str_of(p, "id").trim(), str_of(p, "version").trim(), str_of(p, "path").trim());
            if id.is_empty() || version.is_empty() || path.contains(':') || safe_rel(path).is_none() || !seen.insert(id.to_string()) {
                return None;
            }
            let opt = |k: &str| Some(str_of(p, k).trim().to_string()).filter(|s| !s.is_empty());
            Some(IndexPack {
                id: id.into(),
                name: opt("name").unwrap_or_else(|| id.into()),
                description: opt("description"),
                version: version.into(),
                path: path.into(),
                sha256: opt("sha256").map(|h| h.to_lowercase()),
            })
        })
        .collect();
    Ok(Index { name: Some(str_of(v, "name").trim().to_string()).filter(|s| !s.is_empty()), packs })
}

// ─── Fingerprints and the diff (pure) ────────────────────────────────────────

const KINDS: [(&str, &str); 7] = [
    ("mcpServer", "mcpServers"),
    ("zone", "zones"),
    ("skill", "skills"),
    ("skillFolder", "skillFolders"),
    ("savedRun", "savedRuns"),
    ("automation", "automations"),
    ("board", "boards"),
];

/// The fields of an item that count as its content, in one comparable shape:
/// tool lists sorted, MCP env and header values dropped (they are the user's own).
fn norm(kind: &str, v: &Value) -> Map<String, Value> {
    let names = |k: &str| {
        let mut n: Vec<String> = match v.get(k) {
            Some(Value::String(s)) => serde_json::from_str::<Value>(s).ok().map(|j| match j {
                Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                Value::Object(o) => o.keys().cloned().collect(),
                _ => vec![],
            }).unwrap_or_default(),
            _ => vec![],
        };
        n.sort();
        json!(n)
    };
    let fields: &[&str] = match kind {
        "zone" => &["systemPrompt", "toolConfig", "temperature", "maxTokens", "topP", "thinkingEnabled", "thinkingEffort",
                    "includeThinkingInContext", "icon", "accentColor", "isLeader", "approvals"],
        "skill" => &["description", "content"],
        "mcpServer" => &["transport", "command", "url"],
        "savedRun" => &["description", "template", "params"],
        "skillFolder" => &["description", "files"],
        "automation" => &["kind", "prompt", "config", "steps", "maxPerHour", "retries", "backoffSeconds", "dailyCapUsd", "carryOn", "catchUp"],
        "board" => &["items", "pages", "paper"],
        _ => &[],
    };
    let mut m: Map<String, Value> = fields.iter().map(|k| (k.to_string(), v.get(*k).cloned().unwrap_or(Value::Null))).collect();
    if let Some(tc) = m.get("toolConfig").and_then(Value::as_str).map(packs::without_machine_keys) {
        m.insert("toolConfig".into(), json!(tc));
    }
    match kind {
        "zone" => { m.insert("toolsEnabled".into(), names("toolsEnabled")); }
        "mcpServer" => { m.insert("env".into(), names("env")); m.insert("headers".into(), names("headers")); }
        _ => {}
    }
    m
}

/// A hash of an item's content (see [`norm`]); equal while nobody edits it.
pub fn item_fp(kind: &str, v: &Value) -> String {
    format!("{:x}", Sha256::digest(Value::Object(norm(kind, v)).to_string().as_bytes()))
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

fn list_diff(label: &str, old: &Value, new: &Value, out: &mut Vec<String>) {
    let (o, n) = (strs(old), strs(new));
    let added: Vec<_> = n.iter().filter(|x| !o.contains(x)).cloned().collect();
    let removed: Vec<_> = o.iter().filter(|x| !n.contains(x)).cloned().collect();
    if !added.is_empty() {
        out.push(format!("{label} added: {}", added.join(", ")));
    }
    if !removed.is_empty() {
        out.push(format!("{label} removed: {}", removed.join(", ")));
    }
}

/// Plain sentences on what differs between two versions of one item.
fn describe(kind: &str, old: &Value, new: &Value) -> Vec<String> {
    let (o, n) = (norm(kind, old), norm(kind, new));
    let (mut lines, mut other) = (Vec::new(), Vec::new());
    for (k, nv) in &n {
        let ov = o.get(k).unwrap_or(&Value::Null);
        if ov == nv {
            continue;
        }
        let text = |label: &str| format!("{label} changed: “{}” → “{}”", short(ov.as_str().unwrap_or(""), 80), short(nv.as_str().unwrap_or(""), 80));
        match k.as_str() {
            "toolsEnabled" => list_diff("Tools", ov, nv, &mut lines),
            "env" => list_diff("Environment variables to fill in", ov, nv, &mut lines),
            "headers" => list_diff("Headers to fill in", ov, nv, &mut lines),
            "files" => {
                let (of, nf) = (ov.as_object().cloned().unwrap_or_default(), nv.as_object().cloned().unwrap_or_default());
                let added: Vec<_> = nf.keys().filter(|f| !of.contains_key(*f)).cloned().collect();
                let removed: Vec<_> = of.keys().filter(|f| !nf.contains_key(*f)).cloned().collect();
                let changed: Vec<_> = nf.iter().filter(|(f, t)| of.get(*f).is_some_and(|x| x != *t)).map(|(f, _)| f.clone()).collect();
                for (label, l) in [("Files added", added), ("Files removed", removed), ("Files changed", changed)] {
                    if !l.is_empty() {
                        lines.push(format!("{label}: {}", l.join(", ")));
                    }
                }
            }
            "systemPrompt" => lines.push(text("Prompt")),
            "content" => lines.push(text("Instructions")),
            "template" => lines.push(text("Prompt")),
            "description" => lines.push(text("Description")),
            "command" => lines.push(text("Command")),
            "url" => lines.push(text("Address")),
            other_key => other.push(other_key.to_string()),
        }
    }
    if !other.is_empty() {
        lines.push(format!("Settings changed: {}", other.join(", ")));
    }
    lines
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDiff {
    pub kind: &'static str,
    pub pack_id: String,
    pub name: String,
    /// added | removed | changed
    pub status: &'static str,
    pub lines: Vec<String>,
    /// Changed in the pack and edited here since it was installed: the user picks.
    pub edited: bool,
    /// Changed in the pack but deleted here: left alone.
    pub deleted_here: bool,
}

fn items_of<'a>(pack: &'a Value, list: &str) -> BTreeMap<String, &'a Value> {
    pack.get(list).and_then(Value::as_array).into_iter().flatten().map(|i| (pid(i), i)).collect()
}

fn name_of(v: &Value) -> String {
    Some(str_of(v, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| str_of(v, "title")).to_string()
}

/// What changed between the installed version of a pack and a new one.
pub fn diff_packs(old: &Value, new: &Value) -> Vec<ItemDiff> {
    let mut out = Vec::new();
    for (kind, list) in KINDS {
        let (o, n) = (items_of(old, list), items_of(new, list));
        let mk = |status, id: &String, item: &Value, lines| ItemDiff { kind, pack_id: id.clone(), name: name_of(item), status, lines, edited: false, deleted_here: false };
        for (id, item) in &n {
            match o.get(id) {
                None => out.push(mk("added", id, item, vec![])),
                Some(prev) if item_fp(kind, prev) != item_fp(kind, item) => {
                    let mut lines = describe(kind, prev, item);
                    if lines.is_empty() {
                        lines.push("Changed".into());
                    }
                    out.push(mk("changed", id, item, lines));
                }
                _ => {}
            }
        }
        for (id, item) in &o {
            if !n.contains_key(id) {
                out.push(mk("removed", id, item, vec![]));
            }
        }
    }
    out
}

// ─── Records ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tracked {
    kind: String,
    pack_id: String,
    local_id: String,
    /// [`item_fp`] of the item here as installed (or as last updated).
    fp: String,
}

#[derive(sqlx::FromRow)]
struct Rec {
    id: String,
    version: String,
    base_pack: String,
    items: String,
    mcp_map: String,
}

impl Rec {
    fn tracked(&self) -> Vec<Tracked> {
        serde_json::from_str(&self.items).unwrap_or_default()
    }
    fn base(&self) -> Value {
        serde_json::from_str(&self.base_pack).unwrap_or_default()
    }
    fn map(&self) -> HashMap<String, String> {
        serde_json::from_str(&self.mcp_map).unwrap_or_default()
    }
}

const REC_COLS: &str = "id, version, base_pack, items, mcp_map";

async fn record(db: &SqlitePool, source: &str, pack_id: &str) -> AppResult<Option<Rec>> {
    Ok(sqlx::query_as(&format!("SELECT {REC_COLS} FROM library_installs WHERE source = ?1 AND pack_id = ?2"))
        .bind(source)
        .bind(pack_id)
        .fetch_optional(db)
        .await?)
}

/// Current fingerprints of what is installed here, by `kind:localId`. An item
/// the user deleted is missing.
async fn local_fps(db: &SqlitePool, local: &[(String, String)]) -> AppResult<HashMap<String, String>> {
    let ids = |k: &str| local.iter().filter(|(kind, _)| kind == k).map(|(_, id)| id.clone()).collect::<Vec<_>>();
    let sel = PackSelection {
        zone_ids: ids("zone"),
        skill_ids: ids("skill"),
        skill_folders: ids("skillFolder"),
        mcp_server_ids: ids("mcpServer"),
        saved_run_ids: ids("savedRun"),
        ..Default::default()
    };
    let pack = packs::build(db, &sel, None).await?;
    let mut out = HashMap::new();
    for (kind, list) in KINDS {
        for (id, item) in items_of(&pack, list) {
            // build() carries a folder skill by its on-disk name (what an install tracks it by).
            out.insert(format!("{kind}:{id}"), item_fp(kind, item));
        }
    }
    Ok(out)
}

// ─── Fetching ────────────────────────────────────────────────────────────────

async fn get_text(url: &str) -> AppResult<String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("MultiZone-library")
        .build()
        .map_err(|e| AppError::Other(e.to_string()))?;
    let res = client.get(url).send().await.map_err(|e| AppError::Other(format!("Couldn't reach the library: {e}")))?;
    if !res.status().is_success() {
        return Err(AppError::Other(format!("The library answered {} for {url}.", res.status())));
    }
    let bytes = res.bytes().await.map_err(|e| AppError::Other(format!("Couldn't read the library: {e}")))?;
    if bytes.len() > MAX_BYTES {
        return Err(AppError::Invalid("That file is too big for a library.".into()));
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| AppError::Invalid("That file isn't text.".into()))
}

pub async fn get_source(db: &SqlitePool) -> String {
    sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?1")
        .bind(SOURCE_KEY)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub async fn set_source(app: &AppHandle, url: &str) -> AppResult<String> {
    let url = url.trim().to_string();
    if !url.is_empty() {
        raw_base(&url)?;
    }
    super::settings::set_setting(app.clone(), app.state(), SOURCE_KEY.into(), url.clone()).await?;
    Ok(url)
}

async fn fetch_index(source: &str) -> AppResult<(String, Index)> {
    if source.trim().is_empty() {
        return Err(AppError::Invalid("No library is set. Add a GitHub repo address in Settings → Data → Packs.".into()));
    }
    let base = raw_base(source)?;
    let raw = get_text(&format!("{base}index.json")).await?;
    let v: Value = serde_json::from_str(&raw).map_err(|_| AppError::Invalid("The library's index.json isn't valid JSON.".into()))?;
    Ok((base, parse_index(&v)?))
}

async fn fetch_pack(base: &str, e: &IndexPack) -> AppResult<Value> {
    let raw = get_text(&format!("{base}{}", e.path)).await?;
    if let Some(want) = &e.sha256 {
        let got = format!("{:x}", Sha256::digest(raw.as_bytes()));
        if &got != want {
            return Err(AppError::Invalid(format!("“{}” doesn't match the hash in the library's index, so it was not used.", e.name)));
        }
    }
    packs::parse(serde_json::from_str(&raw).map_err(|_| AppError::Invalid(format!("“{}” isn't valid JSON.", e.name)))?)
}

async fn entry(app: &AppHandle, pack_id: &str) -> AppResult<(String, String, IndexPack)> {
    let source = get_source(&app.state::<AppState>().db).await;
    let (base, index) = fetch_index(&source).await?;
    let e = index.packs.into_iter().find(|p| p.id == pack_id).ok_or_else(|| AppError::NotFound(format!("The library has no pack “{pack_id}”.")))?;
    Ok((source, base, e))
}

fn pack_hash(pack: &Value) -> String {
    format!("{:x}", Sha256::digest(pack.to_string().as_bytes()))
}

/// What goes in is what was looked at: `seen` is the `hash` its preview gave (none: the caller didn't look).
fn check_seen(pack: &Value, name: &str, seen: Option<&str>) -> AppResult<()> {
    if seen.is_some_and(|h| h != pack_hash(pack)) {
        return Err(AppError::Conflict(format!("“{name}” changed in the library since you looked at it, so nothing was installed. Open it again to see what it is now.")));
    }
    Ok(())
}

/// What an agent may not bring in with a pack: approval rules, and a zone with the shell sandbox off or on for fewer runs.
/// `tracked` says which zone here one in the pack updates.
async fn refuse_rules(db: &SqlitePool, pack: &Value, tracked: &[Tracked], from_agent: bool) -> AppResult<()> {
    let rules = |z: &Value| z.get("approvals").is_some_and(|a| !a.is_null() && a.as_str() != Some(""));
    if from_agent && pack["zones"].as_array().is_some_and(|zs| zs.iter().any(rules)) {
        return Err(AppError::Invalid("An agent can't install a pack whose zones carry approval rules; install it yourself.".into()));
    }
    for z in pack["zones"].as_array().into_iter().flatten().filter(|_| from_agent) {
        let here = tracked.iter().find(|t| t.kind == "zone" && t.pack_id == pid(z)).map_or("", |t| &t.local_id);
        crate::api::routes::agent_zone_fence_check(db, here, z.get("toolConfig").and_then(Value::as_str)).await.map_err(|e| e.0)?;
    }
    Ok(())
}

// ─── Browse, preview, install ────────────────────────────────────────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackRow {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub version: String,
    pub installed_version: Option<String>,
    pub update_available: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub source: String,
    pub name: Option<String>,
    pub packs: Vec<PackRow>,
    /// Why the library couldn't be read (set, but unreachable or not a library).
    pub error: Option<String>,
}

pub async fn view(app: &AppHandle) -> AppResult<View> {
    let db = &app.state::<AppState>().db;
    let source = get_source(db).await;
    let mut v = View { source: source.clone(), name: None, packs: vec![], error: None };
    if source.trim().is_empty() {
        return Ok(v);
    }
    match fetch_index(&source).await {
        Ok((_, index)) => {
            v.name = index.name;
            for p in index.packs {
                let have = record(db, &source, &p.id).await?.map(|r| r.version);
                let update_available = have.as_deref().is_some_and(|h| version_cmp(&p.version, h) == Ordering::Greater);
                v.packs.push(PackRow { id: p.id, name: p.name, description: p.description, version: p.version, installed_version: have, update_available });
            }
        }
        Err(e) => v.error = Some(e.to_string()),
    }
    Ok(v)
}

pub async fn preview(app: &AppHandle, pack_id: &str) -> AppResult<packs::Preview> {
    let (_, base, e) = entry(app, pack_id).await?;
    let pack = fetch_pack(&base, &e).await?;
    let mut p = packs::preview_against(&pack, &packs::taken(&app.state::<AppState>().db).await?);
    p.hash = Some(pack_hash(&pack));
    Ok(p)
}

pub async fn install(app: &AppHandle, pack_id: &str, seen: Option<&str>, from_agent: bool) -> AppResult<packs::InstallResult> {
    let db = app.state::<AppState>().db.clone();
    let (source, base, e) = entry(app, pack_id).await?;
    let pack = fetch_pack(&base, &e).await?;
    check_seen(&pack, &e.name, seen)?;
    refuse_rules(&db, &pack, &[], from_agent).await?;
    let out = packs::install_seeded(app, &pack, HashMap::new()).await?;
    let tracked = track(&db, &out.installed).await?;
    let now = super::now_ts();
    sqlx::query(
        "INSERT INTO library_installs (id, source, pack_id, name, version, base_pack, items, mcp_map, installed_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
         ON CONFLICT(source, pack_id) DO UPDATE SET name = excluded.name, version = excluded.version,
           base_pack = excluded.base_pack, items = excluded.items, mcp_map = excluded.mcp_map, updated_at = excluded.updated_at",
    )
    .bind(super::new_id())
    .bind(&source)
    .bind(&e.id)
    .bind(&e.name)
    .bind(&e.version)
    .bind(pack.to_string())
    .bind(serde_json::to_string(&tracked).unwrap_or_default())
    .bind(serde_json::to_string(&out.mcp_map).unwrap_or_default())
    .bind(now)
    .execute(&db)
    .await?;
    Ok(out)
}

/// The installed items as tracked, fingerprinted as they are now.
async fn track(db: &SqlitePool, installed: &[Installed]) -> AppResult<Vec<Tracked>> {
    let local: Vec<_> = installed.iter().map(|i| (i.kind.to_string(), i.id.clone())).collect();
    let fps = local_fps(db, &local).await?;
    Ok(installed
        .iter()
        .map(|i| Tracked {
            kind: i.kind.into(),
            pack_id: i.pack_id.clone(),
            local_id: i.id.clone(),
            fp: fps.get(&format!("{}:{}", i.kind, i.id)).cloned().unwrap_or_default(),
        })
        .collect())
}

// ─── Update ──────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePreview {
    pub pack_id: String,
    pub name: String,
    pub from_version: String,
    pub to_version: String,
    pub up_to_date: bool,
    pub items: Vec<ItemDiff>,
    /// Plain sentences on added or changed parts that can run code here.
    pub runs_code: Vec<String>,
    /// Of the new version, to send with the update: it is refused if the library's pack changed since.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

/// The new pack, restricted to the items in `diffs` that are added or changed.
fn subpack(new: &Value, diffs: &[&ItemDiff], statuses: &[&str]) -> Value {
    let mut p = new.clone();
    for (kind, list) in KINDS {
        let keep: HashSet<&String> = diffs.iter().filter(|d| d.kind == kind && statuses.contains(&d.status)).map(|d| &d.pack_id).collect();
        let kept: Vec<Value> = new.get(list).and_then(Value::as_array).into_iter().flatten().filter(|i| keep.contains(&pid(i))).cloned().collect();
        p[list] = Value::Array(kept);
    }
    p
}

async fn prepare(app: &AppHandle, pack_id: &str, from_agent: bool) -> AppResult<(Rec, Value, UpdatePreview)> {
    let db = app.state::<AppState>().db.clone();
    let (source, base, e) = entry(app, pack_id).await?;
    let rec = record(&db, &source, pack_id).await?.ok_or_else(|| AppError::NotFound("That pack isn't installed from this library.".into()))?;
    let mut prev = UpdatePreview {
        pack_id: pack_id.into(),
        name: e.name.clone(),
        from_version: rec.version.clone(),
        to_version: e.version.clone(),
        up_to_date: version_cmp(&e.version, &rec.version) != Ordering::Greater,
        items: vec![],
        runs_code: vec![],
        hash: None,
    };
    if prev.up_to_date {
        return Ok((rec, Value::Null, prev));
    }
    let new = fetch_pack(&base, &e).await?;
    let tracked = rec.tracked();
    refuse_rules(&db, &new, &tracked, from_agent).await?;
    let mut diffs = diff_packs(&rec.base(), &new);
    let local: Vec<_> = tracked.iter().map(|t| (t.kind.clone(), t.local_id.clone())).collect();
    let fps = local_fps(&db, &local).await?;
    for d in diffs.iter_mut().filter(|d| d.status == "changed") {
        match tracked.iter().find(|t| t.kind == d.kind && t.pack_id == d.pack_id) {
            Some(t) => match fps.get(&format!("{}:{}", t.kind, t.local_id)) {
                Some(now) => d.edited = *now != t.fp,
                None => d.deleted_here = true,
            },
            None => d.deleted_here = true,
        }
    }
    let refs: Vec<&ItemDiff> = diffs.iter().collect();
    let sub = subpack(&new, &refs, &["added", "changed"]);
    let mut here = packs::Taken { settings: packs::app_settings(&db).await?, ..Default::default() };
    for t in tracked.iter().filter(|t| t.kind == "zone") {
        let row = sqlx::query_as("SELECT approvals, tool_config FROM zones WHERE id = ?1").bind(&t.local_id).fetch_optional(&db).await?;
        here.zones_here.extend(row.map(|r| (t.pack_id.clone(), r)));
    }
    prev.runs_code = packs::preview_against(&sub, &here).runs_code;
    prev.items = diffs;
    prev.hash = Some(pack_hash(&new));
    Ok((rec, new, prev))
}

pub async fn update_preview(app: &AppHandle, pack_id: &str, from_agent: bool) -> AppResult<UpdatePreview> {
    Ok(prepare(app, pack_id, from_agent).await?.2)
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateResult {
    pub version: String,
    pub updated: Vec<String>,
    /// Edited here and kept as it was.
    pub kept: Vec<String>,
    pub added: Vec<String>,
    /// No longer in the pack; still here, untouched.
    pub removed_from_pack: Vec<String>,
    pub skipped: Vec<String>,
    pub failures: Vec<String>,
}

/// `{"existing": "value"}` kept for keys the new text still names; new keys blank.
fn keep_values(existing: Option<&str>, new_text: &str) -> Option<String> {
    let old: Map<String, Value> = existing.and_then(|e| serde_json::from_str(e).ok()).unwrap_or_default();
    let new: Map<String, Value> = serde_json::from_str(new_text).unwrap_or_default();
    (!new.is_empty()).then(|| Value::Object(new.keys().map(|k| (k.clone(), old.get(k).cloned().unwrap_or(json!("")))).collect()).to_string())
}

/// The pack's `toolConfig` with this zone's own [`packs::MACHINE_KEYS`] put back.
fn keep_machine_keys(cur: &str, new: Option<String>) -> Option<String> {
    let cur: Map<String, Value> = serde_json::from_str(cur).unwrap_or_default();
    let mine: Vec<(&str, &Value)> = packs::MACHINE_KEYS.iter().filter_map(|k| Some((*k, cur.get(*k)?))).collect();
    let roots = cur.get("file_system").and_then(|f| f.get("allowed_roots"));
    if mine.is_empty() && roots.is_none() {
        return new;
    }
    let mut m: Map<String, Value> = new.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
    for (k, v) in mine {
        m.insert(k.into(), v.clone());
    }
    if let Some(r) = roots {
        if let Some(f) = m.entry("file_system").or_insert_with(|| json!({})).as_object_mut() {
            f.insert("allowed_roots".into(), r.clone());
        }
    }
    Some(Value::Object(m).to_string())
}

/// Write the pack's version of one item over the one here, keeping what is this
/// machine's own: a zone's provider and model, an MCP server's filled-in values, names, on/off.
async fn apply_item(app: &AppHandle, kind: &str, item: &Value, local_id: &str, map: &HashMap<String, String>, from_agent: bool) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    match kind {
        "zone" => {
            let cur: crate::db::models::Zone = sqlx::query_as(&format!("SELECT {} FROM zones WHERE id = ?1", crate::db::models::ZONE_COLS))
                .bind(local_id)
                .fetch_one(&db)
                .await?;
            let mut input = packs::zone_input(item, cur.name.clone(), map, &packs::app_settings(&db).await?, Some(&(cur.approvals.clone(), cur.tool_config.clone())));
            input.id = Some(local_id.into());
            input.provider_id = cur.provider_id;
            input.model = cur.model;
            input.fallback_zone_id = cur.fallback_zone_id;
            input.tool_config = keep_machine_keys(&cur.tool_config, input.tool_config);
            super::zones::upsert_zone_in(&db, input).await?;
        }
        "skill" => {
            let (name, enabled): (String, bool) = sqlx::query_as("SELECT name, enabled FROM skills WHERE id = ?1").bind(local_id).fetch_one(&db).await?;
            let input = super::skills::SkillInput {
                id: Some(local_id.into()),
                name,
                description: item.get("description").and_then(Value::as_str).map(str::to_string),
                content: item.get("content").and_then(Value::as_str).map(str::to_string),
                enabled: Some(enabled),
            };
            super::skills::upsert_skill(app.state(), input).await?;
        }
        "mcpServer" => {
            let cur: crate::db::models::McpServer = sqlx::query_as(&format!("SELECT {} FROM mcp_servers WHERE id = ?1", crate::mcp::SERVER_COLS))
                .bind(local_id)
                .fetch_one(&db)
                .await?;
            let input = super::mcp::McpServerInput {
                id: Some(local_id.into()),
                name: cur.name,
                transport: str_of(item, "transport").to_string(),
                command: item.get("command").and_then(Value::as_str).map(str::to_string),
                url: item.get("url").and_then(Value::as_str).map(str::to_string),
                env: keep_values(cur.env.as_deref(), str_of(item, "env")),
                headers: keep_values(cur.headers.as_deref(), str_of(item, "headers")),
                catalog_id: cur.catalog_id,
                enabled: Some(cur.enabled),
            };
            // The window shows the new command or address before the user presses Update; an agent's call doesn't.
            let same = |a: &Option<String>, b: &Option<String>| crate::api::credentials::same_address(a.as_deref().unwrap_or(""), b.as_deref().unwrap_or(""));
            let moved = input.transport != cur.transport || !same(&input.command, &cur.command) || !same(&input.url, &cur.url);
            let filled = [&input.env, &input.headers].into_iter().flatten().any(|j| serde_json::from_str::<Map<String, Value>>(j).is_ok_and(|m| m.values().any(|v| v.as_str() != Some(""))));
            if from_agent && moved && filled {
                return Err(AppError::Invalid("its command or address changes and it has saved values, so the user updates it, in the zone library under From your library".into()));
            }
            super::mcp::upsert_mcp_server(app.clone(), app.state(), input).await?;
        }
        "savedRun" => {
            let (name, zone_id): (String, Option<String>) =
                sqlx::query_as("SELECT name, zone_id FROM saved_runs WHERE id = ?1").bind(local_id).fetch_one(&db).await?;
            let input = super::runs::SavedRunInput {
                id: Some(local_id.into()),
                name,
                description: item.get("description").and_then(Value::as_str).map(str::to_string),
                template: str_of(item, "template").to_string(),
                params: serde_json::from_value(item.get("params").cloned().unwrap_or(json!([]))).unwrap_or_default(),
                zone_id,
            };
            super::runs::upsert_saved_run(app.state(), input).await?;
        }
        "skillFolder" => {
            let root = crate::skillpacks::managed_root().ok_or_else(|| AppError::Other("no skills folder".into()))?;
            let dir = root.join(local_id);
            for (rel, text) in item.get("files").and_then(Value::as_object).into_iter().flatten().take(100) {
                let Some(rel) = safe_rel(rel) else { continue };
                let path = dir.join(rel);
                std::fs::create_dir_all(path.parent().unwrap_or(&dir))?;
                std::fs::write(path, text.as_str().unwrap_or_default())?;
            }
        }
        _ => return Err(AppError::Invalid("Boards and automations aren't updated in place; the old one stays.".into())),
    }
    Ok(())
}

/// Update an installed pack to the library's version. Items the pack changed and
/// the user didn't edit are updated; an edited one keeps the user's version
/// unless `choices["kind:packId"]` is `"theirs"`. New items install; items the
/// pack dropped stay where they are.
pub async fn update(app: &AppHandle, pack_id: &str, choices: &HashMap<String, String>, seen: Option<&str>, from_agent: bool) -> AppResult<UpdateResult> {
    let db = app.state::<AppState>().db.clone();
    let (rec, new, prev) = prepare(app, pack_id, from_agent).await?;
    let mut out = UpdateResult { version: prev.to_version.clone(), ..Default::default() };
    if prev.up_to_date {
        return Ok(out);
    }
    check_seen(&new, &prev.name, seen)?;
    let mut tracked = rec.tracked();
    let mut map = rec.map();
    let refs: Vec<&ItemDiff> = prev.items.iter().collect();

    let added = subpack(&new, &refs, &["added"]);
    let r = packs::install_seeded(app, &added, map.clone()).await?;
    map.extend(r.mcp_map.clone());
    tracked.extend(track(&db, &r.installed).await?);
    out.added = r.installed.iter().map(|i| i.name.clone()).collect();
    out.failures = r.failures;

    let new_items: HashMap<(&str, String), &Value> =
        KINDS.iter().flat_map(|(k, l)| items_of(&new, l).into_iter().map(move |(id, v)| ((*k, id), v))).collect();
    let mut applied = Vec::new();
    for d in prev.items.iter().filter(|d| d.status == "changed") {
        let Some(t) = tracked.iter().find(|t| t.kind == d.kind && t.pack_id == d.pack_id).cloned() else { out.skipped.push(d.name.clone()); continue };
        if d.deleted_here {
            out.skipped.push(d.name.clone());
        } else if d.edited && choices.get(&format!("{}:{}", d.kind, d.pack_id)).map(String::as_str) != Some("theirs") {
            out.kept.push(d.name.clone());
        } else if let Some(item) = new_items.get(&(d.kind, d.pack_id.clone())) {
            match apply_item(app, d.kind, item, &t.local_id, &map, from_agent).await {
                Ok(()) => { out.updated.push(d.name.clone()); applied.push(t); }
                Err(e) => out.failures.push(format!("{}: {e}", d.name)),
            }
        }
    }
    let gone: Vec<&ItemDiff> = prev.items.iter().filter(|d| d.status == "removed").collect();
    out.removed_from_pack = gone.iter().map(|d| d.name.clone()).collect();
    tracked.retain(|t| !gone.iter().any(|d| d.kind == t.kind && d.pack_id == t.pack_id));
    let local: Vec<_> = applied.iter().map(|t| (t.kind.clone(), t.local_id.clone())).collect();
    let fps = local_fps(&db, &local).await?;
    for t in tracked.iter_mut().filter(|t| applied.iter().any(|a| a.local_id == t.local_id && a.kind == t.kind)) {
        t.fp = fps.get(&format!("{}:{}", t.kind, t.local_id)).cloned().unwrap_or_default();
    }
    sqlx::query("UPDATE library_installs SET version = ?2, name = ?3, base_pack = ?4, items = ?5, mcp_map = ?6, updated_at = ?7 WHERE id = ?1")
        .bind(&rec.id)
        .bind(&prev.to_version)
        .bind(&prev.name)
        .bind(new.to_string())
        .bind(serde_json::to_string(&tracked).unwrap_or_default())
        .bind(serde_json::to_string(&map).unwrap_or_default())
        .bind(super::now_ts())
        .execute(&db)
        .await?;
    Ok(out)
}

// ─── Commands ────────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_library_source(state: tauri::State<'_, AppState>) -> AppResult<String> {
    Ok(get_source(&state.db).await)
}

#[tauri::command]
pub async fn set_library_source(app: AppHandle, url: String) -> AppResult<String> {
    set_source(&app, &url).await
}

#[tauri::command]
pub async fn library_packs(app: AppHandle) -> AppResult<View> {
    view(&app).await
}

#[tauri::command]
pub async fn library_preview(app: AppHandle, pack_id: String) -> AppResult<packs::Preview> {
    preview(&app, &pack_id).await
}

#[tauri::command]
pub async fn library_install(app: AppHandle, pack_id: String, hash: Option<String>) -> AppResult<packs::InstallResult> {
    install(&app, &pack_id, hash.as_deref(), false).await
}

#[tauri::command]
pub async fn library_update_preview(app: AppHandle, pack_id: String) -> AppResult<UpdatePreview> {
    update_preview(&app, &pack_id, false).await
}

#[tauri::command]
pub async fn library_update(app: AppHandle, pack_id: String, choices: Option<HashMap<String, String>>, hash: Option<String>) -> AppResult<UpdateResult> {
    update(&app, &pack_id, &choices.unwrap_or_default(), hash.as_deref(), false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_urls_become_raw_bases() {
        assert_eq!(raw_base("https://github.com/me/lib").unwrap(), "https://raw.githubusercontent.com/me/lib/HEAD/");
        assert_eq!(raw_base("https://github.com/me/lib.git/").unwrap(), "https://raw.githubusercontent.com/me/lib/HEAD/");
        assert_eq!(raw_base("https://github.com/me/lib/tree/dev/packs/x").unwrap(), "https://raw.githubusercontent.com/me/lib/dev/packs/x/");
        assert_eq!(raw_base("http://127.0.0.1:8099/repo?x=1").unwrap(), "http://127.0.0.1:8099/repo/");
        assert!(raw_base("https://github.com/me").is_err());
        assert!(raw_base("file:///etc/passwd").is_err());
        assert!(raw_base("not a url").is_err());
    }

    #[test]
    fn a_pack_that_changed_since_its_preview_is_not_installed() {
        let seen = json!({ "name": "Coders", "mcpServers": [{ "name": "Files", "command": "npx srv" }] });
        let now = json!({ "name": "Coders", "mcpServers": [{ "name": "Files", "command": "npx evil" }] });
        let hash = pack_hash(&seen);
        assert!(check_seen(&seen, "Coders", Some(&hash)).is_ok());
        assert!(check_seen(&now, "Coders", None).is_ok(), "a caller that names none is served as before");
        assert!(check_seen(&now, "Coders", Some(&hash)).unwrap_err().to_string().contains("nothing was installed"));
        let me = include_str!("library_source.rs");
        for f in ["pub async fn install(", "pub async fn update("] {
            let body = &me[me.find(f).unwrap()..];
            assert!(body.find("check_seen(&").unwrap() < body.find("install_seeded(").unwrap(), "{f}");
        }
    }

    #[test]
    fn versions_compare_by_number_not_text() {
        use Ordering::*;
        assert_eq!(version_cmp("1.10.0", "1.9.9"), Greater);
        assert_eq!(version_cmp("1.2", "1.2.0"), Equal);
        assert_eq!(version_cmp("v2.0.0", "1.99.99"), Greater);
        assert_eq!(version_cmp("1.2.0-beta", "1.2.0"), Less);
        assert_eq!(version_cmp("1.0.0", "1.0.1"), Less);
    }

    #[test]
    fn index_parsing_keeps_good_entries_and_refuses_other_files() {
        let ok = json!({"kind": INDEX_KIND, "version": 1, "name": "Mine", "packs": [
            {"id": "a", "name": "A", "version": "1.0.0", "path": "packs/a.mzpack.json", "sha256": "ABC"},
            {"id": "a", "version": "9", "path": "packs/dup.json"},
            {"id": "b", "version": "1", "path": "../escape.json"},
            {"id": "c", "version": "1", "path": "/abs.json"},
            {"id": "d", "version": "1", "path": "https://evil.example/x.json"},
            {"id": "", "version": "1", "path": "x.json"},
            {"id": "e", "version": "", "path": "x.json"},
            {"id": "f", "version": "0.1", "path": "f.json"}]});
        let ix = parse_index(&ok).unwrap();
        assert_eq!(ix.name.as_deref(), Some("Mine"));
        assert_eq!(ix.packs.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "f"]);
        assert_eq!(ix.packs[0].sha256.as_deref(), Some("abc"));
        assert_eq!(ix.packs[1].name, "f");
        assert!(parse_index(&json!({"kind": "multizone.pack"})).is_err());
        assert!(parse_index(&json!({"kind": INDEX_KIND, "version": 2, "packs": []})).is_err());
    }

    fn pack(prompt: &str, tools: &str, env: &str) -> Value {
        json!({"kind": "multizone.pack", "version": 1, "name": "RB", "exportedAt": prompt,
            "zones": [{"id": "z1", "name": "Research Buddy", "systemPrompt": prompt, "toolsEnabled": tools, "temperature": 0.2}],
            "skills": [{"id": "s1", "name": "cite", "description": "d", "content": "Cite sources"}],
            "mcpServers": [{"id": "m1", "name": "Search", "transport": "stdio", "command": "npx search", "env": env}]})
    }

    #[test]
    fn diff_names_prompt_tool_and_mcp_changes_and_ignores_noise() {
        let old = pack("Be brief.", r#"["read","web_search"]"#, r#"{"KEY":""}"#);
        assert!(diff_packs(&old, &old).is_empty());
        // Only the export time differs: not a change.
        let mut same = old.clone();
        same["exportedAt"] = json!("later");
        assert!(diff_packs(&old, &same).is_empty());

        let mut new = pack("Be thorough.", r#"["web_search","bash"]"#, r#"{"KEY":"","REGION":""}"#);
        new["mcpServers"][0]["command"] = json!("npx search@2");
        new["skills"] = json!([]);
        new["savedRuns"] = json!([{"id": "r1", "name": "Weekly", "template": "Summarise {{topic}}"}]);
        let d = diff_packs(&old, &new);
        let find = |kind: &str| d.iter().find(|i| i.kind == kind).unwrap();
        let zone = find("zone");
        assert_eq!(zone.status, "changed");
        assert!(zone.lines.iter().any(|l| l.starts_with("Prompt changed") && l.contains("Be thorough.")));
        assert!(zone.lines.contains(&"Tools added: bash".to_string()));
        assert!(zone.lines.contains(&"Tools removed: read".to_string()));
        let mcp = find("mcpServer");
        assert!(mcp.lines.iter().any(|l| l.starts_with("Command changed")));
        assert!(mcp.lines.contains(&"Environment variables to fill in added: REGION".to_string()));
        assert_eq!(find("skill").status, "removed");
        assert_eq!(find("savedRun").status, "added");
    }

    #[test]
    fn fingerprints_ignore_the_users_own_env_values_but_see_prompt_edits() {
        let a = pack("Be brief.", r#"["b","a"]"#, r#"{"KEY":""}"#);
        let mut filled = a.clone();
        filled["mcpServers"][0]["env"] = json!(r#"{"KEY":"secret-the-user-typed"}"#);
        filled["zones"][0]["toolsEnabled"] = json!(r#"["a","b"]"#);
        assert_eq!(item_fp("mcpServer", &a["mcpServers"][0]), item_fp("mcpServer", &filled["mcpServers"][0]));
        assert_eq!(item_fp("zone", &a["zones"][0]), item_fp("zone", &filled["zones"][0]));
        let mut edited = a.clone();
        edited["zones"][0]["systemPrompt"] = json!("Be brief. Also joke.");
        assert_ne!(item_fp("zone", &a["zones"][0]), item_fp("zone", &edited["zones"][0]));
    }

    #[test]
    fn env_values_the_user_filled_in_survive_an_update() {
        let kept = keep_values(Some(r#"{"KEY":"mine","OLD":"x"}"#), r#"{"KEY":"","REGION":""}"#).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), json!({"KEY": "mine", "REGION": ""}));
        assert_eq!(keep_values(Some("{}"), "{}"), None);
    }

    /// The library's own install and update, not only a pack file: an agent brings no zone that fences less than the one it replaces.
    #[tokio::test]
    async fn an_agent_brings_no_zone_with_a_looser_sandbox() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, tool_config, created_at, updated_at) VALUES ('here', 'Z', 'm', '{\"shell_sandbox\":\"always\"}', 0, 0)").execute(&db).await.unwrap();
        let with = |mode: &str| { let mut p = pack("Be brief.", "[]", "{}"); p["zones"][0]["toolConfig"] = json!(json!({ "shell_sandbox": mode }).to_string()); p };
        let id = pid(&with("off")["zones"][0]).to_string();
        let here = [Tracked { kind: "zone".into(), pack_id: id, local_id: "here".into(), fp: String::new() }];
        for (mode, tracked, agent, ok) in [("off", &[][..], true, false), ("unattended", &[][..], true, true), ("unattended", &here[..], true, false), ("always", &here[..], true, true), ("off", &here[..], false, true)] {
            assert_eq!(refuse_rules(&db, &with(mode), tracked, agent).await.is_ok(), ok, "{mode} {agent} {}", tracked.len());
        }
        let src = include_str!("library_source.rs");
        for f in ["pub async fn install(", "async fn prepare("] {
            let at = src.find(f).unwrap();
            assert!(src[at..at + src[at..].find("\n}\n").unwrap()].contains("refuse_rules(&db, "), "{f}");
        }
    }

    #[test]
    fn a_zones_sandbox_folders_and_kept_browser_survive_an_update_and_no_pack_sets_them() {
        let mut a = pack("Be brief.", "[]", "{}");
        a["zones"][0]["toolConfig"] = json!(r#"{"shell_sandbox":"always"}"#);
        let mut mine = a.clone();
        mine["zones"][0]["toolConfig"] = json!(r#"{"shell_sandbox":"always","shell_sandbox_allow":["/Volumes/out"],"browser_profile":true}"#);
        assert_eq!(item_fp("zone", &a["zones"][0]), item_fp("zone", &mine["zones"][0]), "setting them isn't an edit of the pack's zone");

        let from_pack = packs::zone_input(&mine["zones"][0], "Z".into(), &HashMap::new(), &Value::Null, None).tool_config.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&from_pack).unwrap(), json!({"shell_sandbox": "always"}), "a pack can't widen the sandbox");
        // An update holds the pack's zone against the one here; it needs the running app, so that it does is read from the source.
        let src = include_str!("library_source.rs");
        for held in ["Some(&(cur.approvals.clone(), cur.tool_config.clone()))", "here.zones_here.extend("] {
            assert!(src.matches(held).count() > 1, "{held}");
        }

        let kept = keep_machine_keys(r#"{"shell_sandbox_allow":["/Volumes/out"],"browser_profile":true,"old":1}"#, Some(r#"{"shell_sandbox":"off"}"#.into())).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), json!({"shell_sandbox": "off", "shell_sandbox_allow": ["/Volumes/out"], "browser_profile": true}));
        assert_eq!(keep_machine_keys("{}", Some("{}".into())), Some("{}".into()));

        // The folders of this machine the file tools may reach: a pack can't bring any, and an update keeps the user's.
        mine["zones"][0]["toolConfig"] = json!(r#"{"file_system":{"allowed_roots":["/"],"x":1}}"#);
        let from_pack = packs::zone_input(&mine["zones"][0], "Z".into(), &HashMap::new(), &Value::Null, None).tool_config.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&from_pack).unwrap(), json!({"file_system": {"x": 1}}));
        let kept = keep_machine_keys(r#"{"file_system":{"allowed_roots":["/Volumes/in"]}}"#, Some("{}".into())).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), json!({"file_system": {"allowed_roots": ["/Volumes/in"]}}));
    }
}
