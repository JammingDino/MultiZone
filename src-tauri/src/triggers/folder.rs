//! Folder triggers: a debounced watch on each enabled folder trigger's folder.
//!
//! The debouncer only says "this path changed", so created vs changed is told
//! from a list of the files that were there: a path not on it is new. A run's
//! own writes into its folder must not fire it again, so a file that comes
//! while a run of the same trigger is going is judged by what that run was
//! doing at the time ([`whose`]). Where that can't tell, it is recorded as
//! skipped, to be run by hand: a file dropped in isn't lost without a word.
//!
//! That list is also kept in `trigger_files`, with what each file looked like,
//! and written in the same transaction as the run. At the next start the
//! folder is compared with it ([`catch_up`]): what is new since counts once it
//! has stopped changing. The watch and that look share one list in memory, so
//! a file both of them see counts once. What came while MultiZone was up
//! always counts, also when it ended before the file had been quiet; what came
//! while it was closed counts with the trigger's `catch_up`, that many at most.

use crate::error::AppResult;
use crate::state::AppState;
use globset::{Glob, GlobSet, GlobSetBuilder};
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebounceEventResult, DebouncedEventKind, Debouncer};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// A trigger's live watch, and the settings it was started with. Dropping it ends the watch.
struct On {
    made_for: (String, i64),
    watch: Arc<Watch>,
    _debouncer: Debouncer<RecommendedWatcher>,
}

fn watchers() -> &'static Mutex<HashMap<String, On>> {
    static W: OnceLock<Mutex<HashMap<String, On>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

/// One at a time: changing the watches, and recording what one of them saw. Otherwise a watch made anew could read
/// `trigger_files` just before the old one writes to it, and fire for the same file.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn current(id: &str, w: &Arc<Watch>) -> bool {
    watchers().lock().is_ok_and(|m| m.get(id).is_some_and(|on| Arc::ptr_eq(&on.watch, w)))
}

fn globs(patterns: &[String]) -> GlobSet {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        if let Ok(g) = Glob::new(p) {
            b.add(g);
        }
    }
    b.build().unwrap_or_else(|_| GlobSet::empty())
}

/// Does a file match? Patterns are tried against the name and the path below the folder.
pub fn wanted(set: &GlobSet, root: &Path, path: &Path) -> bool {
    let name = path.file_name().map(PathBuf::from).unwrap_or_default();
    let rel = path.strip_prefix(root).unwrap_or(path);
    let hidden = rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
    !hidden && (set.is_match(&name) || set.is_match(rel))
}

/// Every file the trigger is about, by its path.
fn list_files(root: &Path, recursive: bool, set: &GlobSet) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(d) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if recursive && out.len() < 100_000 {
                    dirs.push(p);
                }
            } else if wanted(set, root, &p) {
                out.push(p);
            }
        }
    }
    out
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn nanos(t: std::io::Result<std::time::SystemTime>) -> u128 {
    t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
}

/// What a file looks like (size and time), and when it got here in ms: a file moved in keeps its old time of change.
fn look(path: &Path) -> Option<(String, i64)> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let at = nanos(m.modified());
    #[cfg(unix)]
    let here = {
        use std::os::unix::fs::MetadataExt;
        m.ctime() * 1000 + m.ctime_nsec() / 1_000_000
    };
    #[cfg(not(unix))]
    let here = (nanos(m.created()) / 1_000_000) as i64;
    Some((format!("{}:{at}", m.len()), here.max((at / 1_000_000) as i64)))
}

/// A file dealt with, as it looked then (`trigger_files`).
pub struct Seen {
    path: String,
    /// None: it is gone, so the same name is new when it comes back.
    sig: Option<String>,
    /// Let go by: still new when it is saved again.
    missed: bool,
}

pub async fn save(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, id: &str, seen: &[Seen]) -> AppResult<()> {
    let gone: Vec<&str> = seen.iter().filter(|s| s.sig.is_none()).map(|s| s.path.as_str()).collect();
    let rows: Vec<Value> = seen.iter().filter(|s| s.sig.is_some()).map(|s| json!([s.path, s.sig, s.missed])).collect();
    if !gone.is_empty() {
        sqlx::query("DELETE FROM trigger_files WHERE trigger_id = ?1 AND path IN (SELECT value FROM json_each(?2))").bind(id).bind(json!(gone).to_string()).execute(&mut **tx).await?;
    }
    sqlx::query(
        "INSERT INTO trigger_files (trigger_id, path, sig, missed) SELECT ?1, value ->> '$[0]', value ->> '$[1]', value ->> '$[2]' FROM json_each(?2) WHERE 1
         ON CONFLICT (trigger_id, path) DO UPDATE SET sig = excluded.sig, missed = excluded.missed",
    )
    .bind(id)
    .bind(Value::Array(rows).to_string())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

struct Known {
    sig: String,
    missed: bool,
}

/// A file something happened to, taken off the list of what is to be dealt with.
#[derive(Debug)]
struct Taken {
    path: PathBuf,
    sig: String,
    /// When it got here.
    at: i64,
    created: bool,
    /// It was let go by before.
    missed: bool,
    /// The trigger is about this kind of change.
    fires: bool,
}

impl Taken {
    fn seen(&self, missed: bool) -> Seen {
        Seen { path: self.path.to_string_lossy().into_owned(), sig: Some(self.sig.clone()), missed }
    }

    /// `gap`: said after it when it came while nothing was watching.
    fn happened(&self, root: &Path, gap: &str) -> super::Happened {
        let what = if self.created { "created" } else { "changed" };
        let event = json!({ "path": self.path.to_string_lossy(), "name": name_of(&self.path), "folder": root.to_string_lossy(), "change": what });
        (format!("a file was {what}{gap}: {}", self.path.display()), event)
    }
}

/// What one trigger watches for, and the files it has dealt with.
struct Watch {
    root: PathBuf,
    recursive: bool,
    set: GlobSet,
    on_create: bool,
    on_change: bool,
    debounce: Duration,
    /// How many of the files that came while MultiZone was closed it catches up on.
    most: usize,
    /// The settings and the folder the kept list is true for. Another folder under the same path (a drive that is
    /// not there yet) starts a list of its own, instead of taking every file for new.
    scope: String,
    known: Mutex<HashMap<String, Known>>,
}

impl Watch {
    fn new(config: &str, most: i64) -> Result<Self, String> {
        let c: Value = serde_json::from_str(config).unwrap_or_default();
        let root = PathBuf::from(c["path"].as_str().unwrap_or(""));
        let root = root.canonicalize().map_err(|e| format!("can't watch {}: {e}", root.display()))?;
        let patterns: Vec<String> = serde_json::from_value(c["globs"].clone()).unwrap_or_else(|_| vec!["*".into()]);
        let events: Vec<String> = serde_json::from_value(c["events"].clone()).unwrap_or_default();
        let recursive = c["recursive"].as_bool().unwrap_or(false);
        let born = nanos(std::fs::metadata(&root).and_then(|m| m.created()));
        Ok(Watch {
            scope: json!([root.to_string_lossy(), recursive, patterns, born.to_string()]).to_string(),
            set: globs(&patterns),
            on_create: events.is_empty() || events.iter().any(|e| e == "created"),
            on_change: events.is_empty() || events.iter().any(|e| e == "changed"),
            debounce: Duration::from_millis(c["debounceMs"].as_u64().unwrap_or(2000)),
            most: most.max(0) as usize,
            known: Default::default(),
            root,
            recursive,
        })
    }

    fn knows(&self, path: &Path) -> bool {
        self.known.lock().is_ok_and(|k| k.contains_key(path.to_string_lossy().as_ref()))
    }

    /// Note every file there as dealt with.
    fn start_list(&self) -> Vec<Seen> {
        let mut known = HashMap::new();
        for p in list_files(&self.root, self.recursive, &self.set) {
            if let Some((sig, _)) = look(&p) {
                known.insert(p.to_string_lossy().into_owned(), Known { sig, missed: false });
            }
        }
        let seen = known.iter().map(|(p, k)| Seen { path: p.clone(), sig: Some(k.sig.clone()), missed: false }).collect();
        if let Ok(mut k) = self.known.lock() {
            *k = known;
        }
        seen
    }

    /// The files that differ from the list, with how they look now, and those of it that are gone (taken off it).
    fn differs(&self) -> (HashMap<PathBuf, String>, Vec<Seen>) {
        let files = list_files(&self.root, self.recursive, &self.set);
        let there: HashSet<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let now: Vec<(PathBuf, String)> = files.into_iter().filter_map(|p| look(&p).map(|l| (p, l.0))).collect();
        let Ok(mut known) = self.known.lock() else { return Default::default() };
        let gone: Vec<String> = known.keys().filter(|p| !there.contains(*p)).cloned().collect();
        // Only what is surely gone: a folder that can't be read for a moment loses nothing.
        let gone: Vec<String> = gone.into_iter().filter(|p| matches!(std::fs::symlink_metadata(p), Err(e) if e.kind() == std::io::ErrorKind::NotFound)).collect();
        for p in &gone {
            known.remove(p);
        }
        let new = now.into_iter().filter(|(p, sig)| known.get(p.to_string_lossy().as_ref()).is_none_or(|k| k.sig != *sig)).collect();
        (new, gone.into_iter().map(|path| Seen { path, sig: None, missed: false }).collect())
    }

    /// Take what happened to a file, once, whoever saw it first. None: nothing new about it.
    fn take(&self, path: &Path) -> Option<Taken> {
        let (sig, at) = look(path)?;
        let mut known = self.known.lock().ok()?;
        let old = known.insert(path.to_string_lossy().into_owned(), Known { sig: sig.clone(), missed: false });
        if old.as_ref().is_some_and(|o| o.sig == sig) {
            let missed = old.is_some_and(|o| o.missed);
            known.insert(path.to_string_lossy().into_owned(), Known { sig, missed });
            return None;
        }
        // One let go by mid-run is still new the next time it is saved.
        let missed = old.as_ref().is_some_and(|o| o.missed);
        let created = old.is_none() || missed;
        Some(Taken { path: path.to_path_buf(), sig, at, created, missed, fires: if created { self.on_create } else { self.on_change } })
    }

    fn let_by(&self, path: &Path) {
        if let Some(k) = self.known.lock().ok().as_mut().and_then(|k| k.get_mut(path.to_string_lossy().as_ref())) {
            k.missed = true;
        }
    }
}

const UNSURE: &str = "Skipped: it came while this automation was running a command, so MultiZone can't tell whether that made it. Run it if the file is yours.";

/// Rebuild the watches from the triggers table, after any change to triggers. Boxed: a run it starts may come back here.
pub fn sync(app: &AppHandle) -> futures_util::future::BoxFuture<'_, ()> {
    Box::pin(bring_up(app, false))
}

/// Try again the folders that could not be watched (a drive that was not there yet), for the life of the app.
pub async fn keep_trying(app: &AppHandle) {
    loop {
        tokio::time::sleep(Duration::from_secs(20)).await;
        bring_up(app, true).await;
    }
}

async fn bring_up(app: &AppHandle, retry: bool) {
    let db = app.state::<AppState>().db.clone();
    let _one = ONE.lock().await;
    let rows: Vec<(String, String, i64, Option<String>)> = match sqlx::query_as("SELECT id, config, catch_up, last_error FROM triggers WHERE enabled = 1 AND kind = 'folder'").fetch_all(&db).await {
        Ok(r) => r,
        Err(e) => return tracing::warn!("reading the folder triggers: {e}"),
    };
    let mut old = watchers().lock().map(|mut w| std::mem::take(&mut *w)).unwrap_or_default();
    if !retry {
        // What lands while a trigger is paused was not missed: its list is made afresh when it resumes.
        let _ = sqlx::query("DELETE FROM trigger_files WHERE trigger_id IN (SELECT id FROM triggers WHERE enabled = 0)").execute(&db).await;
    }
    let mut map = HashMap::new();
    for (id, config, most, last_error) in rows {
        let made_for = (config, most);
        // One that is as it was goes on undisturbed, unless its folder went away.
        if let Some(on) = old.remove(&id).filter(|on| on.made_for == made_for && on.watch.root.exists()) {
            map.insert(id, on);
            continue;
        }
        let error = match start(app, &db, &id, made_for).await {
            Ok(on) => {
                tauri::async_runtime::spawn(catch_up(app.clone(), id.clone(), Arc::downgrade(&on.watch), if retry { &away } else { &closed }));
                map.insert(id.clone(), on);
                last_error.clone().filter(|e| !e.starts_with("can't watch"))
            }
            Err(e) => Some(e),
        };
        if error != last_error {
            if let Some(e) = &error {
                tracing::warn!("folder trigger {id}: {e}");
            }
            let _ = sqlx::query("UPDATE triggers SET last_error = ?1 WHERE id = ?2").bind(&error).bind(&id).execute(&db).await;
        }
    }
    if let Ok(mut w) = watchers().lock() {
        *w = map;
    }
}

async fn start(app: &AppHandle, db: &SqlitePool, id: &str, made_for: (String, i64)) -> Result<On, String> {
    let w = Watch::new(&made_for.0, made_for.1)?;
    let (w, seen) = match recall(db, id, &w).await? {
        true => (w, None),
        false => tokio::task::spawn_blocking(move || {
            let seen = w.start_list();
            (w, Some(seen))
        })
        .await
        .map_err(|e| e.to_string())?,
    };
    if let Some(seen) = seen {
        list_anew(db, id, &w.scope, seen).await.map_err(|e| e.to_string())?;
    }
    let watch = Arc::new(w);
    let (app, id, w) = (app.clone(), id.to_string(), watch.clone());
    let mut debouncer = new_debouncer(watch.debounce, move |res: DebounceEventResult| {
        let Ok(events) = res else { return };
        // A path still being written is said again once it is quiet.
        let writing = |p: &PathBuf, k: DebouncedEventKind| k == DebouncedEventKind::AnyContinuous && !w.knows(p);
        let mut paths: Vec<PathBuf> = events.into_iter().filter(|e| !writing(&e.path, e.kind)).map(|e| e.path).collect();
        paths.sort();
        paths.dedup();
        for path in paths {
            came(&app, &id, &w, path);
        }
    })
    .map_err(|e| e.to_string())?;
    debouncer
        .watcher()
        .watch(&watch.root, if watch.recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive })
        .map_err(|e| format!("can't watch {}: {e}", watch.root.display()))?;
    Ok(On { made_for, watch, _debouncer: debouncer })
}

/// Read the kept list. False: there is none, or it was made for other settings.
async fn recall(db: &SqlitePool, id: &str, w: &Watch) -> Result<bool, String> {
    let rows: Vec<(String, String, bool)> = sqlx::query_as("SELECT path, sig, missed FROM trigger_files WHERE trigger_id = ?1").bind(id).fetch_all(db).await.map_err(|e| e.to_string())?;
    let mut known: HashMap<String, Known> = rows.into_iter().map(|(p, sig, missed)| (p, Known { sig, missed })).collect();
    let same = known.remove("").is_some_and(|k| k.sig == w.scope);
    if same {
        *w.known.lock().map_err(|e| e.to_string())? = known;
    }
    Ok(same)
}

async fn list_anew(db: &SqlitePool, id: &str, scope: &str, mut seen: Vec<Seen>) -> AppResult<()> {
    seen.push(Seen { path: String::new(), sig: Some(scope.to_string()), missed: false });
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query("DELETE FROM trigger_files WHERE trigger_id = ?1").bind(id).execute(&mut *tx).await?;
    save(&mut tx, id, &seen).await?;
    Ok(tx.commit().await?)
}

/// The watch says something about a path.
fn came(app: &AppHandle, id: &str, w: &Arc<Watch>, path: PathBuf) {
    if (!w.recursive && path.parent() != Some(w.root.as_path())) || !wanted(&w.set, &w.root, &path) {
        return;
    }
    let (app, id, w) = (app.clone(), id.to_string(), w.clone());
    tauri::async_runtime::spawn(async move {
        let _one = ONE.lock().await;
        // Its list has a new keeper, which finds this file by itself.
        if !current(&id, &w) {
            return;
        }
        let (run, skip, seen) = if path.is_file() {
            let db = app.state::<AppState>().db.clone();
            sort_out(&db, &id, &w, vec![path], &mut 0, &closed).await
        } else {
            let key = path.to_string_lossy().into_owned();
            let left = !path.exists() && w.known.lock().is_ok_and(|mut k| k.remove(&key).is_some());
            (vec![], vec![], if left { vec![Seen { path: key, sig: None, missed: false }] } else { vec![] })
        };
        if seen.is_empty() {
            return;
        }
        if let Err(e) = super::fire_all(&app, &id, run, skip, super::Mark::Files(seen), false).await {
            tracing::warn!("folder trigger {id}: {e}");
        }
    });
}

#[derive(Debug, PartialEq)]
enum Whose {
    /// Somebody put it there.
    Theirs,
    /// A run of this trigger wrote it with a file tool.
    Own,
    /// A run was in the middle of something that may have made it.
    Unsure,
}

/// Can what a call started go on after its answer? Then a file that comes later may still be its work.
fn outlives_its_answer(call: &crate::llm::types::FunctionCall) -> bool {
    match call.name.as_str() {
        "bash" => {
            let args: Value = serde_json::from_str(&call.arguments).unwrap_or_default();
            let c = ["&&", ">&", "&>"].iter().fold(args["command"].as_str().unwrap_or("&").to_string(), |c, amp| c.replace(amp, " "));
            c.contains('&') || c.contains("nohup") || c.contains("setsid")
        }
        "execute_code" => false,
        _ => true,
    }
}

/// Who a file is from, by what the trigger's runs (and their sub-agents) were doing when it came. Every call is in its
/// chat before it begins, so this holds across a crash too.
async fn whose(db: &SqlitePool, id: &str, f: &Taken) -> AppResult<Whose> {
    let rows: Vec<(String, Option<String>, Option<String>, i64)> = sqlx::query_as(
        "WITH RECURSIVE going(log) AS (
            SELECT steps_log FROM trigger_runs WHERE trigger_id = ?1 AND status != 'skipped' AND fired_at <= ?2 AND COALESCE(finished_at, ?2) >= ?2
               AND NOT (status = 'waiting' AND COALESCE(json_extract(steps_log, '$[#-1].at'), ?2) < ?2)),
         c(id) AS (SELECT chats.id FROM chats, going WHERE instr(going.log, chats.id) > 0 UNION SELECT k.id FROM chats k JOIN c ON k.parent_chat_id = c.id)
         SELECT m.chat_id, m.tool_calls, m.tool_call_id, m.created_at FROM messages m WHERE m.chat_id IN (SELECT id FROM c) AND (m.tool_calls IS NOT NULL OR m.tool_call_id IS NOT NULL)",
    )
    .bind(id)
    .bind(f.at)
    .fetch_all(db)
    .await?;
    let answered: HashMap<(&str, &str), i64> = rows.iter().filter_map(|(chat, _, call, at)| Some(((chat.as_str(), call.as_deref()?), *at))).collect();
    let (name, mut whose) = (name_of(&f.path), Whose::Theirs);
    for (chat, calls, ..) in rows.iter().filter(|r| r.3 <= f.at) {
        for call in calls.as_deref().and_then(|c| serde_json::from_str::<Vec<crate::llm::types::ToolCall>>(c).ok()).unwrap_or_default() {
            let c = &call.function;
            if crate::plans::allowed_in_plan_mode(&c.name) {
                continue;
            }
            if matches!(c.name.as_str(), "write" | "edit" | "create_folder" | "delete_file") {
                if c.arguments.contains(&name) {
                    return Ok(Whose::Own);
                }
                continue;
            }
            let over = answered.get(&(chat.as_str(), call.id.as_str())).is_some_and(|end| *end < f.at);
            if !over || outlives_its_answer(c) {
                whose = Whose::Unsure;
            }
        }
    }
    Ok(whose)
}

/// Why nothing was watching at that time, if so.
type Gap = dyn Fn(i64) -> Option<&'static str> + Sync;

fn closed(at: i64) -> Option<&'static str> {
    super::was_closed(at).then_some(" while MultiZone was closed")
}

fn away(_: i64) -> Option<&'static str> {
    Some(" while its folder was not there")
}

/// Compare the folder with the kept list, and run for what is new once it has stopped changing: the newest few, the
/// rest named in one line of the history.
async fn catch_up(app: AppHandle, id: String, w: Weak<Watch>, gap: &'static Gap) {
    let (mut waiting, gone, settle, mut room) = {
        let Some(w) = w.upgrade() else { return };
        let (settle, room, most) = (w.debounce.max(Duration::from_secs(2)), w.most, w.clone());
        let Ok((new, gone)) = tokio::task::spawn_blocking(move || most.differs()).await else { return };
        (new, gone, settle, room)
    };
    if !gone.is_empty() {
        if let Some(w) = w.upgrade() {
            let _one = ONE.lock().await;
            if current(&id, &w) {
                let _ = super::fire_all(&app, &id, vec![], vec![], super::Mark::Files(gone), false).await;
            }
        }
    }
    let until = Instant::now() + Duration::from_secs(600);
    // One still changing after ten minutes is left to the watch, which says so when it is quiet.
    while !waiting.is_empty() && Instant::now() < until {
        tokio::time::sleep(settle).await;
        let Some(w) = w.upgrade() else { return };
        let (mut still, mut moving) = (vec![], HashMap::new());
        for (p, sig) in waiting {
            match look(&p) {
                Some((now, _)) if now == sig => still.push(p),
                Some((now, _)) => drop(moving.insert(p, now)),
                None => {}
            }
        }
        waiting = moving;
        if still.is_empty() {
            continue;
        }
        let _one = ONE.lock().await;
        if !current(&id, &w) {
            return;
        }
        let db = app.state::<AppState>().db.clone();
        let (run, skip, seen) = sort_out(&db, &id, &w, still, &mut room, gap).await;
        if let Err(e) = super::fire_all(&app, &id, run, skip, super::Mark::Files(seen), false).await {
            tracing::warn!("folder trigger {id}: catching up: {e}");
        }
    }
}

/// Which of these files to run for (newest first), what to say about the others, and the marks that all of them are
/// dealt with. Of those that came while nothing was watching it runs for as many as there is `room` for.
async fn sort_out(db: &SqlitePool, id: &str, w: &Watch, files: Vec<PathBuf>, room: &mut usize, gap: &Gap) -> (Vec<super::Happened>, Vec<(super::Happened, String)>, Vec<Seen>) {
    let mut taken: Vec<Taken> = files.iter().filter_map(|p| w.take(p)).collect();
    taken.sort_by_key(|f| std::cmp::Reverse(f.at));
    let (mut run, mut skip, mut names, mut seen) = (vec![], vec![], vec![], vec![]);
    for f in taken {
        // Not known: said, rather than let go.
        let whose = if f.fires { whose(db, id, &f).await.unwrap_or(Whose::Unsure) } else { Whose::Own };
        let missed = whose == Whose::Unsure && f.created;
        let gap = gap(f.at);
        let what = f.happened(&w.root, gap.unwrap_or(""));
        if missed && !f.missed {
            skip.push((what, UNSURE.to_string()));
        } else if whose == Whose::Theirs {
            if gap.is_none() || *room > 0 {
                *room -= gap.is_some() as usize;
                run.push(what);
            } else if w.most > 0 {
                names.push(f.path.display().to_string());
            }
        }
        if missed {
            w.let_by(&f.path);
        }
        seen.push(f.seen(missed));
    }
    if !names.is_empty() {
        skip.push(super::left_out(names, w.most));
    }
    (run, skip, seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_names_and_skip_hidden_files() {
        let root = Path::new("/scans");
        let set = globs(&["*.pdf".into(), "in/**/*.png".into()]);
        assert!(wanted(&set, root, Path::new("/scans/a.pdf")));
        assert!(wanted(&set, root, Path::new("/scans/in/x/b.png")));
        assert!(!wanted(&set, root, Path::new("/scans/a.txt")));
        assert!(!wanted(&set, root, Path::new("/scans/.a.pdf")), "editor temp files");
    }

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO triggers (id, name, kind, prompt, config, created_at, updated_at) VALUES ('t', 'T', 'folder', 'p', '{}', 1, 1)").execute(&db).await.unwrap();
        db
    }

    fn shut(_: i64) -> Option<&'static str> {
        Some(" while MultiZone was closed")
    }

    async fn keep(db: &SqlitePool, seen: &[Seen]) {
        let mut tx = db.begin().await.unwrap();
        save(&mut tx, "t", seen).await.unwrap();
        tx.commit().await.unwrap();
    }

    /// Made with nothing said about catching up, which is now on: what is already in the folder is still not news.
    #[tokio::test]
    async fn a_new_folder_automation_runs_on_nothing_already_there() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        for i in 0..40 {
            std::fs::write(dir.path().join(format!("old{i}.txt")), "x").unwrap();
        }
        let input = crate::triggers::TriggerInput { kind: "folder".into(), prompt: "p".into(), config: Some(json!({ "path": dir.path() })), ..Default::default() };
        let t = crate::triggers::upsert(&db, input).await.unwrap();
        let row = crate::triggers::get_row(&db, &t.id).await.unwrap().unwrap();
        let w = Watch::new(&t.config.to_string(), row.catch_up).unwrap();
        assert_eq!(w.most, 5);
        assert!(!recall(&db, &t.id, &w).await.unwrap(), "a new one has no list yet");
        list_anew(&db, &t.id, &w.scope, w.start_list()).await.unwrap();
        assert!(w.differs().0.is_empty());
    }

    /// Close the app on a folder, change it, and start again: every file counts once, the newest first.
    #[tokio::test]
    async fn what_came_while_closed_counts_once() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let put = |n: &str, text: &str| std::fs::write(dir.path().join(n), text).unwrap();
        let config = json!({ "path": dir.path(), "globs": ["*.txt"] }).to_string();
        let names = |m: &HashMap<PathBuf, String>| { let mut v: Vec<String> = m.keys().map(|p| name_of(p)).collect(); v.sort(); v };
        for n in ["old.txt", "same.txt", "gone.txt", "no.pdf"] {
            put(n, "1");
        }
        let w = Watch::new(&config, 2).unwrap();
        assert!(!recall(&db, "t", &w).await.unwrap());
        list_anew(&db, "t", &w.scope, w.start_list()).await.unwrap();
        assert!(w.differs().0.is_empty(), "what was there when it was made is not news");

        put("old.txt", "changed");
        put("no.pdf", "changed");
        std::fs::remove_file(dir.path().join("gone.txt")).unwrap();
        for n in ["n1.txt", "n2.txt", "n3.txt"] {
            put(n, "new");
        }
        let w = Watch::new(&config, 2).unwrap();
        assert!(recall(&db, "t", &w).await.unwrap());
        let (new, gone) = w.differs();
        assert_eq!(names(&new), ["n1.txt", "n2.txt", "n3.txt", "old.txt"]);
        assert_eq!(gone.len(), 1);
        keep(&db, &gone).await;
        let mut room = 2;
        let (run, skip, seen) = sort_out(&db, "t", &w, new.into_keys().collect(), &mut room, &shut).await;
        assert_eq!((run.len(), skip.len(), seen.len(), room), (2, 1, 4, 0));
        assert!(run[0].0.contains("while MultiZone was closed"), "{}", run[0].0);
        assert!(skip[0].0 .0.starts_with("2 more came"), "{skip:?}");
        assert!(w.take(&w.root.join("n1.txt")).is_none(), "the watch brings the same file: dealt with");
        keep(&db, &seen).await;

        let w = Watch::new(&config, 2).unwrap();
        assert!(recall(&db, "t", &w).await.unwrap());
        assert!(w.differs().0.is_empty(), "and at the next start too");
        put("gone.txt", "1");
        assert!(w.take(&w.root.join("gone.txt")).unwrap().created, "dropped again after it was taken away");

        let other = Watch::new(&json!({ "path": dir.path(), "globs": ["*"] }).to_string(), 2).unwrap();
        assert!(!recall(&db, "t", &other).await.unwrap(), "other settings start a list of their own");
    }

    /// Without catching up, what landed just before the app ended still runs; what landed while it was closed is let go.
    #[tokio::test]
    async fn what_came_while_up_is_not_lost_with_the_app() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let w = Watch::new(&json!({ "path": dir.path() }).to_string(), 0).unwrap();
        std::fs::write(w.root.join("up.txt"), "x").unwrap();
        let up = look(&w.root.join("up.txt")).unwrap().1;
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(w.root.join("shut.txt"), "x").unwrap();
        let gap = move |at: i64| if at > up { shut(at) } else { None };
        let (run, skip, seen) = sort_out(&db, "t", &w, w.differs().0.into_keys().collect(), &mut 0, &gap).await;
        assert_eq!((run.len(), skip.len(), seen.len()), (1, 0, 2));
        assert!(run[0].0.ends_with("up.txt") && !run[0].0.contains("closed"), "{}", run[0].0);
        assert!(w.differs().0.is_empty(), "both are dealt with");
    }

    /// Who made a file that comes while a run is going: the run's own must not set it off again, or it might for ever,
    /// and one dropped in must not be lost.
    #[tokio::test]
    async fn a_file_that_comes_mid_run_is_judged_by_what_the_run_was_doing() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let w = Watch::new(&json!({ "path": dir.path() }).to_string(), 5).unwrap();
        for n in ["by-write.txt", "by-hand.txt", "mid-command.txt", "behind.txt"] {
            std::fs::write(dir.path().join(n), "x").unwrap();
        }
        let now = crate::commands::now_ts();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('sub', 't', 'c', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, steps_log) VALUES ('r', 't', ?1, 's', 'running', '[{\"chatId\":\"c\"}]')").bind(now - 60_000).execute(&db).await.unwrap();
        // One call in the run's chat or its sub-agent's, from `from` to `to` (none: still going) seconds from now.
        let call = |chat: &'static str, name: &'static str, args: Value, from: i64, to: Option<i64>| {
            let db = db.clone();
            async move {
                sqlx::query("DELETE FROM messages").execute(&db).await.unwrap();
                let calls = json!([{ "id": "k", "type": "function", "function": { "name": name, "arguments": args.to_string() } }]);
                sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, created_at) VALUES ('m', ?1, 'assistant', '[]', ?2, ?3)").bind(chat).bind(calls.to_string()).bind(now + from * 1000).execute(&db).await.unwrap();
                if let Some(to) = to {
                    sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_call_id, created_at) VALUES ('m2', ?1, 'tool', '[]', 'k', ?2)").bind(chat).bind(now + to * 1000).execute(&db).await.unwrap();
                }
            }
        };
        let who = |n: &'static str| {
            let (db, f) = (db.clone(), look(&dir.path().join(n)).map(|(sig, at)| Taken { path: dir.path().join(n), sig, at, created: true, missed: false, fires: true }).unwrap());
            async move { whose(&db, "t", &f).await.unwrap() }
        };
        call("c", "write", json!({ "path": "/x/by-write.txt" }), -9, Some(-8)).await;
        assert_eq!((who("by-write.txt").await, who("by-hand.txt").await), (Whose::Own, Whose::Theirs));
        call("sub", "bash", json!({ "command": "make" }), -9, None).await;
        assert_eq!(who("mid-command.txt").await, Whose::Unsure, "a sub-agent's command was going");
        call("c", "bash", json!({ "command": "make 2>&1 && ls" }), -9, Some(-5)).await;
        assert_eq!(who("by-hand.txt").await, Whose::Theirs, "it was over");
        call("c", "bash", json!({ "command": "sleep 9 && make &" }), -9, Some(-5)).await;
        assert_eq!(who("behind.txt").await, Whose::Unsure, "one left going behind it");
        call("c", "read", json!({ "path": "/x/by-hand.txt" }), -9, None).await;
        assert_eq!(who("by-hand.txt").await, Whose::Theirs, "reading makes nothing");
        sqlx::query("UPDATE trigger_runs SET finished_at = fired_at + 1").execute(&db).await.unwrap();
        call("c", "bash", json!({ "command": "make" }), -9, None).await;
        assert_eq!(who("by-hand.txt").await, Whose::Theirs, "the run was over");

        sqlx::query("UPDATE trigger_runs SET finished_at = NULL").execute(&db).await.unwrap();
        let (run, skip, _) = sort_out(&db, "t", &w, vec![w.root.join("mid-command.txt")], &mut 5, &shut).await;
        assert_eq!((run.len(), skip.len(), &skip[0].1[..]), (0, 1, UNSURE));
        assert!(w.take(&w.root.join("mid-command.txt")).is_none(), "not new until it is saved again");
        std::fs::write(dir.path().join("mid-command.txt"), "saved again").unwrap();
        assert!(w.take(&w.root.join("mid-command.txt")).unwrap().created);
    }
}
