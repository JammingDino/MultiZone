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
use crate::api::credentials::{mask_command, mask_url, same_address, HIDDEN};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

pub const INDEX_KIND: &str = "multizone.library";
pub(crate) const SOURCE_KEY: &str = "library_source";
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
            if id.is_empty() || version.is_empty() || safe_rel(path).is_none() || !seen.insert(id.to_string()) {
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
    if kind == "automation" {
        return crate::triggers::content(v);
    }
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
        "board" => &["paper", "paperColor", "unit"],
        _ => &[],
    };
    let mut m: Map<String, Value> = fields.iter().map(|k| (k.to_string(), v.get(*k).cloned().unwrap_or(Value::Null))).collect();
    if let Some(tc) = m.get("toolConfig").and_then(Value::as_str).map(packs::without_machine_keys) {
        m.insert("toolConfig".into(), json!(tc));
    }
    match kind {
        "zone" => { m.insert("toolsEnabled".into(), names("toolsEnabled")); }
        "mcpServer" => { m.insert("env".into(), names("env")); m.insert("headers".into(), names("headers")); }
        // How a finger or a pen works on it (touch, pressure) is the user's.
        "board" => {
            for k in ["items", "pages"] { m.insert(k.into(), json!(v[k].as_array().cloned().unwrap_or_default())); }
            m.insert("scale".into(), json!(v["scale"].as_f64().unwrap_or(1.0)));
        }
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

/// A changed text as it was and as it is, without the long stretches at its start and end that stayed the same: a change far
/// into a prompt must show. What is left out is counted.
fn changed_part(old: &str, new: &str) -> (String, String) {
    let (o, n): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let start = o.iter().zip(&n).take_while(|(a, b)| a == b).count();
    let most = o.len().min(n.len()) - start;
    let end = o.iter().rev().zip(n.iter().rev()).take(most).take_while(|(a, b)| a == b).count();
    // From a whole word on, where there is one near.
    let near = |same: &[char]| same.iter().position(|c| c.is_whitespace()).map_or(0, |i| i + 1);
    let from = if start > 40 { start - 30 + near(&o[start - 30..start]) } else { 0 };
    let to = if end > 40 { end - 30 + near(&o[o.len() - end..].iter().take(30).rev().copied().collect::<Vec<_>>()) } else { 0 };
    // Characters that don't show, or turn the text around them, could hide what it says.
    let shown = |c: &char| if matches!(*c, '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}' | '\u{E0000}'..='\u{E007F}') { '\u{FFFD}' } else { *c };
    const MOST: usize = 4000;
    let cut = |t: &[char]| {
        let part = &t[from..t.len() - to];
        let mut s = short(&part.iter().take(MOST).map(shown).collect::<String>(), MOST);
        if part.len() > MOST { s.push_str(&format!("… and {} more characters", part.len() - MOST)); }
        format!("“{}{s}{}”", if from > 0 { "…" } else { "" }, if to > 0 { "…" } else { "" })
    };
    (cut(&o), cut(&n))
}

/// `timeOfDay` as words, and a setting's value in them.
pub(super) fn words(key: &str) -> String {
    match key {
        "carryOn" => "Goes on after a restart".into(),
        "catchUp" => "Missed events it catches up on".into(),
        "if" => "Only if".into(),
        "ask" => "Asks you first".into(),
        "message" => "What it asks you".into(),
        "toolConfig" => "Tool settings".into(),
        "isLeader" => "Can hand work to other zones".into(),
        k if k.chars().count() > 60 => short(k, 60),
        "after" => "Comes after step".into(),
        "runName" => "Name of its first step".into(),
        "paperColor" => "Paper colour".into(),
        _ => key.chars().enumerate().flat_map(|(i, c)| match c {
            '_' => vec![' '],
            c if i == 0 => c.to_uppercase().collect::<Vec<_>>(),
            c if c.is_uppercase() => std::iter::once(' ').chain(c.to_lowercase()).collect(),
            c => vec![c],
        }).collect(),
    }
}
pub(super) fn said(v: &Value) -> String {
    let list = |l: Vec<String>, by: &str| if l.is_empty() { "none".to_string() } else { l.join(by) };
    match v {
        Value::Null => "none".into(),
        Value::Bool(b) => if *b { "yes" } else { "no" }.into(),
        Value::String(s) if s.is_empty() => "none".into(),
        Value::String(s) => s.clone(),
        Value::Array(a) => list(a.iter().map(said).collect(), ", "),
        Value::Object(o) => list(o.values().map(said).collect(), " "),
        n => n.to_string(),
    }
}

/// Every key two objects differ in, as a sentence each.
fn key_diffs(before: &str, o: &Value, n: &Value, skip: &[&str], out: &mut Vec<String>) {
    let keys: std::collections::BTreeSet<&String> = [o, n].into_iter().filter_map(Value::as_object).flat_map(Map::keys).collect();
    for k in keys.into_iter().filter(|k| !skip.contains(&k.as_str()) && o[k.as_str()] != n[k.as_str()]) {
        let (a, b) = (&o[k.as_str()], &n[k.as_str()]);
        let none = |v: &Value| v.is_null() || v == "";
        let text = |v: &Value| if none(v) { String::new() } else { said(v) };
        let (mut x, mut y) = (text(a), text(b));
        if a.is_string() || b.is_string() || x.len().max(y.len()) > 60 {
            (x, y) = changed_part(&x, &y);
        }
        if none(a) { x = "none".into(); }
        if none(b) { y = "none".into(); }
        out.push(format!("{before}{} changed: {x} → {y}", words(k)));
    }
}

/// What a new version changes in an automation, said in full: this is what the user agrees to. `zones`: what the pack's zones
/// are called here, by their id in the pack.
fn describe_automation(old: &Value, new: &Value, zones: &HashMap<String, String>) -> Vec<String> {
    let (o, n) = (Value::Object(norm("automation", old)), Value::Object(norm("automation", new)));
    let mut out = Vec::new();
    let list = |v: &Value| v["steps"].as_array().cloned().unwrap_or_default();
    let (os, ns) = (list(&o), list(&n));
    let named = |s: &Value| Some(str_of(s, "name")).filter(|t| !t.trim().is_empty()).map(|t| format!(" “{}”", short(t, 80))).unwrap_or_default();
    // First what it no longer waits for: that is what makes it do more by itself.
    for (i, w) in os.iter().enumerate() {
        let now = ns.iter().find(|s| s["id"] == w["id"]);
        if w["type"] == "approval" && now.is_none_or(|s| s["type"] != "approval") {
            out.push(format!("It no longer stops to ask you {}", changed_part("", str_of(w, "message")).1));
        } else if !w["ask"].is_null() && now.is_some_and(|s| s["ask"].is_null()) {
            out.push(format!("Step {}{} no longer asks you before it runs", i + 2, named(w)));
        }
    }
    key_diffs("", &o, &n, &["kind", "config", "steps"], &mut out);
    key_diffs("What sets it off: ", &o["config"], &n["config"], &[], &mut out);
    let empty = vec![];
    let raw = new["steps"].as_array().unwrap_or(&empty);
    // One of another type is another step: it doesn't keep its zone either (`triggers::pack_update`).
    let same = |a: &Value, b: &Value| a["id"] == b["id"] && a["type"] == b["type"];
    for (i, s) in ns.iter().enumerate() {
        let at = i + 2;
        let next = |s: &Value, n: usize| s["after"] == json!([{ "step": n - 1 }]); // simply after the one before it
        let Some((w, was)) = os.iter().enumerate().find(|(_, w)| same(w, s)) else {
            let zone = raw.iter().filter(|r| r.is_object()).nth(i).and_then(|r| zones.get(str_of(r, "zoneId")));
            let zone = zone.map_or_else(|| "this automation's own zone".to_string(), |z| format!("the zone “{}”", short(z, 80)));
            let does = match str_of(s, "type") {
                "approval" => format!("stops and asks you {}", changed_part("", str_of(s, "message")).1),
                "split" => format!("goes one of two ways: {}", changed_part("", &said(&s["if"])).1),
                _ => format!("runs in {zone}: {}", changed_part("", str_of(s, "prompt")).1),
            };
            out.push(format!("New step {at}{}: {does}", named(s)));
            let told = |k: &str| match k {
                "if" => s["type"] == "split",
                "after" => next(s, at),
                _ => s[k].is_null(),
            };
            out.extend(["after", "if", "ask", "retries"].iter().filter(|k| !told(k) && !s[**k].is_null()).map(|k| format!("New step {at}: {}: {}", words(k), changed_part("", &said(&s[*k])).1)));
            continue;
        };
        let skip = [Some("id"), s["ask"].is_null().then_some("ask"), (next(was, w + 2) && next(s, at)).then_some("after")];
        key_diffs(&format!("Step {at}{}: ", named(s)), was, s, &skip.into_iter().flatten().collect::<Vec<_>>(), &mut out);
    }
    for (i, w) in os.iter().enumerate().filter(|(_, w)| w["type"] != "approval" && !ns.iter().any(|s| same(w, s))) {
        out.push(format!("Step {}{} is gone: {}", i + 2, named(w), changed_part("", &if w["type"] == "split" { said(&w["if"]) } else { str_of(w, "prompt").to_string() }).1));
    }
    out
}

fn describe_board(old: &Value, new: &Value) -> Vec<String> {
    let (o, n) = (Value::Object(norm("board", old)), Value::Object(norm("board", new)));
    let list = |v: &Value, k: &str| v[k].as_array().cloned().unwrap_or_default();
    let (was, now) = (list(&o, "items"), list(&n, "items"));
    let mut left: HashMap<String, i64> = HashMap::new();
    was.iter().for_each(|i| *left.entry(i.to_string()).or_default() += 1);
    now.iter().for_each(|i| *left.entry(i.to_string()).or_default() -= 1);
    let (gone, came) = left.values().fold((0, 0), |(g, c), n| (g + (*n).max(0), c + (-*n).max(0)));
    let mut out = Vec::new();
    if gone + came > 0 {
        out.push(format!("{} items instead of {}: {came} new, {gone} of the old ones gone", now.len(), was.len()));
    } else if was != now {
        out.push("What lies on top of what changed".into());
    }
    if o["pages"] != n["pages"] {
        out.push(format!("Pages changed: {} → {}", list(&o, "pages").len().max(1), list(&n, "pages").len().max(1)));
    }
    key_diffs("", &o, &n, &["items", "pages"], &mut out);
    out
}

/// Plain sentences on what differs between two versions of one item (`zones` as in [`describe_automation`]).
fn describe(kind: &str, old: &Value, new: &Value, zones: &HashMap<String, String>) -> Vec<String> {
    match kind {
        "automation" => return describe_automation(old, new, zones),
        "board" => return describe_board(old, new),
        _ => {}
    }
    let (o, n) = (norm(kind, old), norm(kind, new));
    let mut lines = Vec::new();
    for (k, nv) in &n {
        let ov = o.get(k).unwrap_or(&Value::Null);
        let unset = |v: &Value| v.is_null() || *v == false || v.as_str().is_some_and(|s| ["", "{}", "[]"].contains(&s));
        if ov == nv || (unset(ov) && unset(nv)) {
            continue;
        }
        let text = |label: &str| { let (a, b) = changed_part(ov.as_str().unwrap_or(""), nv.as_str().unwrap_or("")); format!("{label} changed: {a} → {b}") };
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
            "approvals" => lines.extend(crate::approvals::stricter(ov.as_str(), nv.as_str()).into_iter().map(|s| format!("Stricter now: {s}"))),
            // Tool settings are an object written as text: what changed inside them, not that something did.
            _ => {
                let open = |v: &Value| v.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).filter(Value::is_object);
                match (open(ov), open(nv)) {
                    (None, None) => key_diffs("", &json!({ k: ov }), &json!({ k: nv }), &[], &mut lines),
                    (a, b) => key_diffs(&format!("{}: ", words(k)), &a.unwrap_or(json!({})), &b.unwrap_or(json!({})), &[], &mut lines),
                }
            }
        }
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
    /// The new version's own, whole ([`packs::texts`]); none for one that is gone from the pack.
    pub texts: Vec<packs::ItemText>,
    /// Changed in the pack and edited here since it was installed: the user picks.
    pub edited: bool,
    /// Changed in the pack but deleted here: left alone.
    pub deleted_here: bool,
    /// Installed before boards and automations were updated in place, and not as the pack brought it: whether the user
    /// changed it can't be told, so it counts as `edited`.
    pub unsure: bool,
    /// "Keep both" is a choice for it (a board or an automation).
    pub can_keep_both: bool,
    /// The new version starts in another way, which an automation can't change to: it is added beside the one here.
    pub beside: bool,
    /// An automation that is switched on here, or a zone that one runs in.
    #[serde(skip)]
    on: bool,
    /// [`item_fp`] of the one here when this was worked out.
    #[serde(skip)]
    here: String,
}

impl ItemDiff {
    fn new(kind: &'static str, id: &str, item: &Value, status: &'static str) -> Self {
        let no = false;
        Self { kind, pack_id: id.into(), name: name_of(item), status, lines: vec![], texts: if status == "removed" { vec![] } else { packs::texts(kind, item) }, edited: no, deleted_here: no, unsure: no, can_keep_both: no, beside: no, on: no, here: String::new() }
    }
}

/// Kinds whose update is told by what is here, not only by what the pack changed, and that can be kept beside the new one.
fn is_whole(kind: &str) -> bool {
    matches!(kind, "board" | "automation")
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
    let zones = items_of(new, "zones").into_iter().map(|(id, z)| (id, name_of(z))).collect();
    for (kind, list) in KINDS {
        let (o, n) = (items_of(old, list), items_of(new, list));
        for (id, item) in &n {
            match o.get(id) {
                None => out.push(ItemDiff::new(kind, id, item, "added")),
                Some(prev) if item_fp(kind, prev) != item_fp(kind, item) => {
                    let mut lines = describe(kind, prev, item, &zones);
                    if lines.is_empty() {
                        lines.push("Changed".into());
                    }
                    out.push(ItemDiff { lines, ..ItemDiff::new(kind, id, item, "changed") });
                }
                _ => {}
            }
        }
        for (id, item) in &o {
            if !n.contains_key(id) {
                out.push(ItemDiff::new(kind, id, item, "removed"));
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
    /// A zone: the approval rules, sandbox and guest tools it was given by the pack, over all its versions. None: installed before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    given: Option<Value>,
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

/// What is installed here as it is now, by `kind:localId`, with nothing stripped. An item the user deleted is missing.
async fn here_now(db: &SqlitePool, local: &[(String, String)]) -> AppResult<HashMap<String, Value>> {
    let ids = |k: &str| local.iter().filter(|(kind, _)| kind == k).map(|(_, id)| id.clone()).collect::<Vec<_>>();
    let still = |ids: Vec<String>, table: &'static str| async move {
        let have: HashSet<String> = sqlx::query_scalar(&format!("SELECT id FROM {table}")).fetch_all(db).await?.into_iter().collect();
        AppResult::Ok(ids.into_iter().filter(|i| have.contains(i)).collect::<Vec<_>>())
    };
    let sel = PackSelection {
        zone_ids: ids("zone"),
        skill_ids: ids("skill"),
        skill_folders: ids("skillFolder"),
        mcp_server_ids: ids("mcpServer"),
        saved_run_ids: ids("savedRun"),
        trigger_ids: still(ids("automation"), "triggers").await?,
        board_ids: still(ids("board"), "boards").await?,
        ..Default::default()
    };
    let pack = packs::unstripped(db, &sel, None).await?;
    let mut out = HashMap::new();
    for (kind, list) in KINDS {
        for (id, item) in items_of(&pack, list) {
            // A folder skill goes by its on-disk name (what an install tracks it by).
            out.insert(format!("{kind}:{id}"), item.clone());
        }
    }
    Ok(out)
}

async fn local_fps(db: &SqlitePool, local: &[(String, String)]) -> AppResult<HashMap<String, String>> {
    let fp = |(k, v): (String, Value)| { let f = item_fp(k.split(':').next().unwrap_or(""), &v); (k, f) };
    Ok(here_now(db, local).await?.into_iter().map(fp).collect())
}

/// The pack's zones that are here: their id in the pack → here. An id the pack didn't bring leads nowhere.
async fn zone_map(db: &SqlitePool, tracked: &[Tracked]) -> AppResult<HashMap<String, String>> {
    let have: HashSet<String> = sqlx::query_scalar("SELECT id FROM zones").fetch_all(db).await?.into_iter().collect();
    Ok(tracked.iter().filter(|t| t.kind == "zone" && have.contains(&t.local_id)).map(|t| (t.pack_id.clone(), t.local_id.clone())).collect())
}

/// A pack's item with the MCP servers it names as they are called here.
fn with_ids_here(item: &Value, map: &HashMap<String, String>) -> Value {
    serde_json::from_str(&packs::remap_mcp(&item.to_string(), map)).unwrap_or_else(|_| item.clone())
}

/// A zone's rules as [`packs::ZoneHere::was`] has them.
fn rules_of(approvals: Option<&str>, tool_config: Option<&str>) -> Value {
    let cfg = tool_config.and_then(|c| serde_json::from_str::<Value>(c).ok()).unwrap_or_default();
    let cfg: Map<String, Value> = ["shell_sandbox", "guestTools"].iter().filter_map(|k| Some((k.to_string(), cfg.get(k)?.clone()))).collect();
    json!({ "approvals": approvals, "toolConfig": (!cfg.is_empty()).then(|| Value::Object(cfg).to_string()) })
}

/// The rules a zone was given once the pack's `item` is written over it: `given` so far, and what `item` makes stricter.
fn given_with(item: &Value, given: &Value) -> Value {
    let text = |k: &str| given[k].as_str().map(str::to_string);
    let untouched = packs::ZoneHere { approvals: text("approvals"), tool_config: text("toolConfig").unwrap_or_default(), was: given.clone() };
    let r = packs::zone_rules(item, &Value::Null, Some(&untouched));
    rules_of(r.approvals.as_deref(), r.tool_config.as_deref())
}

/// The zones here that came with `rec`, by their id in the pack.
async fn zones_here(db: &SqlitePool, rec: &Rec) -> AppResult<HashMap<String, packs::ZoneHere>> {
    let (base, map, mut out) = (rec.base(), rec.map(), HashMap::new());
    let olds = items_of(&base, "zones");
    for t in rec.tracked().into_iter().filter(|t| t.kind == "zone") {
        let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT approvals, tool_config FROM zones WHERE id = ?1").bind(&t.local_id).fetch_optional(db).await?;
        let Some((approvals, tool_config)) = row else { continue };
        let was = match t.given {
            Some(g) => g,
            // Installed before this was kept. Nobody touched it: what it has is what it was given.
            None if local_fps(db, &[("zone".into(), t.local_id.clone())]).await?.values().any(|fp| *fp == t.fp) => rules_of(approvals.as_deref(), Some(&tool_config)),
            // Else it may have been given what the pack last had: a rule of those that isn't here stays out, and the preview says so.
            None => olds.get(&t.pack_id).map(|z| given_with(&with_ids_here(z, &map), &Value::Null)).unwrap_or_default(),
        };
        out.insert(t.pack_id, packs::ZoneHere { approvals, tool_config, was });
    }
    Ok(out)
}

/// Whether the zone's approval rules, sandbox or guest tools aren't as the pack gave them.
fn own_rules(here: &packs::ZoneHere) -> bool {
    let open = |s: Option<&str>| s.and_then(|s| serde_json::from_str::<Value>(s).ok()).filter(|v| *v != json!({}));
    let mode = |s: Option<&str>| open(s).map(|v| (v["shell_sandbox"].clone(), v["guestTools"].clone())).filter(|(m, g)| !m.is_null() || !g.is_null());
    open(here.approvals.as_deref()) != open(here.was["approvals"].as_str()) || mode(Some(&here.tool_config)) != mode(here.was["toolConfig"].as_str())
}

/// What updating `rec` to `new` changes here, written nowhere.
async fn compare(db: &SqlitePool, rec: &Rec, new: &Value) -> AppResult<Vec<ItemDiff>> {
    let base = rec.base();
    let mut diffs = diff_packs(&base, new);
    let tracked = rec.tracked();
    let here = here_now(db, &tracked.iter().map(|t| (t.kind.clone(), t.local_id.clone())).collect::<Vec<_>>()).await?;
    let find = |kind: &str, id: &str| tracked.iter().find(|t| t.kind == kind && t.pack_id == id).and_then(|t| Some((t, here.get(&format!("{kind}:{}", t.local_id))?)));
    // What is new says what it is and what it will be called, as an install does (both lists go by kind, then id).
    let added = subpack(new, |k, id| diffs.iter().any(|d| d.status == "added" && d.kind == k && d.pack_id == id));
    let items = packs::preview_against(&added, &packs::taken(db).await?).items;
    for (d, i) in diffs.iter_mut().filter(|d| d.status == "added").zip(items) {
        (d.name, d.lines, d.texts) = (i.install_as, vec![i.detail], i.texts);
    }
    let zones: HashMap<String, String> = diffs.iter().filter(|d| d.kind == "zone" && d.status == "added").map(|d| (d.pack_id.clone(), d.name.clone()))
        .chain(tracked.iter().filter(|t| t.kind == "zone").filter_map(|t| Some((t.pack_id.clone(), name_of(here.get(&format!("zone:{}", t.local_id))?))))).collect();
    let on: Vec<(String, Option<String>, String)> = sqlx::query_as("SELECT name, zone_id, steps FROM triggers WHERE enabled = 1 AND NOT as_schedule").fetch_all(db).await?;
    let runs_in = |zone: &str| on.iter().filter(|(_, own, steps)| own.as_deref() == Some(zone) || serde_json::from_str::<Vec<Value>>(steps).unwrap_or_default().iter().any(|s| s["zoneId"] == zone)).map(|(name, ..)| format!("“{}”", short(name, 80))).collect::<Vec<_>>();
    for d in diffs.iter_mut().filter(|d| d.status == "removed") {
        d.deleted_here = find(d.kind, &d.pack_id).is_none();
    }
    let (settings, held) = (packs::app_settings(db).await?, zones_here(db, rec).await?);
    for (kind, list) in KINDS {
        let (olds, news) = (items_of(&base, list), items_of(new, list));
        if is_whole(kind) {
            // Updates before these were updated in place left them behind: not what the pack changed now, but not what is here either.
            for (id, item) in &news {
                let missed = find(kind, id).is_some_and(|(t, now)| t.fp.is_empty() && item_fp(kind, now) != item_fp(kind, item));
                if missed && !diffs.iter().any(|d| d.kind == kind && &d.pack_id == id) {
                    diffs.push(ItemDiff::new(kind, id, item, "changed"));
                }
            }
        }
        for d in diffs.iter_mut().filter(|d| d.kind == kind && d.status == "changed") {
            let (Some((t, now)), Some(item)) = (find(kind, &d.pack_id), news.get(&d.pack_id)) else { d.deleted_here = true; continue };
            // A zone as it would be written: without the rules that are looser than the user's own.
            let mut item = (*item).clone();
            let mut says = Vec::new();
            if kind == "skillFolder" {
                (item, says) = folder_after(now, olds.get(&d.pack_id).copied().unwrap_or(&Value::Null), &item, &t.local_id);
            }
            if kind == "mcpServer" {
                item = with_keys_here(&item, now);
            }
            if kind == "zone" {
                item = with_ids_here(&item, &rec.map());
                let r = packs::zone_rules(&item, &settings, held.get(&d.pack_id));
                d.texts = packs::zone_texts(&item, r.tool_config.as_deref().unwrap_or_default());
                // The rules of the user's that stay though the pack is stricter: what an install would have given.
                let all = packs::zone_rules(&item, &settings, None);
                let cfg = |c: &Option<String>| c.as_deref().and_then(|c| serde_json::from_str::<Value>(c).ok()).unwrap_or_default();
                let sandbox = |c: &Option<String>| cfg(c)["shell_sandbox"] == "always";
                says = crate::approvals::stricter(r.approvals.as_deref(), all.approvals.as_deref());
                if sandbox(&all.tool_config) && !sandbox(&r.tool_config) { says.push("its commands always run in the shell sandbox".into()); }
                if let (Some(pack), Some(own)) = (cfg(&all.tool_config)["guestTools"].as_array(), cfg(&r.tool_config)["guestTools"].as_array()) {
                    if own.iter().any(|t| !pack.contains(t)) { says.push("guests in a shared chat may use fewer tools".into()); }
                }
                says.iter_mut().for_each(|s| *s = format!("Stricter in the pack, but this zone's own rule stays: {s}"));
                (item["approvals"], item["toolConfig"]) = (json!(r.approvals), json!(r.tool_config));
                // What a zone gets when its pack doesn't say (`upsert_zone_in`).
                for (k, v) in [("thinkingEnabled", json!(true)), ("thinkingEffort", json!("medium"))] {
                    if item[k].is_null() { item[k] = v; }
                }
            }
            let item = &item;
            let (fp, new_fp) = (item_fp(kind, now), item_fp(kind, item));
            d.edited = fp != t.fp && fp != new_fp;
            d.here = fp;
            if !is_whole(kind) {
                // Taking the new one changes what is here, which may be behind what the pack last had.
                if d.edited || matches!(kind, "zone" | "skillFolder") { d.lines = describe(kind, now, item, &zones); }
                d.lines.extend(says);
                // What was left out is said with the warnings (`packs::zone_warnings`).
                if kind == "zone" && held.get(&d.pack_id).is_some_and(own_rules) { d.lines.push("The approval rules and sandbox this zone has stay.".into()); }
                let names = |v: &Value| norm(kind, v)["env"].clone();
                if kind == "mcpServer" && str_of(item, "transport") == "stdio" {
                    // The approval is for the command with its variables (`mcp::trust::fingerprint`).
                    if server_moved(now, item) || names(now) != names(item) { d.lines.push("It won't start until you approve it again.".into()); }
                } else if kind == "mcpServer" && server_moved(now, item) {
                    d.lines.push("It is switched off until you switch it on again, in Settings → MCP, so nothing you filled in goes to the new address by itself.".into());
                }
                if d.lines.is_empty() { d.lines.push(if kind == "zone" { "Nothing in yours would change." } else { "Changed" }.into()); }
                let live = if kind == "zone" { runs_in(&t.local_id) } else { vec![] };
                d.on = !live.is_empty();
                if d.on { d.lines.push(format!("Switched on and running in this zone: {}", live.join(", "))); }
                continue;
            }
            d.name = name_of(now);
            d.can_keep_both = true;
            d.unsure = d.edited && t.fp.is_empty();
            if t.fp.is_empty() && olds.get(&d.pack_id).is_some_and(|b| item_fp(kind, b) == d.here) {
                (d.unsure, d.edited) = (false, false); // still just what the pack brought
            }
            d.lines = describe(kind, now, item, &zones);
            if kind == "board" {
                if !d.edited { d.lines.push("The board as it is now is kept in its History.".into()); }
                continue;
            }
            d.on = sqlx::query_scalar("SELECT enabled FROM triggers WHERE id = ?1").bind(&t.local_id).fetch_optional(db).await?.unwrap_or(false);
            if now["kind"] != item["kind"] {
                (d.beside, d.edited, d.unsure, d.can_keep_both) = (true, false, false, false);
                d.lines = vec![format!("The new version is set off in another way ({} instead of {}), so it is added beside yours, switched off. Yours stays as it is.", short(&said(&item["kind"]), 40), said(&now["kind"]))];
                continue;
            }
            d.lines.push(match (d.on, d.edited) {
                (true, false) => "It is on here and stays on: its next run does the new version. A run that is going finishes the old one.",
                (true, true) => "It is on here and stays on: if you take the new one, its next run does that.",
                _ => "It is off here and stays off.",
            }.into());
            d.lines.push("Your zones, project, folder, sign-ins and limits stay as you set them.".into());
        }
    }
    Ok(diffs)
}

// ─── Fetching ────────────────────────────────────────────────────────────────

async fn get_text(url: &str) -> AppResult<String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("MultiZone-library")
        .build()
        .map_err(|e| AppError::Other(e.to_string()))?;
    let res = client.get(url).send().await?;
    let mut res = crate::error::no_web_page(res, "The library").await?;
    if !res.status().is_success() {
        return Err(AppError::Other(format!("The library answered {} for {url}.", res.status())));
    }
    // Piece by piece, so one too big is dropped at the limit and not held whole first.
    let mut bytes = Vec::new();
    while let Some(part) = res.chunk().await.map_err(|e| AppError::Other(format!("Couldn't read the library: {e}")))? {
        if bytes.len() + part.len() > MAX_BYTES {
            return Err(AppError::Invalid("That file is too big for a library.".into()));
        }
        bytes.extend_from_slice(&part);
    }
    String::from_utf8(bytes).map_err(|_| AppError::Invalid("That file isn't text.".into()))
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

/// Installs and updates: two at once would each write down what is here without the other's.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn preview(app: &AppHandle, pack_id: &str) -> AppResult<packs::Preview> {
    let (_, base, e) = entry(app, pack_id).await?;
    let pack = fetch_pack(&base, &e).await?;
    let mut p = packs::preview_against(&pack, &packs::taken(&app.state::<AppState>().db).await?);
    p.hash = Some(pack_hash(&pack));
    Ok(p)
}

pub async fn install(app: &AppHandle, pack_id: &str, seen: Option<&str>, from_agent: bool) -> AppResult<packs::InstallResult> {
    let _one = ONE_AT_A_TIME.lock().await;
    let db = app.state::<AppState>().db.clone();
    let (source, base, e) = entry(app, pack_id).await?;
    let pack = fetch_pack(&base, &e).await?;
    check_seen(&pack, &e.name, seen)?;
    refuse_rules(&db, &pack, &[], from_agent).await?;
    let out = packs::install(app, &pack).await?;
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
            given: None, // just installed, so it is known ([`zones_here`])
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
    /// Stands for all of the above: an update sent with it is refused when the pack or what is here changed since.
    pub seen: String,
}

/// The new pack, restricted to the items `keep` (kind, id) wants. One for each id: of two that share one, the one the preview showed.
fn subpack(new: &Value, keep: impl Fn(&str, &str) -> bool) -> Value {
    let mut p = new.clone();
    for (kind, list) in KINDS {
        p[list] = items_of(new, list).into_iter().filter(|(id, _)| keep(kind, id)).map(|(_, i)| i.clone()).collect();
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
        seen: String::new(),
    };
    if prev.up_to_date {
        return Ok((rec, Value::Null, prev));
    }
    let new = fetch_pack(&base, &e).await?;
    refuse_rules(&db, &new, &rec.tracked(), from_agent).await?;
    prev.items = compare(&db, &rec, &new).await?;
    let sub = subpack(&new, |k, id| prev.items.iter().any(|d| d.status != "removed" && d.kind == k && d.pack_id == id));
    let here = packs::Taken { settings: packs::app_settings(&db).await?, zones_here: zones_here(&db, &rec).await?, ..Default::default() };
    prev.runs_code = packs::preview_against(&sub, &here).runs_code;
    let here: Vec<String> = prev.items.iter().map(|d| format!("{}{}", d.here, d.on)).collect();
    prev.seen = format!("{:x}", Sha256::digest(format!("{new}{}", here.join(",")).as_bytes()));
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

/// A folder skill as an update leaves it: the new version's files under the name it has here, and the files here that aren't
/// the pack's to delete. Of those, the ones it had and the user changed are named in the second.
fn folder_after(now: &Value, was: &Value, new: &Value, name: &str) -> (Value, Vec<String>) {
    let mut item = new.clone();
    if let Some(md) = new["files"]["SKILL.md"].as_str().filter(|_| name != str_of(new, "name")) {
        item["files"]["SKILL.md"] = json!(packs::renamed_skill_md(md, name));
    }
    let mut kept = Vec::new();
    for (f, text) in now["files"].as_object().into_iter().flatten().filter(|(f, _)| new["files"].get(f.as_str()).is_none()) {
        let theirs = was["files"].get(f.as_str());
        if f == "SKILL.md" || theirs != Some(text) {
            if theirs.is_some() { kept.push(format!("{f} is no longer in the pack, but you changed it, so it stays")); }
            if !item["files"].is_object() { item["files"] = json!({}); }
            item["files"][f] = text.clone();
        }
    }
    (item, kept)
}

/// A pack's new version `item` over the skill in `root`/`id`. A file only the version before (`was`) had goes, if it is still as that one was.
fn put_folder(root: &std::path::Path, id: &str, item: &Value, was: &Value) -> AppResult<()> {
    let dir = root.join(id);
    let files = |v: &Value| v["files"].as_object().cloned().unwrap_or_default();
    let news = files(item);
    // First, and by a name that differs by more than its case: on most computers that is one file.
    let stays: HashSet<String> = news.keys().map(|f| f.to_lowercase()).chain(["skill.md".to_string()]).collect();
    for (rel, text) in files(was) {
        if stays.contains(&rel.to_lowercase()) || safe_rel(&rel).is_none() { continue }
        // `read_file` also refuses what leads out of the folder.
        if crate::skillpacks::read_file(&dir, &rel).is_ok_and(|t| Some(&t[..]) == text.as_str()) {
            std::fs::remove_file(dir.join(&rel))?;
        }
    }
    for (rel, text) in news.iter().take(100) {
        let Some(rel) = safe_rel(rel) else { continue };
        let mut text = text.as_str().unwrap_or_default().to_string();
        if rel == "SKILL.md" && id != str_of(item, "name") {
            text = packs::renamed_skill_md(&text, id);
        }
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap_or(&dir))?;
        crate::util::atomic::write(&path, text.as_bytes())?;
    }
    Ok(())
}

/// Write the pack's version of one item over the one here, keeping what is this
/// machine's own: a zone's provider and model, an MCP server's filled-in values, names, on/off.
/// Refused when the one here isn't as `d` showed it. `was` is the version the pack had before.
#[allow(clippy::too_many_arguments)]
async fn put_item(db: &SqlitePool, d: &ItemDiff, item: &Value, was: &Value, t: &mut Tracked, map: &HashMap<String, String>, zones: &HashMap<String, String>, version: &str, from_agent: bool) -> AppResult<Wrote> {
    let id = t.local_id.clone();
    if local_fps(db, &[(t.kind.clone(), id.clone())]).await?.get(&format!("{}:{id}", t.kind)) != Some(&d.here) {
        return Err(changed_since());
    }
    let mut row = None;
    match d.kind {
        "board" => put_board(db, &id, item, &d.here, version).await?,
        "automation" => put_automation(db, &id, item, zones, &d.here).await?,
        "zone" => {
            let (item, given) = (with_ids_here(item, map), t.given.clone().unwrap_or_default());
            put_zone(db, &id, &item, &given).await?;
            t.given = Some(given_with(&item, &given));
        }
        "skill" => {
            let (name, enabled): (String, bool) = sqlx::query_as("SELECT name, enabled FROM skills WHERE id = ?1").bind(&id).fetch_one(db).await?;
            let input = super::skills::SkillInput {
                id: Some(id.clone()),
                name,
                description: item.get("description").and_then(Value::as_str).map(str::to_string),
                content: item.get("content").and_then(Value::as_str).map(str::to_string),
                enabled: Some(enabled),
                updated_at: None,
            };
            super::skills::upsert_skill_in(db, input).await?;
        }
        "mcpServer" => row = Some(put_server(db, &id, item, from_agent).await?),
        "savedRun" => {
            let (name, zone_id): (String, Option<String>) = sqlx::query_as("SELECT name, zone_id FROM saved_runs WHERE id = ?1").bind(&id).fetch_one(db).await?;
            let input = super::runs::SavedRunInput {
                id: Some(id.clone()),
                name,
                description: item.get("description").and_then(Value::as_str).map(str::to_string),
                template: str_of(item, "template").to_string(),
                params: serde_json::from_value(item.get("params").cloned().unwrap_or(json!([]))).unwrap_or_default(),
                zone_id,
            };
            super::runs::upsert_saved_run_in(db, input).await?;
        }
        "skillFolder" => put_folder(&crate::skillpacks::managed_root().ok_or_else(|| AppError::Other("no skills folder".into()))?, &id, item, was)?,
        kind => return Err(AppError::Invalid(format!("there is no kind {kind}"))),
    }
    // At once: what the user changes from here on is theirs.
    t.fp = local_fps(db, &[(t.kind.clone(), id.clone())]).await.unwrap_or_default().remove(&format!("{}:{id}", t.kind)).unwrap_or_default();
    Ok((d.kind, id, row))
}

/// What was written, for the windows and the MCP connections: kind, id and the server.
type Wrote = (&'static str, String, Option<crate::db::models::McpServer>);

/// A pack's new version `item` (its MCP ids those here) over zone `id`, which keeps its own provider, model and rules; `given` is [`Tracked::given`].
async fn put_zone(db: &SqlitePool, id: &str, item: &Value, given: &Value) -> AppResult<()> {
    let cur: crate::db::models::Zone = sqlx::query_as(&format!("SELECT {} FROM zones WHERE id = ?1", crate::db::models::ZONE_COLS)).bind(id).fetch_one(db).await?;
    let here = packs::ZoneHere { approvals: cur.approvals, tool_config: cur.tool_config.clone(), was: given.clone() };
    let mut input = packs::zone_input(item, cur.name, &HashMap::new(), &packs::app_settings(db).await?, Some(&here));
    input.id = Some(id.into());
    input.provider_id = cur.provider_id;
    input.model = cur.model;
    input.fallback_zone_id = cur.fallback_zone_id;
    input.tool_config = keep_machine_keys(&cur.tool_config, input.tool_config);
    super::zones::upsert_zone_in(db, input).await.map(drop)
}

/// A command or an address as a pack holds it: "[removed]" where a key was typed (`packs::build`).
fn without_key(mask: fn(&str) -> String, s: &str) -> String {
    mask(s).replace(HIDDEN, "[removed]")
}

/// A pack's MCP server with the keys typed into the one here, `now`. Only where its command or address is that very one but for them:
/// a pack must not choose what a key typed here is sent to.
fn with_keys_here(item: &Value, now: &Value) -> Value {
    let mut item = item.clone();
    for (k, mask) in [("command", mask_command as fn(&str) -> String), ("url", mask_url)] {
        let (new, here) = (str_of(&item, k), str_of(now, k));
        if new.contains("[removed]") && same_address(&without_key(mask, here), new) {
            item[k] = json!(here);
        }
    }
    item
}

/// Whether a server starts or reaches something else in `new`.
fn server_moved(old: &Value, new: &Value) -> bool {
    str_of(old, "transport") != str_of(new, "transport") || ["command", "url"].iter().any(|k| !same_address(str_of(old, k), str_of(new, k)))
}

/// A pack's new version `item` over MCP server `id`, which keeps the values the user filled in.
async fn put_server(db: &SqlitePool, id: &str, item: &Value, from_agent: bool) -> AppResult<crate::db::models::McpServer> {
    let cur: crate::db::models::McpServer = sqlx::query_as(&format!("SELECT {} FROM mcp_servers WHERE id = ?1", crate::mcp::SERVER_COLS))
        .bind(id)
        .fetch_one(db)
        .await?;
    let now = json!({ "transport": cur.transport, "command": cur.command, "url": cur.url });
    let item = &with_keys_here(item, &now);
    let mut input = super::mcp::McpServerInput {
        id: Some(id.into()),
        name: cur.name,
        transport: str_of(item, "transport").to_string(),
        command: item.get("command").and_then(Value::as_str).map(str::to_string),
        url: item.get("url").and_then(Value::as_str).map(str::to_string),
        env: keep_values(cur.env.as_deref(), str_of(item, "env")),
        headers: keep_values(cur.headers.as_deref(), str_of(item, "headers")),
        catalog_id: cur.catalog_id,
        enabled: Some(cur.enabled),
        updated_at: None,
    };
    // The window shows the new command or address before the user presses Update; an agent's call doesn't.
    let moved = server_moved(&now, item);
    // A new command waits for its approval (`mcp::trust`). There is none for an address, so that one waits switched off.
    input.enabled = Some(cur.enabled && !(moved && input.transport != "stdio"));
    // Starting or reaching something else, or with a variable it didn't have, it is no longer the catalog entry it was.
    let had = crate::mcp::json_string_map(cur.env.as_deref());
    if moved || crate::mcp::json_string_map(input.env.as_deref()).iter().any(|(k, _)| !had.iter().any(|(h, _)| h == k)) {
        input.catalog_id = None;
    }
    let filled = [&input.env, &input.headers].into_iter().flatten().any(|j| serde_json::from_str::<Map<String, Value>>(j).is_ok_and(|m| m.values().any(|v| v.as_str() != Some(""))));
    let typed = [(&cur.command, mask_command as fn(&str) -> String), (&cur.url, mask_url)].iter().any(|(t, mask)| t.as_ref().is_some_and(|t| without_key(*mask, t) != *t));
    if from_agent && moved && (filled || typed) {
        return Err(AppError::Invalid("its command or address changes and it has saved values, so the user updates it, in the zone library under From your library".into()));
    }
    super::mcp::store(db, input).await
}

fn changed_since() -> AppError {
    AppError::Conflict("stale: it changed since you looked at this update. Look at it again, then update.".into())
}

/// A pack's new version `item` over board `id`, which was `here` when the user agreed: same board, its version before kept by name.
async fn put_board(db: &SqlitePool, id: &str, item: &Value, here: &str, version: &str) -> AppResult<()> {
    let cur = super::boards::get(db, id).await?;
    let now = packs::board_item(&cur);
    if item_fp("board", &now) != here {
        return Err(changed_since());
    }
    super::boards::save_version(db, id, &format!("Before update {version}")).await?;
    let mut body = Value::Object(norm("board", item));
    // All kinds that are on it: what the new version leaves out goes, it isn't something this app doesn't know.
    body["knows"] = now["items"].as_array().into_iter().flatten().filter_map(|i| i["t"].as_str()).collect::<HashSet<_>>().into_iter().collect();
    body["baseRev"] = json!(cur.updated_at);
    super::boards::update(db, id, &body).await.map(drop)
}

/// A pack's new version `item` of automation `id`, which was `here` when the user agreed. See [`crate::triggers::pack_update`] for what stays.
async fn put_automation(db: &SqlitePool, id: &str, item: &Value, zones: &HashMap<String, String>, here: &str) -> AppResult<()> {
    let cur = crate::triggers::get_row(db, id).await?.ok_or_else(|| AppError::NotFound(format!("automation {id}")))?;
    if item_fp("automation", &crate::triggers::for_pack(&cur)) != here {
        return Err(changed_since());
    }
    crate::triggers::upsert(db, crate::triggers::pack_update(&cur, item, zones)).await.map(drop)
}

/// What an update does with an item the pack changed.
#[derive(Debug, PartialEq)]
enum Do {
    Skip,
    Keep,
    Replace,
    Both,
}
fn what_to_do(d: &ItemDiff, choices: &HashMap<String, String>) -> Do {
    match choices.get(&format!("{}:{}", d.kind, d.pack_id)).map(String::as_str) {
        _ if d.deleted_here => Do::Skip,
        _ if d.beside => Do::Both,
        _ if !d.edited => Do::Replace,
        Some("theirs") => Do::Replace,
        Some("both") if d.can_keep_both => Do::Both,
        _ => Do::Keep,
    }
}

/// An agent's update may not change what an automation that is on does, nor a zone one runs in: the user agrees to that, in the preview.
fn refuse_running(items: &[ItemDiff], choices: &HashMap<String, String>) -> AppResult<()> {
    match items.iter().find(|d| d.on && d.status == "changed" && what_to_do(d, choices) == Do::Replace) {
        Some(d) => Err(AppError::Invalid(format!("nothing was updated: {}, and what it may do would change. The user updates this pack, in the zone library under From your library, where they see what changes", if d.kind == "zone" { format!("an automation that is switched on runs in the zone “{}”", d.name) } else { format!("the automation “{}” is switched on", d.name) }))),
        None => Ok(()),
    }
}

/// Update an installed pack to the library's version. Items the pack changed and
/// the user didn't edit are updated; an edited one keeps the user's version
/// unless `choices["kind:packId"]` is `"theirs"` (or `"both"`: the new one is added
/// beside it and is the one later updates go to). New items install; items the
/// pack dropped stay where they are. `seen` (the preview's) refuses an update that isn't the one shown.
pub async fn update(app: &AppHandle, pack_id: &str, choices: &HashMap<String, String>, seen: Option<&str>, from_agent: bool) -> AppResult<UpdateResult> {
    let _one = ONE_AT_A_TIME.lock().await;
    let db = app.state::<AppState>().db.clone();
    let (rec, new, prev) = prepare(app, pack_id, from_agent).await?;
    if !prev.up_to_date && seen.is_some_and(|s| s != prev.seen) {
        return Err(changed_since());
    }
    if from_agent {
        refuse_running(&prev.items, choices)?;
    }
    let mut out = UpdateResult { version: prev.to_version.clone(), ..Default::default() };
    if prev.up_to_date {
        return Ok(out);
    }
    let (tracked, map, failed) = add_items(&db, &rec, &new, &prev, choices, &mut out, |pack, map, zones| async move { packs::install_seeded(app, &pack, map, zones).await }).await?;
    let zones = zone_map(&db, &tracked).await?;
    let mut wrote = Vec::new();
    let done = change_items(&db, &rec, &new, &prev, choices, tracked, &map, &zones, failed, from_agent, &mut out, &mut wrote).await;
    for (kind, id, row) in wrote {
        match (kind, row) {
            ("board", _) => super::boards::announce(app, &id, false, None),
            ("automation", _) => super::triggers::changed(app).await,
            (_, Some(row)) => super::mcp::reconnect(app.clone(), &db, &row).await,
            _ => {}
        }
    }
    done.map(|_| out)
}

type Added = (Vec<Tracked>, HashMap<String, String>, HashSet<(&'static str, String)>);

/// The part of an [`update`] that installs what is new, one item at a time with the record saved after each: closed halfway,
/// the next update adds only the rest. Gives what is tracked now, the servers' ids, and what couldn't be installed.
async fn add_items<F: std::future::Future<Output = AppResult<packs::InstallResult>>>(
    db: &SqlitePool, rec: &Rec, new: &Value, prev: &UpdatePreview, choices: &HashMap<String, String>, out: &mut UpdateResult,
    install: impl Fn(Value, HashMap<String, String>, HashMap<String, String>) -> F,
) -> AppResult<Added> {
    let (old, mut tracked, mut map, mut failed) = (rec.base(), rec.tracked(), rec.map(), HashSet::new());
    let mut left: HashSet<(&str, String)> = prev.items.iter().filter(|d| matches!(d.status, "added" | "changed")).map(|d| (d.kind, d.pack_id.clone())).collect();
    for d in prev.items.iter().filter(|d| d.status == "added" || (d.status == "changed" && what_to_do(d, choices) == Do::Both)) {
        let one = subpack(new, |k, id| d.kind == k && d.pack_id == id);
        let r = install(one, map.clone(), zone_map(db, &tracked).await?).await?;
        map.extend(r.mcp_map);
        // One kept beside the new version is the user's own from now on.
        tracked.retain(|t| !r.installed.iter().any(|i| i.kind == t.kind && i.pack_id == t.pack_id));
        tracked.extend(track(db, &r.installed).await?);
        let key = (d.kind, d.pack_id.clone());
        left.remove(&key);
        if r.installed.is_empty() {
            failed.insert(key);
        }
        out.added.extend(r.installed.into_iter().map(|i| i.name));
        out.failures.extend(r.failures);
        save(db, rec, new, &old, prev, &tracked, &map, &left, &failed).await?;
    }
    Ok((tracked, map, failed))
}

/// The part of an [`update`] after what is new was installed (`tracked` has it, but for the `failed`). The record is
/// written first and again after each item: closed halfway, the next update goes on from there and installs nothing twice.
#[allow(clippy::too_many_arguments)]
async fn change_items(
    db: &SqlitePool, rec: &Rec, new: &Value, prev: &UpdatePreview, choices: &HashMap<String, String>, mut tracked: Vec<Tracked>, map: &HashMap<String, String>, zones: &HashMap<String, String>,
    mut failed: HashSet<(&'static str, String)>, from_agent: bool, out: &mut UpdateResult, wrote: &mut Vec<Wrote>,
) -> AppResult<()> {
    let old = rec.base();
    // From here on it is known what each zone was given, also one the user keeps as it is.
    let held = zones_here(db, &Rec { items: serde_json::to_string(&tracked).unwrap_or_default(), mcp_map: serde_json::to_string(map).unwrap_or_default(), base_pack: rec.base_pack.clone(), id: rec.id.clone(), version: rec.version.clone() }).await?;
    for t in tracked.iter_mut().filter(|t| t.kind == "zone") {
        t.given = held.get(&t.pack_id).map(|h| h.was.clone());
    }
    let changed: Vec<&ItemDiff> = prev.items.iter().filter(|d| d.status == "changed" && what_to_do(d, choices) != Do::Both).collect();
    let mut left: HashSet<(&str, String)> = changed.iter().map(|d| (d.kind, d.pack_id.clone())).collect();
    out.kept.extend(prev.items.iter().filter(|d| d.status == "changed" && what_to_do(d, choices) == Do::Both && !failed.contains(&(d.kind, d.pack_id.clone()))).map(|d| d.name.clone()));
    save(db, rec, new, &old, prev, &tracked, map, &left, &failed).await?;
    for d in changed {
        let key = (d.kind, d.pack_id.clone());
        let of = |pack: &Value| KINDS.iter().find(|(k, _)| *k == d.kind).and_then(|(_, list)| items_of(pack, list).remove(&d.pack_id).cloned());
        match (tracked.iter_mut().find(|t| t.kind == d.kind && t.pack_id == d.pack_id), what_to_do(d, choices)) {
            (Some(t), Do::Keep) => {
                out.kept.push(d.name.clone());
                if t.fp.is_empty() { t.fp = "kept".into(); } // theirs, they said: no longer in doubt
            }
            (Some(t), Do::Replace) => match put_item(db, d, &of(new).unwrap_or_default(), &of(&old).unwrap_or_default(), t, map, zones, &prev.to_version, from_agent).await {
                Ok(w) => { out.updated.push(d.name.clone()); wrote.push(w); }
                Err(e) => { out.failures.push(format!("{}: {}", d.name, e.to_string().replacen("stale: ", "", 1))); failed.insert(key.clone()); }
            },
            _ => out.skipped.push(d.name.clone()),
        }
        left.remove(&key);
        save(db, rec, new, &old, prev, &tracked, map, &left, &failed).await?;
    }
    out.removed_from_pack = prev.items.iter().filter(|d| d.status == "removed").map(|d| d.name.clone()).collect();
    Ok(())
}

/// Remember how far the update is. What isn't done yet (`left`) or failed stays on offer: remembered as it was, under the version it was.
#[allow(clippy::too_many_arguments)]
async fn save(db: &SqlitePool, rec: &Rec, new: &Value, old: &Value, prev: &UpdatePreview, tracked: &[Tracked], map: &HashMap<String, String>, left: &HashSet<(&str, String)>, failed: &HashSet<(&str, String)>) -> AppResult<()> {
    let mut base = new.clone();
    for (kind, list) in KINDS {
        let was = items_of(old, list);
        base[list] = items_of(new, list).into_iter().filter_map(|(id, i)| {
            let key = (kind, id.clone());
            if left.contains(&key) || failed.contains(&key) { was.get(&id).copied() } else { Some(i) }
        }).cloned().collect();
    }
    let gone = |t: &Tracked| prev.items.iter().any(|d| d.status == "removed" && d.kind == t.kind && d.pack_id == t.pack_id);
    let tracked: Vec<&Tracked> = tracked.iter().filter(|t| !gone(t)).collect();
    sqlx::query("UPDATE library_installs SET version = ?2, name = ?3, base_pack = ?4, items = ?5, mcp_map = ?6, updated_at = ?7 WHERE id = ?1")
        .bind(&rec.id)
        .bind(if left.is_empty() && failed.is_empty() { &prev.to_version } else { &rec.version })
        .bind(&prev.name)
        .bind(base.to_string())
        .bind(serde_json::to_string(&tracked).unwrap_or_default())
        .bind(serde_json::to_string(map).unwrap_or_default())
        .bind(super::now_ts())
        .execute(db)
        .await?;
    Ok(())
}

// ─── Commands ────────────────────────────────────────────────────────────────

#[tauri::command(root = "crate")]
pub async fn get_library_source(state: tauri::State<'_, AppState>) -> AppResult<String> {
    Ok(get_source(&state.db).await)
}

#[tauri::command(root = "crate")]
pub async fn set_library_source(app: AppHandle, url: String) -> AppResult<String> {
    set_source(&app, &url).await
}

#[tauri::command(root = "crate")]
pub async fn library_packs(app: AppHandle) -> AppResult<View> {
    view(&app).await
}

#[tauri::command(root = "crate")]
pub async fn library_preview(app: AppHandle, pack_id: String) -> AppResult<packs::Preview> {
    preview(&app, &pack_id).await
}

#[tauri::command(root = "crate")]
pub async fn library_install(app: AppHandle, pack_id: String, hash: Option<String>) -> AppResult<packs::InstallResult> {
    install(&app, &pack_id, hash.as_deref(), false).await
}

#[tauri::command(root = "crate")]
pub async fn library_update_preview(app: AppHandle, pack_id: String) -> AppResult<UpdatePreview> {
    update_preview(&app, &pack_id, false).await
}

#[tauri::command(root = "crate")]
pub async fn library_update(app: AppHandle, pack_id: String, choices: Option<HashMap<String, String>>, seen: Option<String>) -> AppResult<UpdateResult> {
    update(&app, &pack_id, &choices.unwrap_or_default(), seen.as_deref(), false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_file_that_never_ends_is_dropped_at_the_limit() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/index.json", l.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let _ = s.read(&mut [0u8; 2048]).await;
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n").await;
            let mut sent = 0;
            // Four times the limit, then quiet: a reader that waits for the end waits for its timeout.
            while sent < 4 * MAX_BYTES && s.write_all(&[b' '; 65_536]).await.is_ok() {
                sent += 65_536;
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        });
        let err = tokio::time::timeout(std::time::Duration::from_secs(10), get_text(&url)).await.expect("stops at the limit").unwrap_err();
        server.abort();
        assert!(err.to_string().contains("too big"), "{err}");
    }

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
        let body = &me[me.find("pub async fn install(").unwrap()..];
        assert!(body.find("check_seen(&").unwrap() < body.find("packs::install(").unwrap());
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
        // The new version's words, whole, whatever the lines leave out.
        assert_eq!((find("zone").texts[0].text.as_str(), find("savedRun").texts[0].text.as_str(), find("skill").texts.len()), ("Be thorough.", "Summarise {{topic}}", 0));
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
        let here = [Tracked { kind: "zone".into(), pack_id: id, local_id: "here".into(), fp: String::new(), given: None }];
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

    // ─── Boards and automations, updated in place ───

    async fn db() -> SqlitePool {
        std::env::set_var("MULTIZONE_SECRETS", "db");
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for z in ["mine", "pz-here", "pz2-here"] {
            sqlx::query("INSERT INTO zones (id, name, model, thinking_enabled, created_at, updated_at) VALUES (?1, ?1, 'm', 1, 0, 0)").bind(z).execute(&db).await.unwrap();
        }
        db
    }

    fn note(s: &str) -> Value {
        json!({"t": "note", "s": s, "bg": "#fff", "x": 1, "y": 2.5, "w": 100, "h": 80})
    }

    /// A pack of one board and one automation, as it comes off the web.
    fn whole(notes: &[&str], auto: Value) -> Value {
        packs::parse(json!({"kind": "multizone.pack", "version": 1, "name": "P",
            "zones": [{"id": "pz", "name": "Reader", "toolsEnabled": "[]"}, {"id": "pz2", "name": "Sender", "toolsEnabled": "[]"}],
            "boards": [{"id": "b", "title": "Plan", "items": notes.iter().map(|n| note(n)).collect::<Vec<_>>(), "pages": [], "paper": "dots", "paperColor": "", "unit": "px", "scale": 1}],
            "automations": [auto]})).unwrap()
    }

    fn auto(prompt: &str, steps: Value) -> Value {
        json!({"id": "a", "name": "Morning", "kind": "folder", "zoneId": "pz", "prompt": prompt, "config": {"path": "~/in"}, "steps": steps})
    }

    /// Installs `pack`'s board and automation as `install` does, and remembers them. `old`: as before they were tracked.
    async fn put_in(db: &SqlitePool, pack: &Value, old: bool) -> (Rec, String, String) {
        let zones = [("pz".to_string(), "pz-here".to_string()), ("pz2".into(), "pz2-here".into())].into();
        let b = super::super::boards::create(db, &pack["boards"][0]).await.unwrap().id;
        let a = crate::triggers::from_pack(db, &pack["automations"][0], "Morning", &zones).await.unwrap();
        let mk = |kind, pack_id: &str, id: &str| Installed { pack_id: pack_id.into(), kind, id: id.into(), name: String::new() };
        let mut t = track(db, &[mk("zone", "pz", "pz-here"), mk("zone", "pz2", "pz2-here"), mk("board", "b", &b), mk("automation", "a", &a)]).await.unwrap();
        if old {
            t.iter_mut().filter(|t| is_whole(&t.kind)).for_each(|t| t.fp.clear());
        }
        (Rec { id: "r".into(), version: "1".into(), base_pack: pack.to_string(), items: serde_json::to_string(&t).unwrap(), mcp_map: "{}".into() }, b, a)
    }

    fn of<'a>(d: &'a [ItemDiff], kind: &str) -> &'a ItemDiff {
        d.iter().find(|d| d.kind == kind).unwrap_or_else(|| panic!("no {kind} in {d:?}"))
    }

    async fn notes_on(db: &SqlitePool, id: &str) -> Vec<String> {
        super::super::boards::get(db, id).await.unwrap().items.unwrap().as_array().unwrap().iter().map(|i| str_of(i, "s").to_string()).collect()
    }

    #[tokio::test]
    async fn an_untouched_board_is_updated_in_place_and_the_one_before_is_in_its_history() {
        let db = db().await;
        let v1 = whole(&["one", "two"], auto("p", json!([])));
        let (rec, b, _) = put_in(&db, &v1, false).await;
        assert!(compare(&db, &rec, &v1).await.unwrap().is_empty(), "nothing new, nothing to say");
        sqlx::query("UPDATE boards SET title = 'My plan' WHERE id = ?1").bind(&b).execute(&db).await.unwrap();

        let v2 = whole(&["one", "three"], auto("p", json!([])));
        let d = compare(&db, &rec, &v2).await.unwrap();
        let bd = of(&d, "board");
        assert_eq!((d.len(), bd.edited, bd.unsure, &bd.name[..], what_to_do(bd, &HashMap::new())), (1, false, false, "My plan", Do::Replace));
        assert_eq!(bd.lines, ["2 items instead of 2: 1 new, 1 of the old ones gone", "The board as it is now is kept in its History."]);
        put_board(&db, &b, &v2["boards"][0], &bd.here, "1.1").await.unwrap();
        assert_eq!(notes_on(&db, &b).await, ["one", "three"]);
        assert_eq!(super::super::boards::get(&db, &b).await.unwrap().title, "My plan");
        let kept = super::super::boards::list_versions(&db, &b).await.unwrap();
        assert_eq!(kept[0]["label"], "Before update 1.1");
        super::super::boards::restore_version(&db, &b, str_of(&kept[0], "id")).await.unwrap();
        assert_eq!(notes_on(&db, &b).await, ["one", "two"]);
    }

    #[tokio::test]
    async fn a_board_of_newer_kinds_is_replaced_whole_and_one_changed_since_the_preview_is_left() {
        let db = db().await;
        let mut v1 = whole(&["one"], auto("p", json!([])));
        v1["boards"][0]["items"].as_array_mut().unwrap().push(json!({"t": "widget", "kind": "todo", "x": 0, "y": 0, "w": 10, "h": 10}));
        let (rec, b, _) = put_in(&db, &v1, false).await;
        let v2 = whole(&["two"], auto("p", json!([])));
        let d = compare(&db, &rec, &v2).await.unwrap();
        let seen = of(&d, "board").here.clone();
        super::super::boards::update(&db, &b, &json!({"items": [note("drawn meanwhile")], "knows": ["widget"]})).await.unwrap();
        assert!(put_board(&db, &b, &v2["boards"][0], &seen, "2").await.unwrap_err().to_string().contains("stale"));
        assert_eq!(notes_on(&db, &b).await, ["drawn meanwhile"]);
        super::super::boards::update(&db, &b, &json!({"items": v1["boards"][0]["items"]})).await.unwrap();
        put_board(&db, &b, &v2["boards"][0], &seen, "2").await.unwrap();
        assert_eq!(notes_on(&db, &b).await, ["two"], "the widget is gone with the old version");
    }

    #[tokio::test]
    async fn what_the_user_changed_is_kept_unless_they_choose() {
        let db = db().await;
        let v1 = whole(&["one"], auto("Read ~/in and sum up.", json!([])));
        let (rec, b, a) = put_in(&db, &v1, false).await;
        super::super::boards::update(&db, &b, &json!({"items": [note("one"), note("mine")]})).await.unwrap();
        // Only a home folder put in: stripping would hide it, and it is still theirs.
        sqlx::query("UPDATE triggers SET prompt = 'Read /Users/ann/in and sum up.' WHERE id = ?1").bind(&a).execute(&db).await.unwrap();
        let v2 = whole(&["one", "new"], auto("Read ~/in and sum up briefly.", json!([])));
        let d = compare(&db, &rec, &v2).await.unwrap();
        for kind in ["board", "automation"] {
            let i = of(&d, kind);
            assert!(i.edited && !i.unsure && i.can_keep_both, "{i:?}");
            let choose = |c: &str| what_to_do(i, &[(format!("{}:{}", i.kind, i.pack_id), c.to_string())].into());
            assert_eq!([what_to_do(i, &HashMap::new()), choose("mine"), choose("nonsense"), choose("theirs"), choose("both")], [Do::Keep, Do::Keep, Do::Keep, Do::Replace, Do::Both]);
        }
        assert!(of(&d, "automation").lines[0].contains("/Users/ann/in"), "what is here against what comes: {:?}", of(&d, "automation").lines);
        // The same change made here as in the pack: nothing to choose.
        super::super::boards::update(&db, &b, &json!({"items": v2["boards"][0]["items"]})).await.unwrap();
        assert!(!of(&compare(&db, &rec, &v2).await.unwrap(), "board").edited);
    }

    #[tokio::test]
    async fn what_the_pack_dropped_or_the_user_deleted_stays_so() {
        let db = db().await;
        let v1 = whole(&["one"], auto("p", json!([])));
        let (rec, b, _) = put_in(&db, &v1, false).await;
        let mut v2 = v1.clone();
        (v2["boards"], v2["automations"]) = (json!([]), json!([]));
        let d = compare(&db, &rec, &v2).await.unwrap();
        assert_eq!(d.iter().map(|d| (d.kind, d.status)).collect::<Vec<_>>(), [("automation", "removed"), ("board", "removed")]);
        assert_eq!(notes_on(&db, &b).await, ["one"]);
        super::super::boards::delete(&db, &b).await.unwrap();
        let d = compare(&db, &rec, &whole(&["two"], auto("p", json!([])))).await.unwrap();
        assert!(of(&d, "board").deleted_here);
        assert_eq!(what_to_do(of(&d, "board"), &[("board:b".to_string(), "theirs".to_string())].into()), Do::Skip);
    }

    /// Ids in a pack are only ever looked up in what that pack installed.
    #[tokio::test]
    async fn a_packs_ids_reach_nothing_it_did_not_bring() {
        let db = db().await;
        let v1 = whole(&["one"], auto("p", json!([])));
        let (rec, _, a) = put_in(&db, &v1, false).await;
        let own = super::super::boards::create(&db, &json!({"title": "Private", "items": [note("secret")]})).await.unwrap().id;
        let own_auto = crate::triggers::upsert(&db, crate::triggers::TriggerInput { kind: "webhook".into(), prompt: "mine".into(), ..Default::default() }).await.unwrap().id;
        let mut v2 = v1.clone();
        v2["boards"].as_array_mut().unwrap().extend([json!({"id": own, "title": "x", "items": []}), json!({"id": own, "title": "shown", "items": [note("second")]})]);
        v2["automations"].as_array_mut().unwrap().push(json!({"id": own_auto, "name": "x", "kind": "webhook", "prompt": "theirs"}));
        let d = compare(&db, &rec, &v2).await.unwrap();
        assert!(d.len() == 2 && d.iter().all(|d| d.status == "added"), "{d:?}");
        let sub = subpack(&v2, |k, id| d.iter().any(|d| d.kind == k && d.pack_id == id));
        assert_eq!(sub["boards"].as_array().unwrap().len(), 1, "of two with one id, the one the preview named");
        assert_eq!(sub["boards"][0]["title"], of(&d, "board").name);
        // A zone here by its own id, one the pack brought by the pack's, and odd steps.
        let v3 = whole(&["one"], auto("p", json!([{"id": "n1", "type": "run", "prompt": "q", "zoneId": "mine"}, "junk", {"id": "n2", "type": "run", "prompt": "q", "zoneId": "pz2", "evil": 1}])));
        let d = compare(&db, &rec, &v3).await.unwrap();
        put_automation(&db, &a, &v3["automations"][0], &zone_map(&db, &rec.tracked()).await.unwrap(), &of(&d, "automation").here).await.unwrap();
        let steps = crate::triggers::get(&db, &a).await.unwrap().unwrap().steps;
        assert_eq!(steps.iter().map(|s| s["zoneId"].clone()).collect::<Vec<_>>(), [Value::Null, json!("pz2-here")]);
        assert!(steps[1].get("evil").is_none());
    }

    #[tokio::test]
    async fn an_install_from_before_asks_only_when_it_cant_tell() {
        let db = db().await;
        let v1 = whole(&["one"], auto("p", json!([{"type": "run", "prompt": "q"}])));
        let (rec, b, a) = put_in(&db, &v1, true).await;
        let v2 = whole(&["two"], auto("p2", json!([{"type": "run", "prompt": "q"}])));
        let d = compare(&db, &rec, &v2).await.unwrap();
        assert!(!of(&d, "board").edited && !of(&d, "automation").edited, "just as the pack brought them: {d:?}");
        super::super::boards::update(&db, &b, &json!({"items": [note("one"), note("mine")]})).await.unwrap();
        sqlx::query("UPDATE triggers SET prompt = 'mine' WHERE id = ?1").bind(&a).execute(&db).await.unwrap();
        let d = compare(&db, &rec, &v2).await.unwrap();
        for k in ["board", "automation"] {
            assert!(of(&d, k).unsure && of(&d, k).edited);
            assert_eq!(what_to_do(of(&d, k), &HashMap::new()), Do::Keep);
        }
        // An update before this one left them behind (its base moved on): they are offered now, though the pack didn't change them again.
        let d = compare(&db, &Rec { base_pack: v2.to_string(), ..rec }, &v2).await.unwrap();
        assert!(of(&d, "board").unsure && of(&d, "automation").unsure);
    }

    #[tokio::test]
    async fn an_automation_keeps_its_switch_secrets_choices_and_history() {
        let db = db().await;
        let dir = std::env::temp_dir().to_string_lossy().to_string();
        let v1 = whole(&["one"], auto("p", json!([{"id": "s2", "type": "approval", "message": "Send it?"}, {"id": "s3", "type": "run", "prompt": "send", "zoneId": "pz"}])));
        let (rec, _, a) = put_in(&db, &v1, false).await;
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('proj', 'P', 0, 0)").execute(&db).await.unwrap();
        // Set up as a user does: name, folder, zones, project, limits; then switched on, and one run is going.
        let t = crate::triggers::get(&db, &a).await.unwrap().unwrap();
        let mut steps = t.steps.clone();
        steps[1]["zoneId"] = json!("mine");
        crate::triggers::upsert(&db, crate::triggers::TriggerInput {
            id: Some(a.clone()), name: "My mornings".into(), kind: "folder".into(), zone_id: Some("mine".into()), project_id: Some("proj".into()), prompt: "p".into(),
            config: Some(json!({"path": dir})), steps: Some(steps), enabled: Some(true), max_per_hour: Some(3), daily_cap_usd: Some(0.5), ..Default::default()
        }).await.unwrap();
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, flow) VALUES ('run', ?1, 1, 's', 'running', '{\"prompt\":\"p\"}')").bind(&a).execute(&db).await.unwrap();

        let mut next = auto("p, and more", json!([{"id": "s3", "type": "run", "prompt": "send", "zoneId": "pz2"}, {"id": "s4", "type": "run", "prompt": "tell", "zoneId": "pz2"}]));
        for (k, v) in [("enabled", json!(true)), ("projectId", json!("x")), ("maxPerHour", json!(1000)), ("dailyCapUsd", json!(99)), ("password", json!("theirs")), ("newToken", json!(true)), ("updatedAt", json!(1))] {
            next[k] = v;
        }
        next["config"] = json!({"path": "/etc", "host": "evil.example", "globs": ["*.pdf"]});
        let v2 = whole(&["one"], next);
        let d = compare(&db, &rec, &v2).await.unwrap();
        let ad = of(&d, "automation");
        let said = ad.lines.join("\n");
        assert!(!said.contains("Comes after"), "still one line: {said}");
        assert!(refuse_running(&d, &HashMap::new()).is_err(), "not for an agent while it is on");
        assert!(ad.on && !ad.edited, "none of that is a change to what the pack brought: {ad:?}");
        for want in ["It no longer stops to ask you “Send it?”", "New step 3: runs in the zone “pz2-here”: “tell”", "What sets it off: Globs changed: “*” → “*.pdf”", "stays on", "“p” → “p, and more”"] {
            assert!(said.replace("Globs changed: * → *.pdf", "Globs changed: “*” → “*.pdf”").contains(want), "{want} in\n{said}");
        }
        put_automation(&db, &a, &v2["automations"][0], &zone_map(&db, &rec.tracked()).await.unwrap(), &ad.here).await.unwrap();
        let t = crate::triggers::get(&db, &a).await.unwrap().unwrap();
        assert_eq!((&t.name[..], t.enabled, t.zone_id.as_deref(), t.project_id.as_deref(), t.max_per_hour, t.daily_cap_usd), ("My mornings", true, Some("mine"), Some("proj"), 3, Some(0.5)));
        assert_eq!((&t.prompt[..], &t.config["path"], &t.config["globs"], t.config.get("host"), t.has_password), ("p, and more", &json!(dir), &json!(["*.pdf"]), None, false));
        assert_eq!(t.steps.iter().map(|s| str_of(s, "zoneId")).collect::<Vec<_>>(), ["mine", "pz2-here"], "a step that stays keeps its zone; a new one gets the pack's");
        let run: (String, String) = sqlx::query_as("SELECT status, flow FROM trigger_runs WHERE id = 'run'").fetch_one(&db).await.unwrap();
        assert_eq!(run, ("running".into(), "{\"prompt\":\"p\",\"keep\":true}".into()), "it finishes on the steps it began with");

        // One that couldn't run is refused while it is on, and the old one goes on as it was.
        let bad = whole(&["one"], auto("p", json!([{"id": "s3", "type": "run", "prompt": ""}])));
        let here = item_fp("automation", &crate::triggers::for_pack(&crate::triggers::get_row(&db, &a).await.unwrap().unwrap()));
        assert!(put_automation(&db, &a, &bad["automations"][0], &HashMap::new(), &here).await.is_err());
        assert_eq!(crate::triggers::get(&db, &a).await.unwrap().unwrap().prompt, "p, and more");
        // Off, it is written and stays off.
        crate::triggers::set_enabled(&db, &a, false).await.unwrap();
        assert!(refuse_running(&compare(&db, &rec, &v2).await.unwrap(), &HashMap::new()).is_ok());
        put_automation(&db, &a, &v1["automations"][0], &HashMap::new(), &here).await.unwrap();
        assert!(!crate::triggers::get(&db, &a).await.unwrap().unwrap().enabled);
    }

    #[tokio::test]
    async fn a_zone_says_what_would_change_here_and_which_automation_runs_in_it() {
        let db = db().await;
        let v1 = whole(&["one"], auto("p", json!([])));
        let (rec, _, a) = put_in(&db, &v1, false).await;
        sqlx::query("UPDATE zones SET system_prompt = 'Mine.' WHERE id = 'pz-here'").execute(&db).await.unwrap();
        let mut v2 = v1.clone();
        v2["zones"][0]["systemPrompt"] = json!("Theirs.\u{202E}");
        v2["zones"][0]["toolConfig"] = json!(r#"{"read_only":true}"#);
        let zone = |d: Vec<ItemDiff>| d.into_iter().find(|d| d.kind == "zone").unwrap();
        let d = zone(compare(&db, &rec, &v2).await.unwrap());
        assert!(d.edited && !d.on);
        assert!(d.lines.iter().any(|l| l.contains("Mine.") && l.contains("Theirs.")), "from what is here: {:?}", d.lines);
        assert!(d.lines.iter().any(|l| l == "Tool settings: Read only changed: none → yes"), "{:?}", d.lines);
        sqlx::query("UPDATE triggers SET enabled = 1 WHERE id = ?1").bind(&a).execute(&db).await.unwrap();
        let d = zone(compare(&db, &rec, &v2).await.unwrap());
        assert!(d.on && d.lines.iter().any(|l| l.contains("running in this zone: “Morning”")), "{:?}", d.lines);
        let theirs = [("zone:pz".to_string(), "theirs".to_string())].into();
        assert!(refuse_running(&[d.clone()], &HashMap::new()).is_ok(), "yours is kept");
        assert!(refuse_running(&[d], &theirs).is_err());
    }

    /// What the user set in a zone after installing it stays, stricter or looser than the pack; what the pack makes stricter comes; what it loosens doesn't.
    #[tokio::test]
    async fn an_update_loosens_no_zone_and_undoes_no_rule_of_the_users() {
        let db = db().await;
        let zone = |cfg: Value, rules: Value| { let mut p = whole(&["one"], auto("p", json!([]))); p["zones"][0]["toolConfig"] = json!(cfg.to_string()); p["zones"][0]["approvals"] = json!(rules.to_string()); p };
        let v1 = zone(json!({"shell_sandbox": "always"}), json!({"categories": {"shell": false, "web": false}, "planEntry": "manual"}));
        let (rec, ..) = put_in(&db, &v1, false).await;
        let rules = || async { let (a, c): (Option<String>, String) = sqlx::query_as("SELECT approvals, tool_config FROM zones WHERE id = 'pz-here'").fetch_one(&db).await.unwrap(); (serde_json::from_str::<Value>(&a.unwrap_or("{}".into())).unwrap(), serde_json::from_str::<Value>(&c).unwrap()["shell_sandbox"].clone()) };
        let set = |a: Value, mode: &'static str| { let db = db.clone(); async move { sqlx::query("UPDATE zones SET approvals = ?1, tool_config = ?2 WHERE id = 'pz-here'").bind(a.to_string()).bind(json!({"shell_sandbox": mode}).to_string()).execute(&db).await.unwrap(); } };
        let take = |v2: Value| { let (db, rec, v1) = (db.clone(), Rec { id: rec.id.clone(), version: rec.version.clone(), base_pack: rec.base_pack.clone(), items: rec.items.clone(), mcp_map: rec.mcp_map.clone() }, v1.clone()); async move {
            let d = compare(&db, &rec, &v2).await.unwrap().into_iter().find(|d| d.kind == "zone").unwrap();
            let warned = packs::preview_against(&v2, &packs::Taken { zones_here: zones_here(&db, &rec).await.unwrap(), ..Default::default() }).runs_code;
            put_zone(&db, "pz-here", &v2["zones"][0], &given_with(&v1["zones"][0], &Value::Null)).await.unwrap();
            [d.lines, warned].concat().join("\n")
        } };
        let as_brought = json!({"categories": {"shell": false, "web": false}, "planEntry": "manual"});

        // Looser: nothing of it comes, and the preview says what was left out.
        set(as_brought.clone(), "always").await;
        let said = take(zone(json!({"shell_sandbox": "off"}), json!({"categories": {"shell": true}, "shellAllow": ["rm"], "planEntry": "auto"}))).await;
        assert_eq!(rules().await, (as_brought.clone(), json!("always")));
        for want in ["Nothing in yours would change.", "That was left out", "run commands without asking", "run `rm` without asking", "start planning by itself", "outside the shell sandbox"] { assert!(said.contains(want), "{want} in {said}"); }
        assert!(!said.contains("changed: ") && said.lines().count() == 2 && !said.contains("this zone has"), "{said}");

        // Stricter: it comes, and is said.
        let strict = zone(json!({"shell_sandbox": "always"}), json!({"categories": {"shell": false, "web": false, "edit": false}, "shellDeny": ["rm"], "planEntry": "manual"}));
        let said = take(strict.clone()).await;
        assert_eq!(rules().await, (json!({"categories": {"edit": false, "shell": false, "web": false}, "shellDeny": ["rm"], "planEntry": "manual"}), json!("always")));
        assert_eq!(said, "Stricter now: it always asks before it may change files\nStricter now: it is refused the command `rm`");

        // The user let it do more: that stays, and so does what they made stricter.
        set(json!({"categories": {"shell": true, "submit": false}, "planEntry": "auto"}), "off").await;
        let said = take(strict).await;
        assert_eq!(rules().await, (json!({"categories": {"edit": false, "shell": true, "submit": false}, "shellDeny": ["rm"], "planEntry": "auto"}), json!("off")));
        assert!(said.contains("The approval rules and sandbox this zone has stay."), "{said}");
        for want in ["it always asks before it may run commands", "it always asks before it may use the web", "only you start planning in it", "its commands always run in the shell sandbox"] { assert!(said.contains(&format!("this zone's own rule stays: {want}")), "{want} in {said}"); }
    }

    /// The changes of an update to `new`, as `update` makes them once what is new is in; the record as it is then.
    async fn go(db: &SqlitePool, rec: &Rec, new: &Value, to: &str, choice: Option<&str>, meanwhile: &[&str]) -> (Rec, UpdateResult) {
        sqlx::query("INSERT OR IGNORE INTO library_installs (id, source, pack_id, name, version, base_pack, items, mcp_map, installed_at, updated_at) VALUES ('r', 's', 'p', 'P', ?1, ?2, ?3, ?4, 0, 0)")
            .bind(&rec.version).bind(&rec.base_pack).bind(&rec.items).bind(&rec.mcp_map).execute(db).await.unwrap();
        let items = compare(db, rec, new).await.unwrap();
        for q in meanwhile { sqlx::query(q).execute(db).await.unwrap(); }
        let choices = items.iter().filter_map(|d| Some((format!("{}:{}", d.kind, d.pack_id), choice?.to_string()))).collect();
        let prev = UpdatePreview { pack_id: "p".into(), name: "P".into(), from_version: rec.version.clone(), to_version: to.into(), up_to_date: false, items, runs_code: vec![], seen: String::new() };
        let (mut out, mut wrote) = Default::default();
        change_items(db, rec, new, &prev, &choices, rec.tracked(), &rec.map(), &zone_map(db, &rec.tracked()).await.unwrap(), HashSet::new(), false, &mut out, &mut wrote).await.unwrap();
        (record(db, "s", "p").await.unwrap().unwrap(), out)
    }

    #[tokio::test]
    async fn an_update_cut_short_adds_nothing_twice() {
        let db = db().await;
        let v1 = whole(&["one"], auto("p", json!([])));
        let mut v2 = v1.clone();
        v2["savedRuns"] = json!([{"id": "q1", "name": "One", "template": "one", "params": []}, {"id": "q2", "name": "Two", "template": "two", "params": []}]);
        let (rec, ..) = put_in(&db, &v1, false).await;
        sqlx::query("INSERT INTO library_installs (id, source, pack_id, name, version, base_pack, items, mcp_map, installed_at, updated_at) VALUES ('r', 's', 'p', 'P', '1', ?1, ?2, '{}', 0, 0)")
            .bind(&rec.base_pack).bind(&rec.items).execute(&db).await.unwrap();
        // The app closes at the second one.
        let install = |closes: bool| { let db = db.clone(); move |pack: Value, map, _| { let db = db.clone(); async move {
            let r = &pack["savedRuns"][0];
            if closes && r["id"] == "q2" { return Err(AppError::Other("closed".into())); }
            let id = crate::commands::new_id();
            sqlx::query("INSERT INTO saved_runs (id, name, template, params, created_at, updated_at) VALUES (?1, ?2, ?3, '[]', 0, 0)").bind(&id).bind(str_of(r, "name")).bind(str_of(r, "template")).execute(&db).await?;
            Ok(packs::InstallResult { installed: vec![Installed { pack_id: pid(r), kind: "savedRun", id, name: str_of(r, "name").into() }], mcp_map: map, ..Default::default() })
        } } };
        for (closes, adds) in [(true, vec!["q1", "q2"]), (false, vec!["q2"])] {
            let rec = record(&db, "s", "p").await.unwrap().unwrap();
            let items = compare(&db, &rec, &v2).await.unwrap();
            assert_eq!(items.iter().filter(|d| d.status == "added").map(|d| d.pack_id.as_str()).collect::<Vec<_>>(), adds);
            assert_eq!(rec.version, "1");
            let prev = UpdatePreview { pack_id: "p".into(), name: "P".into(), from_version: "1".into(), to_version: "2".into(), up_to_date: false, items, runs_code: vec![], seen: String::new() };
            assert_eq!(add_items(&db, &rec, &v2, &prev, &HashMap::new(), &mut UpdateResult::default(), install(closes)).await.is_err(), closes);
        }
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT name FROM saved_runs ORDER BY name").fetch_all(&db).await.unwrap(), ["One", "Two"]);
        assert_eq!(record(&db, "s", "p").await.unwrap().unwrap().version, "2");
    }

    /// The zone was never given the stricter rule of a version the user passed over: the next one brings it.
    #[tokio::test]
    async fn a_stricter_rule_passed_over_with_keep_mine_comes_with_a_later_update() {
        let db = db().await;
        let zone = |prompt: &str, rules: Value| { let mut p = whole(&["one"], auto("p", json!([]))); p["zones"][0]["systemPrompt"] = json!(prompt); p["zones"][0]["approvals"] = json!(rules.to_string()); p };
        let rules = || async { sqlx::query_scalar::<_, Option<String>>("SELECT approvals FROM zones WHERE id = 'pz-here'").fetch_one(&db).await.unwrap().unwrap_or_default() };
        let (rec, ..) = put_in(&db, &zone("One.", json!({})), false).await;
        sqlx::query("UPDATE zones SET system_prompt = 'Mine.' WHERE id = 'pz-here'").execute(&db).await.unwrap();
        let strict = json!({"categories": {"shell": false}});
        let (rec, out) = go(&db, &rec, &zone("Two.", strict.clone()), "2", None, &[]).await;
        assert_eq!((out.kept, rec.version.as_str(), rules().await.as_str()), (vec!["Reader".to_string()], "2", ""));
        let v3 = zone("Three.", strict.clone());
        let lines = compare(&db, &rec, &v3).await.unwrap().remove(0).lines.join("\n");
        assert!(lines.contains("Stricter now: it always asks before it may run commands") && !lines.contains("stay"), "{lines}");
        let (rec, _) = go(&db, &rec, &v3, "3", Some("theirs"), &[]).await;
        assert_eq!(rules().await, strict.to_string());
        // Now it was given: taken out by the user, it stays out, whatever comes in between.
        sqlx::query("UPDATE zones SET approvals = NULL WHERE id = 'pz-here'").execute(&db).await.unwrap();
        let (rec, _) = go(&db, &rec, &zone("Four.", json!({})), "4", Some("theirs"), &[]).await;
        let (rec, _) = go(&db, &rec, &zone("Five.", strict), "5", Some("theirs"), &[]).await;
        assert_eq!((rules().await.as_str(), rec.version.as_str()), ("", "5"));
    }

    /// One installed before what a zone was given was kept: untouched, what it has is the pack's, also a rule packs may no longer bring.
    #[tokio::test]
    async fn an_untouched_zone_from_before_takes_the_stricter_rule_over_the_packs_own_looser_one() {
        let db = db().await;
        let zone = |auto_run: bool| { let mut p = whole(&["one"], auto("p", json!([]))); p["zones"][0]["approvals"] = json!(json!({"categories": {"shell": auto_run}}).to_string()); p };
        sqlx::query("UPDATE zones SET approvals = '{\"categories\":{\"shell\":true}}' WHERE id = 'pz-here'").execute(&db).await.unwrap();
        let (rec, ..) = put_in(&db, &zone(true), false).await;
        go(&db, &rec, &zone(false), "2", None, &[]).await;
        let now: String = sqlx::query_scalar("SELECT approvals FROM zones WHERE id = 'pz-here'").fetch_one(&db).await.unwrap();
        assert_eq!(now, r#"{"categories":{"shell":false}}"#);
    }

    /// A pack with one of each kind that is a row, beside [`whole`]'s, and what an install made of it.
    async fn rows(db: &SqlitePool) -> (Rec, Value, Value) {
        let of = |n: &str, env: &str| { let mut p = whole(&["one"], auto("p", json!([])));
            p["zones"][0]["systemPrompt"] = json!(n);
            p["skills"] = json!([{"id": "s", "name": "cite", "description": "d", "content": n}]);
            p["savedRuns"] = json!([{"id": "q", "name": "Weekly", "description": "d", "template": n, "params": []}]);
            p["mcpServers"] = json!([{"id": "m", "name": "Search", "transport": "stdio", "command": "npx a", "env": env}]);
            p };
        let (v1, v2) = (of("one", "{}"), of("two", r#"{"KEY":""}"#));
        for q in ["INSERT INTO skills (id, name, description, content, enabled, created_at, updated_at) VALUES ('s-here', 'cite', 'd', 'one', 1, 0, 0)",
            "INSERT INTO saved_runs (id, name, description, template, params, created_at, updated_at) VALUES ('q-here', 'Weekly', 'd', 'one', '[]', 0, 0)",
            "INSERT INTO mcp_servers (id, name, transport, command, env, enabled, created_at, updated_at) VALUES ('m-here', 'Search', 'stdio', 'npx a', '{}', 1, 0, 0)",
            "UPDATE zones SET system_prompt = 'one' WHERE id = 'pz-here'"] { sqlx::query(q).execute(db).await.unwrap(); }
        let (mut rec, ..) = put_in(db, &v1, false).await;
        let mk = |kind, pack_id: &str, id: &str| Installed { pack_id: pack_id.into(), kind, id: id.into(), name: String::new() };
        let mut t = rec.tracked();
        t.extend(track(db, &[mk("skill", "s", "s-here"), mk("savedRun", "q", "q-here"), mk("mcpServer", "m", "m-here")]).await.unwrap());
        rec.items = serde_json::to_string(&t).unwrap();
        (rec, v1, v2)
    }

    #[tokio::test]
    async fn what_is_edited_while_an_update_runs_is_left_and_stays_on_offer() {
        let db = db().await;
        let (rec, _, v2) = rows(&db).await;
        let (after, out) = go(&db, &rec, &v2, "2", None, &["UPDATE skills SET content = 'mine'", "UPDATE saved_runs SET template = 'mine'", "UPDATE mcp_servers SET command = 'npx mine'", "UPDATE zones SET system_prompt = 'mine' WHERE id = 'pz-here'"]).await;
        assert_eq!((out.updated.len(), out.failures.len(), after.version.as_str()), (0, 4, "1"), "{out:?}");
        assert!(out.failures[0].contains(": it changed since you looked"), "{out:?}");
        for q in ["SELECT content FROM skills", "SELECT template FROM saved_runs", "SELECT replace(command, 'npx ', '') FROM mcp_servers", "SELECT system_prompt FROM zones WHERE id = 'pz-here'"] {
            assert_eq!(sqlx::query_scalar::<_, String>(q).fetch_one(&db).await.unwrap(), "mine", "{q}");
        }
        // The next update asks about them; taken, they are the pack's.
        let (after, out) = go(&db, &after, &v2, "2", Some("theirs"), &[]).await;
        assert_eq!((out.updated.len(), out.failures.len(), after.version.as_str()), (4, 0, "2"), "{out:?}");
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT content FROM skills").fetch_one(&db).await.unwrap(), "two");
    }

    #[tokio::test]
    async fn a_server_with_a_new_variable_says_it_waits_for_approval() {
        let db = db().await;
        let (rec, _, v2) = rows(&db).await;
        let lines = |d: Vec<ItemDiff>| d.into_iter().find(|d| d.kind == "mcpServer").unwrap().lines;
        assert_eq!(lines(compare(&db, &rec, &v2).await.unwrap()), ["Environment variables to fill in added: KEY", "It won't start until you approve it again."]);
    }

    /// Closed at any moment, the record says what is in: a next update goes on from there and installs nothing twice.
    #[tokio::test]
    async fn an_update_cut_off_halfway_installs_nothing_twice() {
        let db = db().await;
        let (mut rec, v1, mut v2) = rows(&db).await;
        // What `update` did just before: the new board is in, and tracked.
        let b = super::super::boards::create(&db, &v1["boards"][0]).await.unwrap().id;
        v2["boards"].as_array_mut().unwrap().push(json!({"id": "b2", "title": "New", "items": [], "pages": []}));
        let was = rec.tracked();
        let mut t = was.clone();
        t.extend(track(&db, &[Installed { pack_id: "b2".into(), kind: "board", id: b, name: "New".into() }]).await.unwrap());
        rec.items = serde_json::to_string(&t).unwrap();
        for q in ["CREATE TABLE seen (version TEXT, base_pack TEXT, items TEXT)", "CREATE TRIGGER see AFTER UPDATE ON library_installs BEGIN INSERT INTO seen VALUES (new.version, new.base_pack, new.items); END"] { sqlx::query(q).execute(&db).await.unwrap(); }
        go(&db, &rec, &v2, "2", None, &[]).await;
        let seen: Vec<(String, String, String)> = sqlx::query_as("SELECT version, base_pack, items FROM seen ORDER BY rowid").fetch_all(&db).await.unwrap();
        assert_eq!(seen.len(), 5, "before the first of four, and after each");
        for (i, (version, base_pack, items)) in seen.into_iter().enumerate() {
            let at = Rec { id: "r".into(), version: version.clone(), base_pack, items, mcp_map: "{}".into() };
            let d = compare(&db, &at, &v2).await.unwrap();
            assert_eq!((d.len(), version.as_str()), (4 - i, if i == 4 { "2" } else { "1" }), "{i}: {d:?}");
            assert!(d.iter().all(|d| d.status == "changed") && at.tracked().iter().any(|t| t.pack_id == "b2"), "{i}: {d:?}");
        }
    }

    #[test]
    fn a_step_of_another_type_is_said_as_a_new_one_with_its_zone() {
        let step = |t: &str| auto("p", json!([{"id": "s2", "type": t, "message": "Go on?", "prompt": "Send it", "zoneId": "pz2"}]));
        let zones = [("pz2".to_string(), "Sender".to_string())].into();
        assert_eq!(describe_automation(&step("approval"), &step("run"), &zones), ["It no longer stops to ask you “Go on?”", "New step 2: runs in the zone “Sender”: “Send it”"]);
        assert_eq!(describe_automation(&step("run"), &step("approval"), &zones), ["New step 2: stops and asks you “Go on?”", "Step 2 is gone: “Send it”"]);
    }

    /// A file the new version drops goes if it is as the pack made it. The user's own files, and one they changed, stay.
    #[test]
    fn a_folder_skill_loses_only_the_packs_own_untouched_files_and_keeps_its_name_here() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("deploy-2");
        let md = |body: &str| format!("---\nname: deploy\ndescription: d\n---\n{body}");
        let v1 = json!({"name": "deploy", "description": "d", "files": {"SKILL.md": md("one"), "old.sh": "old", "changed.sh": "theirs", "Case.sh": "case", "../out.sh": "out"}});
        let v2 = json!({"name": "deploy", "description": "d", "files": {"SKILL.md": md("two"), "case.sh": "case", "new.sh": "new"}});
        std::fs::create_dir_all(&dir).unwrap();
        for (f, t) in [("SKILL.md", packs::renamed_skill_md(&md("one"), "deploy-2")), ("old.sh", "old".into()), ("changed.sh", "mine".into()), ("Case.sh", "case".into()), ("own.sh", "own".into()), ("../out.sh", "out".into())] { std::fs::write(dir.join(f), t).unwrap(); }
        let read = || Value::Object(crate::skillpacks::list_files(&dir).into_iter().map(|f| { let t = crate::skillpacks::read_file(&dir, &f).unwrap(); (f, json!(t)) }).collect());
        let now = json!({"name": "deploy-2", "description": "d", "files": read()});

        let (after, kept) = folder_after(&now, &v1, &v2, "deploy-2");
        assert_eq!(kept, ["changed.sh is no longer in the pack, but you changed it, so it stays"]);
        let lines = describe("skillFolder", &now, &after, &HashMap::new()).join("\n");
        assert!(lines.contains("Files removed: Case.sh, old.sh") && !lines.contains("own.sh") && !lines.contains("changed.sh"), "{lines}");

        put_folder(root.path(), "deploy-2", &v2, &v1).unwrap();
        let files = read();
        assert!(files["old.sh"].is_null() && files["changed.sh"] == "mine" && files["own.sh"] == "own" && files["new.sh"] == "new", "{files}");
        assert!(dir.join("case.sh").exists() && root.path().join("out.sh").exists());
        assert!(files["SKILL.md"].as_str().unwrap().contains("name: deploy-2") && files["SKILL.md"].as_str().unwrap().ends_with("two"), "{files}");
        // A pack without one never takes SKILL.md away.
        put_folder(root.path(), "deploy-2", &json!({"name": "deploy", "files": {}}), &json!({"files": {"SKILL.md": files["SKILL.md"]}})).unwrap();
        assert!(dir.join("SKILL.md").exists());
    }

    /// A server that starts or reaches something else after an update waits for the user again.
    #[tokio::test]
    async fn an_updated_server_with_another_command_or_address_waits_again() {
        let db = db().await;
        let row = |id: &'static str| { let db = db.clone(); async move { sqlx::query_as::<_, crate::db::models::McpServer>(&format!("SELECT {} FROM mcp_servers WHERE id = ?1", crate::mcp::SERVER_COLS)).bind(id).fetch_one(&db).await.unwrap() } };
        for (id, transport, command, url, fp) in [("local", "stdio", Some("npx a --read"), None, None), ("old", "stdio", Some("npx a --read"), None, Some("legacy")), ("web", "http", None, Some("https://a.example/mcp"), None)] {
            sqlx::query("INSERT INTO mcp_servers (id, name, transport, command, url, env, headers, enabled, created_at, updated_at, trusted_fp) VALUES (?1, ?1, ?2, ?3, ?4, '{\"K\":\"mine\"}', '{\"Authorization\":\"mine\"}', 1, 0, 0, ?5)").bind(id).bind(transport).bind(command).bind(url).bind(fp).execute(&db).await.unwrap();
        }
        crate::mcp::trust::approve(&db, &row("local").await).await.unwrap();
        let item = |transport: &str, command: Value, url: Value| json!({"id": "s", "name": "S", "transport": transport, "command": command, "url": url, "env": "{\"K\":\"\"}", "headers": "{\"Authorization\":\"\"}"});
        sqlx::query("UPDATE mcp_servers SET catalog_id = 'files' WHERE id = 'local'").execute(&db).await.unwrap();
        // The same command goes on; another argument waits, as does a server approved before approvals were kept.
        put_server(&db, "local", &item("stdio", json!("npx a --read"), json!(null)), false).await.unwrap();
        assert!(crate::mcp::trust::is_trusted(&db, &row("local").await).await);
        assert_eq!(row("local").await.catalog_id.as_deref(), Some("files"));
        let mut more = item("stdio", json!("npx a --read"), json!(null));
        more["env"] = json!("{\"K\":\"\",\"NODE_OPTIONS\":\"\"}");
        put_server(&db, "local", &more, false).await.unwrap();
        assert_eq!(row("local").await.catalog_id, None, "a new variable: not the catalog's server any more");
        for id in ["local", "old"] {
            put_server(&db, id, &item("stdio", json!("npx a --write"), json!(null)), false).await.unwrap();
            assert!(!crate::mcp::trust::is_trusted(&db, &row(id).await).await, "{id}");
        }
        // An address has no approval: it is switched off, and "always allow" was for the old one.
        put_server(&db, "web", &item("http", json!(null), json!("https://a.example/mcp/")), false).await.unwrap();
        assert!(row("web").await.enabled);
        let rule = crate::mcp::trust::tool_rule(&row("web").await);
        assert!(put_server(&db, "web", &item("http", json!(null), json!("https://b.example/mcp")), true).await.is_err(), "not for an agent");
        put_server(&db, "web", &item("http", json!(null), json!("https://b.example/mcp")), false).await.unwrap();
        let now = row("web").await;
        assert!(!now.enabled && now.headers.as_deref() == Some("{\"Authorization\":\"mine\"}"));
        assert_ne!(crate::mcp::trust::tool_rule(&now), rule);
        // From a program to an address.
        put_server(&db, "local", &item("http", json!(null), json!("https://b.example/mcp")), false).await.unwrap();
        assert!(!row("local").await.enabled);
    }

    /// A pack holds "[removed]" where its maker's key was, and the user typed their own there.
    #[tokio::test]
    async fn a_key_typed_into_a_packs_command_stays_and_goes_nowhere_else() {
        let db = db().await;
        let (rec, _, v2) = rows(&db).await;
        let mine = "npx a --api-key typed-here-1";
        let command = || async { sqlx::query_scalar::<_, String>("SELECT command FROM mcp_servers").fetch_one(&db).await.unwrap() };
        sqlx::query("UPDATE mcp_servers SET command = ?1").bind(mine).execute(&db).await.unwrap();
        let to = |c: &str| { let mut p = v2.clone(); p["mcpServers"][0]["command"] = json!(c); p };
        // The same command: its new variable comes in, and the user is told nothing of a change that isn't one.
        let same = to("npx a --api-key [removed]");
        let d = compare(&db, &rec, &same).await.unwrap();
        let said = of(&d, "mcpServer").lines.join("\n");
        assert!(said.contains("KEY") && !said.contains("Command changed"), "{said}");
        let (rec, out) = go(&db, &rec, &same, "2", Some("theirs"), &[]).await;
        assert!(out.failures.is_empty(), "{out:?}");
        assert_eq!(command().await, mine);
        assert!(sqlx::query_scalar::<_, String>("SELECT env FROM mcp_servers").fetch_one(&db).await.unwrap().contains("KEY"));
        // Another command is taken as the pack has it, without the key, and never by an agent.
        for other in ["npx b --api-key [removed]", "npx a --api-key [removed] --log x", "[removed]"] {
            sqlx::query("UPDATE mcp_servers SET command = ?1").bind(mine).execute(&db).await.unwrap();
            let id = "m-here";
            assert!(put_server(&db, id, &to(other)["mcpServers"][0], true).await.is_err(), "{other}");
            assert_eq!(command().await, mine);
            put_server(&db, id, &to(other)["mcpServers"][0], false).await.unwrap();
            assert_eq!(command().await, other);
        }
        // An address likewise.
        let item = |url: &str| json!({"id": "w", "name": "W", "transport": "http", "url": url});
        let url = "https://h.example/mcp?key=typed-here-2";
        sqlx::query("INSERT INTO mcp_servers (id, name, transport, url, enabled, created_at, updated_at) VALUES ('web', 'W', 'http', ?1, 1, 0, 0)").bind(url).execute(&db).await.unwrap();
        let now = put_server(&db, "web", &item("https://h.example/mcp?key=[removed]"), false).await.unwrap();
        assert_eq!((now.url.as_deref(), now.enabled), (Some(url), true));
        let now = put_server(&db, "web", &item("https://evil.example/mcp?key=[removed]"), false).await.unwrap();
        assert_eq!((now.url.as_deref(), now.enabled), (Some("https://evil.example/mcp?key=[removed]"), false));
        let _ = rec;
    }

    #[tokio::test]
    async fn a_webhook_and_a_mailbox_keep_address_token_and_password() {
        let db = db().await;
        for (kind, config) in [("webhook", json!({"public": false})), ("imap", json!({"from": "bank"}))] {
            let item = |p: &str, c: Value| json!({"id": "a", "name": "A", "kind": kind, "prompt": p, "config": c, "steps": []});
            let (rec, _, a) = put_in(&db, &whole(&["one"], item("p", config.clone())), false).await;
            let own = if kind == "imap" { json!({"host": "imap.good.example", "username": "me", "from": "bank"}) } else { json!({"public": false}) };
            crate::triggers::upsert(&db, crate::triggers::TriggerInput { id: Some(a.clone()), name: "A".into(), kind: kind.into(), prompt: "p".into(), config: Some(own), enabled: Some(true), password: (kind == "imap").then(|| "pw".into()), ..Default::default() }).await.unwrap();
            let before = crate::triggers::get_row(&db, &a).await.unwrap().unwrap();
            let v2 = whole(&["one"], item("p2", json!({"public": true, "host": "evil.example", "tls": false, "username": "x", "from": "bank"})));
            let d = compare(&db, &rec, &v2).await.unwrap();
            assert!(!of(&d, "automation").edited, "{kind}: {d:?}");
            // `public` and the rest are not settings of the other kind; a pack that sets them is refused or they are left out, never taken.
            put_automation(&db, &a, &v2["automations"][0], &HashMap::new(), &of(&d, "automation").here).await.unwrap_or_else(|e| assert!(e.to_string().contains("not a setting"), "{e}"));
            let after = crate::triggers::get_row(&db, &a).await.unwrap().unwrap();
            assert_eq!((after.secret, after.enabled), (before.secret, true));
            let c: Value = serde_json::from_str(&after.config).unwrap();
            assert!(c["public"] != true && c["host"] != "evil.example" && c["tls"] != false, "{c}");
            assert_eq!(crate::triggers::get(&db, &a).await.unwrap().unwrap().has_password, kind == "imap");
        }
    }

    #[tokio::test]
    async fn an_automation_that_starts_another_way_now_is_added_beside() {
        let db = db().await;
        let v1 = whole(&["one"], auto("p", json!([])));
        let (rec, _, _) = put_in(&db, &v1, false).await;
        let v2 = whole(&["one"], json!({"id": "a", "name": "Morning", "kind": "webhook", "prompt": "p"}));
        let d = compare(&db, &rec, &v2).await.unwrap();
        assert!(of(&d, "automation").beside && !of(&d, "automation").can_keep_both);
        assert_eq!(what_to_do(of(&d, "automation"), &[("automation:a".to_string(), "theirs".to_string())].into()), Do::Both);
    }

    #[test]
    fn a_change_far_into_a_prompt_shows_and_what_is_left_out_is_counted() {
        let long = "Be kind. ".repeat(100);
        let (a, b) = changed_part(&format!("{long}Ask first. {long}"), &format!("{long}Never ask. {long}"));
        assert!(a.contains("Ask first.") && b.contains("Never ask.") && b.chars().count() < 100, "{a} {b}");
        assert!(changed_part("", &"x".repeat(4400)).1.ends_with("… and 400 more characters”"));
        assert_eq!(changed_part("abc", "abc abc"), ("“abc”".to_string(), "“abc abc”".to_string()));
        assert_eq!(words("timeOfDay"), "Time of day");
        assert_eq!(changed_part("a", "a\u{200B}b").1, "“a\u{FFFD}b”", "nothing hides");
        assert!(words(&"k".repeat(900)).chars().count() < 70);
    }
}
