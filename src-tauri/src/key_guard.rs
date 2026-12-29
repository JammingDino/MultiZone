//! Keeps an agent's own tools out of places with saved keys ([`secret_places`]) and holds a run nobody watches to the
//! folders it was given, unless the user said so (docs/SANDBOX.md).
//!
//! One question, [`needs`], asked about every tool call twice. The turn loop asks it, to put the call to the user on an
//! approval card, or to refuse it where commands are sandboxed or nobody is there ([`alone`]). `tools::dispatch` asks it again and runs
//! nothing that still needs a yes. The user's yes is for that one call ([`approve`]); `sandboxReadAllow` is the standing one.

use crate::approvals::{call_paths, category_for, Category};
use crate::own_data::{id, real, Id};
use crate::secret_places::{self, entries, is_public, links, short};
use crate::tools::{app_control, filesystem};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The real paths the user said yes to for this one call, as they were when the card was made. In the call's own copy of the zone config; the turn's never has one.
pub const APPROVED_KEY: &str = "saved_keys_approved";
/// Whether nobody is at this run (scheduled, compete, a goal, or a sub-agent of one), written each turn beside the sandbox's decision.
pub const NOBODY_KEY: &str = "run_unattended";

/// Something a call would open or reach that only the user can say yes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Need {
    /// A file (or folder) in a place with saved keys, and what to allow in Settings: the key itself in `~/.ssh`, else the whole place.
    /// `twin`: it is outside the place, a second name (a hard link) of this file in it.
    Key { path: PathBuf, to: PathBuf, twin: Option<PathBuf>, allow: String, write: bool },
    /// A folder agents would reach from then on, and whether places with saved keys are in it.
    Folder { path: PathBuf, to: PathBuf, keys: bool },
}

impl Need {
    fn path(&self) -> &Path {
        match self {
            Need::Key { path, .. } | Need::Folder { path, .. } => path,
        }
    }

    /// Where it really was when it was found. The card names this and the yes is for this, whatever the name leads to by then.
    fn to(&self) -> &Path {
        match self {
            Need::Key { to, .. } | Need::Folder { to, .. } => to,
        }
    }
}

struct Place {
    name: PathBuf,
    real: PathBuf,
    id: Option<Id>,
    /// Links straight inside it, with where each leads.
    links: Vec<(PathBuf, PathBuf)>,
}

/// The places as they are on disk now, and what the user has allowed. Take one for a whole call.
pub struct Guard {
    home: PathBuf,
    places: Vec<Place>,
    allow: Vec<PathBuf>,
    /// Every file straight in a place, by what it is on disk, with its place. Looked up for the first file with a second name.
    files: OnceLock<Vec<(Id, PathBuf, usize)>>,
}

/// Is this entry of a place a secret, by its name there?
fn secret(p: &Place, entry: &Path) -> bool {
    !entry.strip_prefix(&p.name).is_ok_and(|n| is_public(&p.name, &n.to_string_lossy()))
}

fn listed(v: Option<&Value>) -> Vec<PathBuf> {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect()
}

impl Guard {
    pub fn new(zone_config: &Value) -> Self {
        Self::at(secret_places::home(), zone_config)
    }

    fn at(home: PathBuf, zone_config: &Value) -> Self {
        let allowed = secret_places::resolved(&secret_places::allowed(zone_config, &home), &home).into_iter().map(|(_, to)| to);
        let allow = allowed.chain(listed(zone_config.get(APPROVED_KEY))).collect();
        let places = secret_places::places(&home).into_iter().map(|p| Place { real: real(&p), id: id(&p), links: links(&p, &home), name: p }).collect();
        let mut g = Self { home, places, allow, files: OnceLock::new() };
        // A file the user handed the chat is their yes to that file (not to a key put there since as a hard link); a folder is not
        // one to every key in it.
        let same = |p: &PathBuf| p.is_file() && g.linked(p).is_none_or(|(_, place)| p.starts_with(real(place)));
        let handed: Vec<PathBuf> = crate::grants::handed(zone_config).into_iter().filter(same).collect();
        g.allow.extend(handed.iter().map(|p| real(p)));
        g
    }

    fn open(&self, at: &Path) -> bool {
        self.allow.iter().any(|a| at.starts_with(a))
    }

    /// The shut place this path is in, however it is spelled. What is no secret there (ssh's `config`, `*.pub`) may be read, not written.
    pub fn holding(&self, path: &Path, write: bool) -> Option<&Path> {
        let to = real(path);
        if self.open(&to) {
            return None;
        }
        if crate::own_data::nameless(path) {
            return self.places.first().map(|p| p.name.as_path());
        }
        // `/System/Volumes/Data/…` and the like are other names for the same folder.
        let above: Vec<(Id, &Path)> = to.ancestors().filter_map(|a| Some((id(a)?, a))).collect();
        let plain = !path.components().any(|c| c == Component::ParentDir);
        let inside = |p: &Place| -> Option<PathBuf> {
            let same = above.iter().find(|(i, _)| Some(i) == p.id.as_ref()).and_then(|(_, a)| to.strip_prefix(a).ok());
            let link = || p.links.iter().find(|(_, l)| to.starts_with(l)).and_then(|(e, _)| e.strip_prefix(&p.name).ok());
            let named = || path.strip_prefix(&p.name).ok().filter(|_| plain);
            // One not made yet has only its name to go by, and these disks take any letter case for the same name.
            let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
            let new = || (write && p.id.is_none() && cfg!(any(windows, target_os = "macos"))).then(|| low(&to).strip_prefix(low(&p.real)).ok().map(Path::to_path_buf)).flatten();
            to.strip_prefix(&p.real).ok().or(same).or_else(link).or_else(named).map(Path::to_path_buf).or_else(new)
        };
        let shut = |p: &&Place| inside(p).is_some_and(|name| write || !is_public(&p.name, &name.to_string_lossy()));
        self.places.iter().find(shut).map(|p| p.name.as_path()).or_else(|| Some(self.linked(&to)?.1))
    }

    /// The file in a place that this is a second name of (a hard link), and the place.
    fn linked(&self, to: &Path) -> Option<(&Path, &Path)> {
        if !secret_places::second_name(to, &self.home) {
            return None;
        }
        let all = || self.places.iter().enumerate().flat_map(|(n, p)| {
            entries(&p.name, &self.home).into_iter().chain([p.name.clone()]).filter(|e| secret(p, e)).filter_map(move |e| Some((id(&e)?, e, n)))
        }).collect();
        let i = id(to)?;
        self.files.get_or_init(all).iter().find(|(is, e, _)| *is == i && !self.open(&real(e))).map(|(_, e, n)| (e.as_path(), self.places[*n].name.as_path()))
    }

    /// Is there a shut place somewhere below this folder, or the far end of a link in one? What is no secret there (ssh's `config`,
    /// kept in a dotfiles folder) doesn't make that folder one with keys in it.
    pub fn above_one(&self, dir: &Path) -> bool {
        let (to, i) = (real(dir), id(dir));
        let over = |p: &Path| p.starts_with(&to) || i.is_some() && p.ancestors().any(|a| id(a) == i);
        self.places.iter().filter(|p| p.id.is_some()).any(|p| [&p.real].into_iter().chain(p.links.iter().filter(|(e, _)| secret(p, e)).map(|(_, l)| l)).any(|at| !self.open(at) && over(at)))
    }

    /// Would an agent given this folder reach the shut places: is it the home folder, above that, or above one of them?
    fn too_wide(&self, dir: &Path) -> bool {
        real(&self.home).starts_with(real(dir)) || self.above_one(dir)
    }

    /// Which files under `root` a search of it passes over. Below no place, only a link or a second name can lead into one.
    pub fn passes_over<'a>(&'a self, root: &Path) -> impl Fn(&Path) -> bool + 'a {
        let near = self.above_one(root) || self.holding(root, false).is_some();
        move |f| (near || f.is_symlink() || secret_places::second_name(f, &self.home)) && self.holding(f, false).is_some()
    }

    fn key(&self, path: &Path, place: &Path, write: bool) -> Need {
        // As `secret_places::refused_read`: one key in `~/.ssh`, else the place.
        let ssh = self.home.join(".ssh");
        let to = real(path);
        let twin = self.linked(&to).filter(|_| !to.starts_with(real(place))).map(|(e, _)| e.to_path_buf());
        let one = twin.as_deref().map(real).unwrap_or_else(|| to.clone()).strip_prefix(real(&ssh)).ok().filter(|n| place == ssh && !n.as_os_str().is_empty()).map(|n| ssh.join(n));
        Need::Key { path: path.into(), to, twin, allow: short(one.as_deref().unwrap_or(place), &self.home), write }
    }

    fn wants(&self, path: &Path, write: bool) -> Option<Need> {
        self.holding(path, write).map(|place| self.key(path, place, write))
    }
}

/// Files an agent can't open by any tool that has no user to ask: what is read on its behalf without its asking.
pub fn shut(path: &Path) -> bool {
    // An index or a skill list asks about thousands of files in a row: the places are looked up once a second, the path each time.
    static LAST: Mutex<Option<(Instant, Arc<Guard>)>> = Mutex::new(None);
    let guard = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        match &*last {
            Some((at, g)) if at.elapsed() < Duration::from_secs(1) => g.clone(),
            _ => last.insert((Instant::now(), Arc::new(Guard::new(&Value::Null)))).1.clone(),
        }
    };
    guard.holding(path, false).is_some()
}

/// Is this in a place with saved keys, by any of its names? What is no secret there counts too, and nothing is allowed: for the browser,
/// which sends what it opens.
pub fn in_place(home: &Path, path: &Path) -> bool {
    Guard::at(home.into(), &Value::Null).holding(path, true).is_some()
}

/// Why a whole folder may not be copied for agents to work in.
pub fn copy_refused(dir: &Path) -> Option<String> {
    let g = Guard::new(&Value::Null);
    (g.holding(dir, false).is_some() || g.too_wide(dir)).then(|| format!("{} has places in it where keys or passwords are saved, so it isn't copied for agents: use a project folder", dir.display()))
}

/// Is this a run where a call that needs a yes is refused: its commands are sandboxed, or nobody is there to ask?
pub fn alone(zone_config: &Value) -> bool {
    crate::sandbox::active(zone_config) || zone_config[NOBODY_KEY] == true
}

/// What this call would open or reach that the user has not said yes to. Empty for nearly every call.
pub async fn needs(tool: &str, args: &Value, zone_config: &Value, project_dir: Option<&str>, db: &SqlitePool) -> Vec<Need> {
    let mut out = match tool {
        "app_read" | "app_control" => app_needs(tool == "app_read", args, zone_config, project_dir, db).await,
        _ => file_needs(tool, args, zone_config, project_dir),
    };
    let mut seen = HashSet::new();
    out.retain(|n| seen.insert(n.path().to_path_buf()));
    out
}

/// The answer to a call that names a path on another computer when no folder of this chat is there. Asked before anything looks at
/// the path, by its name alone.
pub async fn elsewhere(tool: &str, args: &Value, zone_config: &Value, project_dir: Option<&str>, db: &SqlitePool) -> Option<String> {
    let home = secret_places::home();
    let paths: Vec<PathBuf> = if matches!(tool, "app_read" | "app_control") {
        let (segs, said) = words(args);
        let had = stored(&segs.iter().map(String::as_str).collect::<Vec<_>>(), &args["body"], db).await;
        said.into_iter().filter(|(k, s)| !WORDS.contains(&k.as_str()) && !had.contains(s)).filter_map(|(_, s)| as_path(&s, &home)).collect()
    } else if crate::mcp::is_mcp_tool(tool) {
        return None;
    } else {
        let more = ["cwd", "url"].iter().filter_map(|k| args[*k].as_str()).chain(args["files"].as_array().into_iter().flatten().filter_map(Value::as_str));
        call_paths(&args.to_string()).into_iter().chain(more.map(String::from)).map(|p| crate::own_data::file_url(&p).unwrap_or_else(|| p.trim().into())).collect()
    };
    let given = filesystem::given_roots(zone_config, project_dir);
    let p = paths.iter().find(|p| crate::own_data::away(p, &given))?;
    Some(json!({ "error": format!(
        "{} is on another computer, and none of this chat's folders is there. Nothing ran. If the work needs it, ask the user to add that folder to this chat (Add folder)", p.display()
    ), "error_kind": "denied", "blocked_path": p }).to_string())
}

/// What an `app_read` or `app_control` call says: the parts of its route, and every string in its query and body with its field.
fn words(args: &Value) -> (Vec<String>, Vec<(String, String)>) {
    let url = reqwest::Url::parse(&format!("http://app{}", app_control::normalize(args["path"].as_str().unwrap_or("")))).ok();
    let segs = url.iter().flat_map(|u| u.path_segments()).flatten().filter(|s| !s.is_empty()).map(crate::tools::web_util::percent_decode).collect();
    let mut said: Vec<(String, String)> = url.iter().flat_map(|u| u.query_pairs()).map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    strings("", &args["body"], &mut said);
    (segs, said)
}

/// The file tools. Names stay visible, so listing a folder and finding files by name need nothing.
fn file_needs(tool: &str, args: &Value, zone_config: &Value, project_dir: Option<&str>) -> Vec<Need> {
    let edits = category_for(tool) == Category::Edit;
    if !edits && !matches!(tool, "read" | "present_file" | "grep") {
        return vec![];
    }
    let named = |p: &str| filesystem::opens(tool, p, zone_config, project_dir);
    let paths: Vec<(PathBuf, bool)> = if tool == "grep" {
        filesystem::search_root(args, zone_config, project_dir).ok().into_iter().map(|p| (p, false)).collect()
    } else if tool == "copy_file" {
        [("from", false), ("to", true)].iter().filter_map(|(k, write)| Some((named(args[*k].as_str()?)?, *write))).collect()
    } else {
        call_paths(&args.to_string()).iter().filter_map(|p| named(p)).map(|p| (p, edits)).collect()
    };
    if paths.is_empty() {
        return vec![];
    }
    let g = Guard::new(zone_config);
    let whole = matches!(tool, "move_file" | "delete_file");
    paths.iter().filter(|(p, write)| *write || tool == "grep" || !p.is_dir()).filter_map(|(p, write)| {
        g.wants(p, *write).or_else(|| (whole && g.above_one(p)).then(|| Need::Folder { path: p.clone(), to: real(p), keys: true }))
    }).collect()
}

/// `app_read` and `app_control`: whatever route it is, a path in it is one the app would open, or hand to agents. Read from the
/// call's own words, so a route added later is held too.
async fn app_needs(reads: bool, args: &Value, zone_config: &Value, project_dir: Option<&str>, db: &SqlitePool) -> Vec<Need> {
    let method = args["method"].as_str().unwrap_or("GET").trim().to_uppercase();
    let (segs, said) = words(args);
    let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
    // Taking a folder back is not reaching it (`remove` means that on this one route and nothing on any other), and names are no secret.
    let back = matches!(segs[..], ["api", "zones", _, "sandbox-allow"]) && args["body"]["remove"] == true;
    if !reads && (method == "DELETE" || back) || reads && matches!(segs[..], ["api", "fs", "list" | "stat" | "context"]) {
        return vec![];
    }
    let home = secret_places::home();
    let mut said: Vec<(String, String, PathBuf)> = said.into_iter().filter_map(|(k, s)| { let p = as_path(&s, &home).filter(|_| !only_a_mark(&k, &s))?; Some((k, s, p)) }).collect();
    if said.is_empty() {
        return vec![];
    }
    // A zone, project or settings row sent back as it is reaches nothing new.
    let had = stored(&segs, &args["body"], db).await;
    said.retain(|(_, s, _)| !had.contains(s));
    let g = Guard::new(zone_config);
    let mut reach = filesystem::allowed_roots(zone_config, project_dir);
    reach.extend(crate::sandbox::allowed_folders(zone_config).into_iter().map(PathBuf::from).chain([std::env::temp_dir(), "/tmp".into()]));
    let reach: Vec<PathBuf> = reach.iter().chain(&g.allow).map(|p| real(p)).collect();
    let alone = alone(zone_config);
    let gives = matches!(segs[..], ["api", "chats", _, "paths"] | ["api", "zones", _, "sandbox-allow"]);
    said.iter().filter_map(|(key, _, p)| {
        // A route that isn't a plain read may write what it is given, or hand it to agents who can.
        if let Some(n) = g.wants(p, !reads) {
            return Some(n);
        }
        if reads || g.open(&real(p)) {
            return None;
        }
        let keys = g.too_wide(p);
        // With the user there, only what widens a fence is put to them; with nobody there, any place the run wasn't given.
        let asked = alone || gives || matches!(key.as_str(), "allowed_roots" | crate::sandbox::ALLOW_KEY);
        let new = asked && on_disk(p) && !reach.iter().any(|r| real(p).starts_with(r)) && !crate::own_data::in_folder(p);
        (keys || new).then(|| Need::Folder { path: p.clone(), to: real(p), keys })
    }).collect()
}

/// Every string in a body with the field it is under, those inside a field that holds JSON as text (a zone's `toolConfig`) too.
pub(crate) fn strings(key: &str, v: &Value, out: &mut Vec<(String, String)>) {
    match v {
        Value::String(s) => match s.trim_start().starts_with(['{', '[']).then(|| serde_json::from_str::<Value>(s).ok()).flatten() {
            Some(inner) => strings(key, &inner, out),
            None => out.push((key.into(), s.clone())),
        },
        Value::Array(a) => a.iter().for_each(|x| strings(key, x, out)),
        Value::Object(o) => o.iter().for_each(|(k, x)| strings(k, x, out)),
        _ => {}
    }
}

/// The path a whole string names, if it could be one.
fn as_path(s: &str, home: &Path) -> Option<PathBuf> {
    let t = crate::grants::clean_input(s);
    if t.len() > 4096 || t.contains('\n') {
        return None;
    }
    crate::own_data::file_url(&t)
        .or_else(|| (t == "~").then(|| home.into()))
        .or_else(|| Some(home.join(t.strip_prefix("~/").or_else(|| t.strip_prefix("~\\"))?.trim_start_matches(['/', '\\']))))
        .or_else(|| t.contains(['/', '\\']).then(|| t.into()))
}

/// Fields that hold words, not a path.
const WORDS: &[&str] = &["text", "content", "message", "title", "name", "description", "prompt", "template", "note", "query", "label", "separator", "instructions"];

/// A lone `/` or `~` in a field that holds words: a separator or a note. In any other field it is the disk or the home folder.
fn only_a_mark(field: &str, s: &str) -> bool {
    matches!(s.trim(), "/" | "~" | "~/") && WORDS.contains(&field)
}

/// Text that starts with `/` is not always a path: `/plan`, `/api/zones`.
fn on_disk(p: &Path) -> bool {
    p.is_absolute() && (p.exists() || p.parent().is_some_and(|up| up.parent().is_some() && up.exists()))
}

/// The strings the row this call writes already has.
async fn stored(segs: &[&str], body: &Value, db: &SqlitePool) -> HashSet<String> {
    let (sql, id) = match segs {
        ["api", "settings", key] => ("SELECT value FROM settings WHERE key = ?1", Some(*key)),
        ["api", "zones"] => ("SELECT tool_config FROM zones WHERE id = ?1", body["id"].as_str()),
        ["api", "projects"] => ("SELECT directory FROM projects WHERE id = ?1", body["id"].as_str()),
        ["api", "projects", id] => ("SELECT directory FROM projects WHERE id = ?1", Some(*id)),
        _ => return HashSet::new(),
    };
    let row: Option<Option<String>> = sqlx::query_scalar(sql).bind(id).fetch_optional(db).await.ok().flatten();
    let mut out = vec![];
    strings("", &Value::String(row.flatten().unwrap_or_default()), &mut out);
    out.into_iter().map(|(_, s)| s).collect()
}

/// This call's config once the user said yes to these.
pub fn approve(zone_config: &Value, needs: &[Need]) -> Value {
    let mut cfg = zone_config.clone();
    cfg[APPROVED_KEY] = needs.iter().map(|n| n.to().to_string_lossy()).collect();
    cfg
}

/// What the approval card asks, in the user's words.
pub fn question(tool: &str, needs: &[Need]) -> String {
    let home = secret_places::home();
    let own = real(&home);
    // The name, and what is really there when the name alone would not say it: a link (the file's own, or a folder's on the way) or a `..`.
    let named = |path: &Path, to: &Path| {
        let (said, really) = (short(path, &home), short(to, &own));
        let same = said.eq_ignore_ascii_case(&really) || path.ancestors().any(|a| a.parent().is_none_or(|up| up.parent().is_none()) && to == real(a).join(path.strip_prefix(a).unwrap_or(path)));
        match said {
            s if same => s,
            s if path.is_symlink() => format!("{s} (a link to {really})"),
            s => format!("{s} (which leads to {really})"),
        }
    };
    let folder = |p: &Path, to: &Path| if to == own { "your whole home folder".into() } else { named(p, to) };
    let line = |n: &Need| match n {
        Need::Key { path, to, twin, write, .. } => {
            let does = match tool {
                "app_control" => "Gives agents",
                _ if *write => "Changes",
                _ => "Opens",
            };
            match twin {
                Some(t) => format!("{does} {}, a second name (a hard link) of {}, which is in a place where keys or passwords are saved", named(path, to), short(t, &home)),
                None => format!("{does} {}, in a place where keys or passwords are saved", named(path, to)),
            }
        }
        Need::Folder { path, to, keys: true } if category_for(tool) == Category::Edit => format!("Changes {}, which has places in it where keys or passwords are saved", named(path, to)),
        Need::Folder { path, to, keys: true } => format!("Gives agents {}, with the places in it where your keys and passwords are saved", folder(path, to)),
        Need::Folder { path, to, .. } => format!("Lets agents use {}", folder(path, to)),
    };
    needs.iter().map(line).collect::<Vec<_>>().join(". ")
}

/// The answer to a call that may not run, for the agent to pass on. Nothing ran.
pub fn refusal(needs: &[Need], zone_config: &Value) -> String {
    let run = if alone(zone_config) { "in a sandboxed or unattended run agents" } else { "without the user's yes agents" };
    let key = needs.iter().find_map(|n| match n { Need::Key { path, allow, .. } => Some((path, allow)), _ => None });
    match (key, needs.first()) {
        (Some((path, allow)), _) => {
            let what = format!("{} was not opened: {run} are kept out of places with saved keys and passwords. Nothing ran.", path.display());
            json!({ "error": crate::sandbox::read_blocked(&what, allow), "error_kind": "denied", "blocked_path": path, "sandbox_allow_place": allow })
        }
        (None, n) => {
            let path = n.map(Need::path).unwrap_or(Path::new(""));
            json!({ "error": format!(
                "{} is outside the folders this run was given, or has places with saved keys and passwords in it, and {run} can't reach further than that. Nothing ran. Do not try to get round it. \
                 If the work needs it, tell the user which folder and why: they can add it to this chat (Add folder), set it on the project or the zone, or ask you again in a chat they are in", path.display()
            ), "error_kind": "denied", "blocked_path": path })
        }
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret_places::{test_home, ALLOW_KEY};

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        for sql in ["CREATE TABLE zones (id TEXT, tool_config TEXT)", "CREATE TABLE projects (id TEXT, directory TEXT)", "CREATE TABLE settings (key TEXT, value TEXT)"] {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        db
    }

    /// The home folder as the chat's own: the widest a user can make it.
    async fn asks(tool: &str, args: Value, cfg: &Value) -> Vec<Need> {
        needs(tool, &args, cfg, Some(&test_home().to_string_lossy()), &db().await).await
    }

    fn key(n: &[Need]) -> &str {
        match n { [Need::Key { allow, .. }] => allow, _ => panic!("{n:?}") }
    }

    #[tokio::test]
    async fn every_file_tool_needs_a_yes_for_a_key_and_none_for_the_rest() {
        let none = json!({});
        for (path, allow) in [(".ssh/id_ed25519", "~/.ssh/id_ed25519"), (".aws/credentials", "~/.aws"), (".netrc", "~/.netrc"), ("code/../.config/gh/hosts.yml", "~/.config/gh"), ("Library/Application Support/Google/Chrome/Default/Cookies", "~/Library/Application Support/Google/Chrome"),
            ("AppData/Roaming/GitHub CLI/hosts.yml", "~/AppData/Roaming/GitHub CLI"), ("_netrc", "~/_netrc")] {
            for (tool, args) in [
                ("read", json!({ "path": path })), ("grep", json!({ "path": path, "query": "x" })), ("present_file", json!({ "path": path })), ("write", json!({ "path": path, "content": "x" })),
                ("edit", json!({ "path": path, "old_text": "a", "new_text": "b" })), ("edit", json!({ "edits": [{ "path": "code/app/.env" }, { "path": path }] })), ("delete_file", json!({ "path": path })),
                ("move_file", json!({ "from": path, "to": "code/x" })), ("copy_file", json!({ "from": path, "to": "code/x" })), ("copy_file", json!({ "from": ".zshrc", "to": path })),
            ] {
                assert_eq!(key(&asks(tool, args.clone(), &none).await), allow, "{tool} {args}");
            }
        }
        for path in [".ssh/config", ".ssh/known_hosts", ".ssh/id_ed25519.pub", ".gnupg/gpg.conf", ".zshrc", "code/app/.env", "code/app/.npmrc", ".ssh", ".aws", "."] {
            assert!(asks("read", json!({ "path": path }), &none).await.is_empty(), "{path}");
        }
        assert!(asks("copy_file", json!({ "from": ".ssh/config", "to": "code/c" }), &none).await.is_empty());
        assert_eq!(key(&asks("write", json!({ "path": ".ssh/config", "content": "ProxyCommand x" }), &none).await), "~/.ssh/config", "read, not written");
        for (tool, args) in [("glob", json!({ "pattern": "*", "path": ".ssh" })), ("grep", json!({ "query": "x" })), ("bash", json!({ "command": "cat .netrc" })), ("move_file", json!({ "from": "code", "to": "code2" }))] {
            assert!(asks(tool, args.clone(), &none).await.is_empty(), "{tool} {args}");
        }
        // Outside the chat's folders the tool says so itself; nobody is asked about it.
        assert!(needs("read", &json!({ "path": test_home().join(".netrc") }), &none, Some("/usr/lib"), &db().await).await.is_empty());
        // The whole folder above one, moved or deleted.
        for (tool, args) in [("delete_file", json!({ "path": ".config", "recursive": true })), ("move_file", json!({ "from": ".config", "to": "code/c" }))] {
            assert!(matches!(asks(tool, args, &none).await[..], [Need::Folder { keys: true, .. }]), "{tool}");
        }
    }

    #[tokio::test]
    async fn a_path_on_another_computer_is_refused_by_name_on_windows_only() {
        let (db, none) = (db().await, json!({}));
        let on = |tool: &'static str, args: Value| { let (db, none) = (db.clone(), none.clone()); async move { elsewhere(tool, &args, &none, None, &db).await.is_some() } };
        let nas = r"\\nas\docs\a.md";
        for (tool, args) in [
            ("read", json!({ "path": nas })), ("glob", json!({ "path": "//nas/docs", "pattern": "*" })), ("present_file", json!({ "path": nas })), ("edit", json!({ "edits": [{ "path": nas }] })),
            ("copy_file", json!({ "from": "a.md", "to": nas })), ("terminal_start", json!({ "cwd": nas })), ("browser_upload", json!({ "files": [nas] })), ("browser_open", json!({ "url": "file://nas/docs/a.html" })),
            ("app_read", json!({ "path": "/api/fs/stat?path=%5C%5Cnas%5Cdocs" })), ("app_control", json!({ "method": "POST", "path": "/api/projects", "body": { "directory": nas } })),
        ] {
            assert_eq!(on(tool, args.clone()).await, cfg!(windows), "{tool} {args}");
        }
        for (tool, args) in [("read", json!({ "path": "docs/a.md" })), ("app_control", json!({ "method": "POST", "path": "/api/x", "body": { "text": nas } })), ("browser_open", json!({ "url": "https://nas/docs" })), ("mcp__a__b", json!({ "path": nas }))] {
            assert!(!on(tool, args.clone()).await, "{tool} {args}");
        }
    }

    /// Both askers need a running chat, so that they ask at all is read from the source (docs/SANDBOX.md has the live run).
    #[test]
    fn the_turn_and_the_dispatch_both_ask_before_a_tool_runs() {
        let dispatch = include_str!("tools/mod.rs");
        let at = dispatch.find("pub async fn dispatch(").unwrap();
        let (asks, runs) = (dispatch[at..].find("crate::key_guard::needs(name, &args, zone_config, project_dir, db)").unwrap(), dispatch[at..].find("dispatch_inner(").unwrap());
        assert!(asks < runs && dispatch[at + asks..at + asks + 300].contains("return Ok(crate::key_guard::refusal("));
        assert!(dispatch[at..].find("crate::key_guard::elsewhere(").unwrap() < asks);
        let turn = include_str!("commands/messages/mod.rs");
        let (asks, runs) = (turn.find("crate::key_guard::needs(&tc.function.name, ").unwrap(), turn.find("tools::dispatch(\n").unwrap());
        let named = turn.find("crate::key_guard::elsewhere(").unwrap();
        assert!(named < turn.find("app_control::foreseen(").unwrap() && named < turn.find("policy.decide(").unwrap() && named < asks);
        assert!(asks < runs && turn[asks..runs].contains("crate::approvals::Decision::Deny { reason: crate::key_guard::refusal(") && turn[asks..runs].contains("_ => crate::approvals::Decision::Ask,"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_key_is_known_by_any_other_name() {
        // Its own home: a hard link to a key turns the sandbox off for every other test on the shared one.
        let t = tempfile::tempdir().unwrap();
        let home = t.path().canonicalize().unwrap().join("me");
        crate::secret_places::fill(&home);
        let dir = home.join("names");
        std::fs::create_dir_all(&dir).unwrap();
        let link = |to: &str, at: &str| { std::os::unix::fs::symlink(home.join(to), dir.join(at)).unwrap(); };
        link(".aws/credentials", "notes.txt");
        link(".ssh", "docs");
        std::fs::hard_link(home.join(".pypirc"), dir.join("hard.txt")).unwrap();
        let mut other = vec!["names/notes.txt".to_string(), "names/docs/id_ed25519".into(), "names/hard.txt".into(), "names/../.aws/credentials".into()];
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::MetadataExt;
            let by_inode = |f: &str| { let m = std::fs::metadata(home.join(f)).unwrap(); format!("/.vol/{}/{}", m.dev(), m.ino()) };
            other.extend([".AWS/Credentials".into(), format!("/System/Volumes/Data{}", home.join(".aws/credentials").display()), by_inode(".netrc")]);
            other.extend([by_inode(".aws/credentials"), by_inode(".aws/sso/cache/a.json"), format!("{}/credentials", by_inode(".aws")), format!("{}/new", by_inode(".aws"))]);
            assert!(Guard::at(home.clone(), &Value::Null).holding(Path::new(&by_inode(".zshrc")), true).is_none());
        }
        let g = Guard::at(home.clone(), &Value::Null);
        let twin = g.wants(&dir.join("hard.txt"), false).unwrap();
        assert!(question("read", &[twin]).contains(&format!("a second name (a hard link) of {}", home.join(".pypirc").display())));
        for p in &other {
            assert!(g.holding(&home.join(p), false).is_some(), "{p}");
        }
        // One that isn't there yet, made by another spelling of its name.
        assert!(!home.join(".oci").exists() && g.holding(&home.join(".oci/x"), true).is_some());
        assert_eq!(g.holding(&home.join(".OCI/x"), true).is_some(), cfg!(any(windows, target_os = "macos")));
        assert!(g.holding(&dir.join("docs/config"), false).is_none() && g.holding(&home.join(".zshrc"), false).is_none());
        assert!(shut(&test_home().join(".aws/credentials")) && !shut(&test_home().join(".zshrc")));
    }

    #[tokio::test]
    async fn only_the_users_yes_opens_one_and_only_that_one() {
        let home = test_home();
        let aws = json!({ "path": ".aws/credentials" });
        let listed = json!({ ALLOW_KEY: ["~/.aws"] });
        assert!(asks("read", aws.clone(), &listed).await.is_empty() && !asks("read", json!({ "path": ".netrc" }), &listed).await.is_empty());
        // The very file handed to the chat, not a folder with it inside.
        let handed = |p: &str| json!({ "file_system": { "granted_roots": [home.join(p)] } });
        assert!(asks("read", aws.clone(), &handed(".aws/credentials")).await.is_empty());
        assert!(!asks("read", aws.clone(), &handed(".aws")).await.is_empty());
        // A yes on a card is for that call.
        let n = asks("read", aws.clone(), &json!({})).await;
        let once = approve(&json!({}), &n);
        assert!(asks("read", aws, &once).await.is_empty() && !asks("read", json!({ "path": ".aws/sso/cache/a.json" }), &once).await.is_empty());
        assert!(question("app_control", &[Need::Folder { path: home.join("."), to: real(&home), keys: true }]).starts_with("Gives agents your whole home folder, with"));
        assert_eq!(question("read", &n), "Opens ~/.aws/credentials, in a place where keys or passwords are saved");
        #[cfg(unix)]
        {
            let t = tempfile::tempdir().unwrap();
            let link = t.path().join("notes.txt");
            std::os::unix::fs::symlink(home.join(".aws/credentials"), &link).unwrap();
            std::os::unix::fs::symlink(home.join(".aws"), t.path().join("docs")).unwrap();
            let asked = |p: &Path| question("read", &Guard::new(&Value::Null).wants(p, false).into_iter().collect::<Vec<_>>());
            for (p, says) in [
                (link.clone(), "notes.txt (a link to ~/.aws/credentials), in a place"),
                (t.path().join("docs/credentials"), "docs/credentials (which leads to ~/.aws/credentials), in a place"),
                (home.join("code/../.netrc"), "(which leads to ~/.netrc), in a place"),
                (home.join(".netrc"), "Opens ~/.netrc, in a place"),
            ] {
                assert!(asked(&p).contains(says), "{}", asked(&p));
            }
        }
        let copy = |from: &str, to: &str| json!({ "from": from, "to": to });
        assert!(question("copy_file", &asks("copy_file", copy(".netrc", "code/x"), &json!({})).await).starts_with("Opens ~/.netrc"));
        assert!(question("copy_file", &asks("copy_file", copy(".zshrc", ".netrc"), &json!({})).await).starts_with("Changes ~/.netrc"));
        let no: Value = serde_json::from_str(&refusal(&n, &json!({ NOBODY_KEY: true }))).unwrap();
        assert!(no["error"].as_str().unwrap().contains("sandboxed or unattended") && no["sandbox_allow_place"] == "~/.aws" && no["error_kind"] == "denied", "{no}");
    }

    #[tokio::test]
    async fn an_agent_reaches_further_only_with_a_yes_whatever_the_route() {
        let home = test_home();
        let h = home.to_string_lossy().to_string();
        let code = home.join("code/app").to_string_lossy().to_string();
        let post = |path: &str, body: Value| json!({ "method": "POST", "path": path, "body": body });
        let run = |args: Value, cfg: Value| { let code = code.clone(); async move { needs("app_control", &args, &cfg, Some(&code), &db().await).await } };
        // On Windows a lone `/` is the drive the tests run on, which may not be the home folder's.
        let disk = home.ancestors().last().unwrap().display().to_string();
        for wide in [h.clone(), "~".into(), "~/".into(), disk, format!("\"{h}\""), format!("{h}/code/.."), "~/.ssh".into(), "~/.config".into(), "~/.aws/credentials".into(), home.parent().unwrap().display().to_string()] {
            for args in [
                post("/api/chats/c/paths", json!({ "path": wide })), post("/api/projects", json!({ "name": "p", "directory": wide })), post("/api/goals", json!({ "folder": wide })),
                json!({ "method": "PATCH", "path": "/api/settings/app_settings", "body": { "defaultDirectory": wide } }), json!({ "method": "PUT", "path": "/api/settings/app_settings", "body": { "value": json!({ "skillPackDirs": [wide] }).to_string() } }),
                post("/api/zones", json!({ "name": "z", "toolConfig": json!({ "file_system": { "allowed_roots": [wide] } }).to_string() })), post("/api/triggers", json!({ "config": { "path": wide } })),
            ] {
                assert!(!run(args.clone(), json!({})).await.is_empty(), "{args}");
            }
        }
        // Reading one through the app's own routes is opening it; naming a folder is not.
        let app = |p: String| async move { needs("app_read", &json!({ "path": p }), &json!({}), None, &db().await).await };
        assert_eq!(key(&app("/api/fs/file?path=~/.aws/credentials".into()).await), "~/.aws");
        #[cfg(target_os = "macos")]
        {
            // By inode, as a route that copies files for a project would open it.
            use std::os::unix::fs::MetadataExt;
            let m = std::fs::metadata(home.join(".aws/credentials")).unwrap();
            assert_eq!(key(&run(post("/api/projects/p/sources", json!({ "paths": [format!("/.vol/{}/{}", m.dev(), m.ino())] })), json!({})).await), "~/.aws");
        }
        assert!(app("/api/fs/list?path=~/.ssh".into()).await.is_empty() && app("/api/fs/file?path=~/.zshrc".into()).await.is_empty() && app("/api/routes".into()).await.is_empty());

        // An ordinary folder: a project as before, a chat's or a sandbox's folder on a card, and nothing new with nobody there.
        let other = concat!(env!("CARGO_MANIFEST_DIR"), "/target").to_string();
        let project = post("/api/projects", json!({ "name": "p", "directory": other }));
        let nobody = || json!({ NOBODY_KEY: true });
        assert!(run(project.clone(), json!({})).await.is_empty() && !run(project, nobody()).await.is_empty());
        for args in [post("/api/chats/c/paths", json!({ "path": other })), post("/api/zones/z/sandbox-allow", json!({ "path": other })), post("/api/zones", json!({ "toolConfig": json!({ "shell_sandbox_allow": [other] }).to_string() }))] {
            assert!(!run(args.clone(), json!({})).await.is_empty() && !run(args.clone(), json!({ crate::sandbox::ACTIVE_KEY: true })).await.is_empty(), "{args}");
        }
        // A place's settings may be read, not handed over or written by a route.
        let ssh = home.join(".ssh/config");
        assert_eq!(key(&run(post("/api/chats/c/paths", json!({ "path": ssh })), json!({})).await), "~/.ssh/config");
        assert!(needs("app_read", &json!({ "path": "/api/fs/file?path=~/.ssh/config" }), &json!({}), None, &db().await).await.is_empty());
        // Inside what it has, taking one back, and text that is no path.
        for args in [
            post("/api/projects", json!({ "directory": format!("{code}/sub") })), post("/api/zones/z/sandbox-allow", json!({ "path": other, "remove": true })), json!({ "method": "DELETE", "path": "/api/chats/c/paths", "body": { "path": h } }),
            post("/api/runs", json!({ "template": "/plan do it", "name": "and/or", "text": "see https://a.b/c", "route": "/api/zones" })),
        ] {
            assert!(run(args.clone(), nobody()).await.is_empty(), "{args}");
        }
        // Sent back as it is, a row reaches nothing new; on another row it does.
        let pool = db().await;
        let cfg = json!({ "file_system": { "allowed_roots": [h] } }).to_string();
        sqlx::query("INSERT INTO zones VALUES ('z', ?1)").bind(&cfg).execute(&pool).await.unwrap();
        for (id, same) in [("z", true), ("y", false)] {
            assert_eq!(needs("app_control", &post("/api/zones", json!({ "id": id, "toolConfig": cfg })), &nobody(), Some(&code), &pool).await.is_empty(), same, "{id}");
        }
    }

    /// Each route in the app's own list, with a path in the body and any field a model might add: none of them says yes.
    // Threads, one per field name: 13,000 calls that each look real folders up took a minute one after another.
    #[tokio::test(flavor = "multi_thread")]
    async fn no_extra_field_switches_the_check_off_on_any_route() {
        let (home, pool) = (test_home(), db().await);
        let (key, wide) = (home.join(".aws/credentials"), home.clone());
        let extra = ["remove", "force", "approved", "approve", "confirm", "confirmed", "dryRun", "delete", "user", "allow", APPROVED_KEY, "sandboxReadAllow"];
        let mut each = tokio::task::JoinSet::new();
        for f in extra {
            let (key, wide, pool) = (key.clone(), wide.clone(), pool.clone());
            each.spawn(async move {
                let mut seen = 0;
                for r in crate::api::routes::ROUTES.iter().filter(|r| !matches!(r.method, "GET" | "DELETE")) {
                    let path: String = r.path.split('/').map(|s| if s.starts_with(':') { "x" } else { s }).collect::<Vec<_>>().join("/");
                    for p in [&key, &wide] {
                        let mut args = json!({ "method": r.method, "path": path, "body": { "path": p } });
                        args["body"][f] = json!(true);
                        args[f] = json!(true);
                        let n = needs("app_control", &args, &json!({}), None, &pool).await;
                        let taken_back = f == "remove" && r.path == "/api/zones/:id/sandbox-allow";
                        assert_eq!(n.is_empty(), taken_back, "{} {args}", r.method);
                        seen += 1;
                    }
                }
                seen
            });
        }
        let seen: usize = each.join_all().await.into_iter().sum();
        assert!(seen > 1000, "{seen}");
        for args in [json!({ "path": "/api/fs/file?path=~/.aws/credentials&remove=true" }), json!({ "path": "/api/fs/file?path=~/.aws/credentials", "body": { "remove": true }, "method": "DELETE" })] {
            assert!(!needs("app_read", &args, &json!({}), None, &pool).await.is_empty(), "{args}");
        }
    }

    /// A sandboxed command may write where a handed file or folder is, so it can put something else there.
    #[cfg(unix)]
    #[test]
    fn a_handed_path_swapped_for_something_else_opens_nothing() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let home = t.path().canonicalize().unwrap().join("me");
        crate::secret_places::fill(&home);
        let (code, key) = (home.join("code"), home.join(".aws/credentials"));
        std::fs::create_dir_all(code.join("dir")).unwrap();
        let (file, dir) = (code.join("handed.txt"), code.join("dir"));
        std::fs::write(&file, "x").unwrap();
        let cfg = json!({ "file_system": { "granted_roots": [file, dir, key] } });
        let shut = |p: &Path| Guard::at(home.clone(), &cfg).holding(p, false).is_some();
        let roots = || filesystem::allowed_roots(&cfg, None);
        assert!(!shut(&file) && !shut(&key), "handed as they are");
        assert!(roots().contains(&file) && roots().contains(&dir));
        // The file: a link, then a second name.
        std::fs::remove_file(&file).unwrap();
        symlink(home.join(".pypirc"), &file).unwrap();
        assert!(shut(&file) && shut(&home.join(".pypirc")) && !roots().contains(&file), "a link");
        std::fs::remove_file(&file).unwrap();
        std::fs::hard_link(home.join(".pypirc"), &file).unwrap();
        assert!(shut(&file), "a hard link");
        // Something inside the folder, then the folder itself.
        symlink(home.join(".ssh"), dir.join("docs")).unwrap();
        assert!(shut(&dir.join("docs/id_ed25519")) && roots().contains(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        symlink(&home, &dir).unwrap();
        assert!(shut(&dir.join(".aws/sso")) && !roots().contains(&dir), "agents reach what was handed, not where a link leads");
        #[cfg(target_os = "macos")]
        {
            let elsewhere = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
            let to = elsewhere.path().canonicalize().unwrap();
            std::fs::remove_file(&dir).unwrap();
            symlink(&to, &dir).unwrap();
            let p = crate::sandbox::profile_for(None, &json!({ "file_system": { "granted_roots": [dir] } })).unwrap();
            assert!(!p.contains(&*to.to_string_lossy()), "nor do sandboxed commands");
        }
    }
    /// A dotfiles repository that holds ssh's `config` holds no key; one that holds a key does.
    #[cfg(unix)]
    #[test]
    fn a_folder_with_only_a_places_settings_in_it_is_an_ordinary_one() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().canonicalize().unwrap().join("me");
        crate::secret_places::fill(&home);
        for d in ["dots/ssh", "keys"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        std::fs::rename(home.join(".ssh/config"), home.join("dots/ssh/config")).unwrap();
        std::os::unix::fs::symlink(home.join("dots/ssh/config"), home.join(".ssh/config")).unwrap();
        std::fs::write(home.join("keys/work"), "s").unwrap();
        std::os::unix::fs::symlink(home.join("keys/work"), home.join(".ssh/second")).unwrap();
        let g = Guard::at(home.clone(), &Value::Null);
        assert!(!g.above_one(&home.join("dots")) && g.above_one(&home.join("keys")) && g.above_one(&home));
        assert!(g.holding(&home.join("dots/ssh/config"), true).is_some(), "still not to be written unasked");
    }
    #[cfg(unix)]
    #[test]
    fn a_yes_is_for_what_the_card_named_not_what_the_name_leads_to_by_then() {
        let (home, t) = (test_home(), tempfile::tempdir().unwrap());
        let link = t.path().join("notes.txt");
        std::os::unix::fs::symlink(home.join(".aws/credentials"), &link).unwrap();
        let n = vec![Guard::new(&Value::Null).wants(&link, false).unwrap()];
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(home.join(".netrc"), &link).unwrap();
        let g = Guard::new(&approve(&json!({}), &n));
        assert!(g.holding(&link, false).is_some() && g.holding(&home.join(".aws/credentials"), false).is_none());
    }

    #[tokio::test]
    async fn a_lone_slash_among_words_is_no_folder() {
        let ask = |field: &'static str, s: &'static str| async move { needs("app_control", &json!({ "method": "POST", "path": "/api/runs", "body": { field: s } }), &json!({ NOBODY_KEY: true }), None, &db().await).await.is_empty() };
        assert!(ask("text", "/").await && ask("separator", " / ").await && ask("title", "~").await);
        assert!(!ask("text", "~/.aws/credentials").await && !ask("dir", test_home().ancestors().last().unwrap().display().to_string().leak()).await && !ask("anything", "~").await);
    }
}
