//! Folder triggers: a debounced watch on each enabled folder trigger's folder.
//!
//! The debouncer only says "this path changed", so created vs changed is told
//! from a list of the files that were there: a path not on it is new. A run's
//! own writes into its folder would fire it again, so events that arrive while
//! a run of the same trigger is going don't fire it. A new file the file tools
//! didn't write is recorded as skipped, so one dropped in mid-run isn't lost
//! without a word. shortcut: one a run's shell command wrote is listed too.
//!
//! With `catch_up` that list is also kept in `trigger_files`, with what each
//! file looked like, and written in the same transaction as the run. At the
//! next start the folder is compared with it ([`catch_up`]): what is new since
//! counts once it has stopped changing. The watch and that look share one list
//! in memory, so a file both of them see counts once.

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
        m.ctime() * 1000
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

pub async fn save(tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>, id: &str, seen: &[Seen]) -> crate::error::AppResult<()> {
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

    fn happened(&self, root: &Path, closed: bool) -> super::Happened {
        let what = if self.created { "created" } else { "changed" };
        let event = json!({ "path": self.path.to_string_lossy(), "name": name_of(&self.path), "folder": root.to_string_lossy(), "change": what });
        (format!("a file was {what}{}: {}", if closed { " while MultiZone was closed" } else { "" }, self.path.display()), event)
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
    /// How many files it catches up on. 0: not at all, and nothing is kept.
    most: usize,
    /// The settings and the folder the kept list is true for. Another folder under the same path (a drive that is
    /// not there yet) starts a list of its own, instead of taking every file for new.
    scope: String,
    started: Instant,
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
            started: Instant::now(),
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
            // How it looks matters only to a list that is kept.
            let sig = if self.most > 0 { look(&p).map(|l| l.0) } else { Some(String::new()) };
            if let Some(sig) = sig {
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
        if self.most > 0 && old.as_ref().is_some_and(|o| o.sig == sig) {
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

const BUSY: &str = "Skipped: the file came while this automation was already running, which never sets itself off. Save the file again to run it.";
const OWN: &str = "Skipped: this automation's own run was working with this file when MultiZone closed. Save the file again to run it.";

/// Rebuild the watches from the triggers table, after any change to triggers. Boxed: a run it starts may come back here.
pub fn sync(app: &AppHandle) -> futures_util::future::BoxFuture<'_, ()> {
    Box::pin(bring_up(app, false, false))
}

/// The watches when the app starts: what came while it was closed counts.
pub async fn sync_at_start(app: &AppHandle) {
    bring_up(app, true, false).await;
}

/// Try again the folders that could not be watched (a drive that was not there yet), for the life of the app.
pub async fn keep_trying(app: &AppHandle) {
    loop {
        tokio::time::sleep(Duration::from_secs(20)).await;
        bring_up(app, true, true).await;
    }
}

async fn bring_up(app: &AppHandle, closed: bool, retry: bool) {
    let db = app.state::<AppState>().db.clone();
    let _one = ONE.lock().await;
    let rows: Vec<(String, String, i64, Option<String>)> = match sqlx::query_as("SELECT id, config, catch_up, last_error FROM triggers WHERE enabled = 1 AND kind = 'folder'").fetch_all(&db).await {
        Ok(r) => r,
        Err(e) => return tracing::warn!("reading the folder triggers: {e}"),
    };
    let mut old = watchers().lock().map(|mut w| std::mem::take(&mut *w)).unwrap_or_default();
    if !retry {
        // What lands while a trigger is paused was not missed: its list is made afresh when it resumes.
        let _ = sqlx::query("DELETE FROM trigger_files WHERE trigger_id IN (SELECT id FROM triggers WHERE enabled = 0 OR catch_up = 0)").execute(&db).await;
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
                if on.watch.most > 0 {
                    tauri::async_runtime::spawn(catch_up(app.clone(), id.clone(), Arc::downgrade(&on.watch), closed));
                }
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
    let (w, seen) = match w.most > 0 && recall(db, id, &w).await? {
        true => (w, None),
        false => tokio::task::spawn_blocking(move || {
            let seen = w.start_list();
            (w, Some(seen))
        })
        .await
        .map_err(|e| e.to_string())?,
    };
    if let Some(seen) = seen.filter(|_| w.most > 0) {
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

async fn list_anew(db: &SqlitePool, id: &str, scope: &str, mut seen: Vec<Seen>) -> crate::error::AppResult<()> {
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
    let key = path.to_string_lossy().into_owned();
    let mut what = None;
    let seen = if !path.is_file() {
        let left = w.most > 0 && !path.exists() && w.known.lock().is_ok_and(|mut k| k.remove(&key).is_some());
        if !left {
            return;
        }
        Seen { path: key, sig: None, missed: false }
    } else {
        let Some(f) = w.take(&path) else { return };
        let busy = super::busy(id);
        let own = || !crate::tools::filesystem::writers_since(&path, w.started).is_empty();
        let missed = busy && f.fires && f.created && (f.missed || !own());
        if missed {
            w.let_by(&path);
        }
        // One let by is said once.
        if f.fires && (!busy || (missed && !f.missed)) {
            what = Some((f.happened(&w.root, false), busy));
        }
        f.seen(missed)
    };
    if what.is_none() && w.most == 0 {
        return;
    }
    let (app, id, w) = (app.clone(), id.to_string(), w.clone());
    tauri::async_runtime::spawn(async move {
        let _one = ONE.lock().await;
        // Its list has a new keeper, which finds this file by itself.
        if w.most > 0 && !current(&id, &w) {
            return;
        }
        let db = app.state::<AppState>().db.clone();
        let mark = if w.most > 0 { super::Mark::Files(vec![seen]) } else { super::Mark::None };
        let (run, skip) = match what {
            Some((h, true)) => (vec![], vec![(h, BUSY.to_string())]),
            Some((h, false)) if !just_wrote(&db, &id, &path, w.debounce).await => (vec![h], vec![]),
            _ => (vec![], vec![]),
        };
        if let Err(e) = super::fire_all(&app, &id, run, skip, mark, false).await {
            tracing::warn!("folder trigger {id}: {e}");
        }
    });
}

/// Did a run of this trigger write the file just before it ended? Word of it comes a debounce later.
async fn just_wrote(db: &SqlitePool, id: &str, path: &Path, debounce: Duration) -> bool {
    let Some(since) = Instant::now().checked_sub(debounce + Duration::from_secs(5)) else { return false };
    for chat in crate::tools::filesystem::writers_since(path, since) {
        let ours: Option<i64> = sqlx::query_scalar("SELECT 1 FROM trigger_runs WHERE trigger_id = ?1 AND instr(steps_log, ?2) > 0 LIMIT 1").bind(id).bind(&chat).fetch_optional(db).await.ok().flatten();
        if ours.is_some() {
            return true;
        }
    }
    false
}

/// Was a run of this trigger going (or only just over) when the file last changed, and did it name the file in a call?
async fn worked_on(db: &SqlitePool, id: &str, f: &Taken, debounce: Duration) -> bool {
    sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM messages m WHERE m.tool_calls IS NOT NULL AND instr(m.tool_calls, ?1) > 0 AND m.chat_id IN (
            SELECT c.id FROM trigger_runs r JOIN chats c ON instr(r.steps_log, c.id) > 0 OR instr(r.steps_log, c.parent_chat_id) > 0
             WHERE r.trigger_id = ?2 AND r.fired_at <= ?3 AND COALESCE(r.finished_at, ?3) >= ?3 - ?4))",
    )
    .bind(name_of(&f.path))
    .bind(id)
    .bind(f.at)
    .bind(debounce.as_millis() as i64 + 5000)
    .fetch_one(db)
    .await
    .unwrap_or(false)
}

/// Compare the folder with the kept list, and run for what is new once it has stopped changing: the newest few, the
/// rest named in one line of the history.
async fn catch_up(app: AppHandle, id: String, w: Weak<Watch>, closed: bool) {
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
        let (run, skip, seen) = sort_out(&db, &id, &w, still, &mut room, closed, !closed && super::busy(&id)).await;
        if let Err(e) = super::fire_all(&app, &id, run, skip, super::Mark::Files(seen), false).await {
            tracing::warn!("folder trigger {id}: catching up: {e}");
        }
    }
}

/// Which of these files to run for (newest first, as long as there is room), what to say about the others, and the
/// marks that all of them are dealt with.
async fn sort_out(db: &SqlitePool, id: &str, w: &Watch, files: Vec<PathBuf>, room: &mut usize, closed: bool, busy: bool) -> (Vec<super::Happened>, Vec<(super::Happened, String)>, Vec<Seen>) {
    let mut taken: Vec<Taken> = files.iter().filter_map(|p| w.take(p)).collect();
    taken.sort_by_key(|f| std::cmp::Reverse(f.at));
    let (mut run, mut skip, mut names, mut seen) = (vec![], vec![], vec![], vec![]);
    for f in taken {
        let mut missed = false;
        if f.fires && !(busy && !f.created) {
            let what = f.happened(&w.root, closed);
            if busy {
                missed = true;
                skip.push((what, BUSY.to_string()));
            } else if run.len() >= *room {
                names.push(f.path.display().to_string());
            } else if worked_on(db, id, &f, w.debounce).await {
                missed = true;
                skip.push((what, OWN.to_string()));
            } else {
                run.push(what);
            }
        }
        if missed {
            w.let_by(&f.path);
        }
        seen.push(f.seen(missed));
    }
    *room -= run.len();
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
        let (run, skip, seen) = sort_out(&db, "t", &w, new.into_keys().collect(), &mut room, true, false).await;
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

    /// A run that was writing into its own folder when the app closed must not set itself off, or it might for ever.
    #[tokio::test]
    async fn a_cut_off_runs_own_file_is_listed_not_run() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let w = Watch::new(&json!({ "path": dir.path() }).to_string(), 5).unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, created_at) VALUES ('m', 'c', 'assistant', '[]', '[{\"arguments\":\"echo > out.txt\"}]', 1)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, steps_log) VALUES ('r', 't', 1, 's', 'running', '[{\"chatId\":\"c\"}]')").execute(&db).await.unwrap();
        for n in ["out.txt", "users.txt"] {
            std::fs::write(dir.path().join(n), "x").unwrap();
        }
        let files = w.differs().0.into_keys().collect();
        let (run, skip, _) = sort_out(&db, "t", &w, files, &mut 5, true, false).await;
        assert_eq!((run.len(), skip.len()), (1, 1));
        assert!(run[0].0.ends_with("users.txt") && skip[0].0 .0.ends_with("out.txt") && skip[0].1 == OWN);
        assert!(w.take(&w.root.join("out.txt")).is_none(), "not new until it is saved again");
        std::fs::write(dir.path().join("out.txt"), "saved again").unwrap();
        assert!(w.take(&w.root.join("out.txt")).unwrap().created);
    }
}
