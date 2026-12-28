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
//! folder is compared with it ([`compare`]): what is new since counts once it
//! has stopped changing. The watch and that look share one list in memory, so
//! a file both of them see counts once. What came while MultiZone was up
//! always counts, also when it ended before the file had been quiet; what came
//! while it was closed counts with the trigger's `catch_up`, that many at most.
//!
//! The system can lose events (a folder moved in whole, an overflow, a disk
//! that was away for a moment), so a live folder is compared with the list
//! again every now and then too ([`keep_trying`]). Nor does it say when a file
//! is complete: a slow copy may be told of at its first byte only, so every file
//! is waited for until it is quiet ([`settle`]). Which files those are is kept too, for the next start.
//!
//! A network drive may take minutes to answer, or never do. So a disk is only asked on a thread of its own, one at a time
//! for each automation's folder ([`ask`]), and nothing else waits for it: a pause, a delete or another folder counts at
//! once ([`sync`]), and an answer that comes after that is thrown away.

use crate::error::AppResult;
use crate::state::AppState;
use globset::{Glob, GlobSet, GlobSetBuilder};
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebounceEventResult, Debouncer};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// Who asks the disk of one automation's folder: one at a time.
#[derive(Default)]
struct Line {
    turn: Arc<tokio::sync::Mutex<()>>,
    /// When the disk last answered, or was first asked.
    heard: AtomicI64,
}

type Turn = tokio::sync::OwnedMutexGuard<()>;

/// The line of this automation and folder: the same one while a thread still waits there, so that there is never a second.
fn line(id: &str, config: &str) -> Arc<Line> {
    static LINES: Mutex<Vec<(String, Weak<Line>)>> = Mutex::new(vec![]);
    let key = json!([id, serde_json::from_str::<Value>(config).unwrap_or_default()["path"]]).to_string();
    let mut lines = LINES.lock().unwrap_or_else(|e| e.into_inner());
    lines.retain(|(_, l)| l.strong_count() > 0);
    if let Some(l) = lines.iter().find(|(k, _)| *k == key).and_then(|(_, l)| l.upgrade()) {
        return l;
    }
    let new = Arc::new(Line::default());
    lines.push((key, Arc::downgrade(&new)));
    new
}

thread_local! {
    static ASKING: std::cell::RefCell<Option<Arc<Line>>> = const { std::cell::RefCell::new(None) };
}

/// Said before a disk is asked about `path`: it answered all that was asked before.
fn asks(_path: &Path) {
    ASKING.with_borrow(|l| l.as_ref().map(|l| l.heard.store(crate::commands::now_ts(), Ordering::Relaxed)));
    // A drive that doesn't answer, for the tests and a live check: while `<folder>.hangs` lies beside the folder.
    #[cfg(debug_assertions)]
    if cfg!(test) || std::env::var_os("MULTIZONE_FAKE_HANGS").is_some() {
        while _path.ancestors().any(|d| d.file_name().is_some() && d.with_extension("hangs").exists()) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Everything that asks the disk goes through here. A thread and not the runtime's pool, which has only so many and which
/// ending the app may wait for. None: it panicked. The turn is held until the caller has dealt with the answer; when the
/// caller is gone it ends with the thread.
async fn ask<T: Send + 'static>(line: &Arc<Line>, f: impl FnOnce() -> T + Send + 'static) -> Option<(T, Turn)> {
    let turn = line.turn.clone().lock_owned().await;
    line.heard.store(crate::commands::now_ts(), Ordering::Relaxed);
    let (tx, rx) = tokio::sync::oneshot::channel();
    let line = line.clone();
    let asked = std::thread::Builder::new().name("folder look".into()).spawn(move || {
        ASKING.set(Some(line));
        let _ = tx.send((f(), turn));
    });
    asked.ok()?;
    rx.await.ok()
}

/// Is this a folder? None: its disk doesn't answer soon, so whoever saves an automation isn't kept waiting.
pub async fn is_dir(path: &str) -> Option<bool> {
    let (line, path) = (line("", &json!({ "path": path }).to_string()), PathBuf::from(path));
    let there = ask(&line, move || {
        asks(&path);
        path.is_dir()
    });
    tokio::time::timeout(Duration::from_secs(1), there).await.ok()?.map(|(is, _)| is)
}

/// A trigger's live watch. Dropping it ends the watch.
struct On {
    watch: Arc<Watch>,
    _debouncer: Debouncer<RecommendedWatcher>,
}

/// What looks after one automation's folder, for as long as its settings stay as they are.
struct Keeper {
    made_for: (String, i64),
    made: i64,
    line: Arc<Line>,
    /// Nobody watched before its first start.
    gap: Mutex<Option<Gap>>,
    /// None: not yet, or its folder can't be watched now.
    on: Mutex<Option<On>>,
    /// [`tend`] is at it.
    tending: AtomicBool,
    /// Its page says that the folder isn't answering.
    silent: AtomicBool,
}

impl Keeper {
    fn new(id: &str, made_for: (String, i64)) -> Self {
        Keeper { made: crate::commands::now_ts(), line: line(id, &made_for.0), made_for, gap: Mutex::new(Some(Gap::closed())), on: Default::default(), tending: Default::default(), silent: Default::default() }
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        self.on.lock().ok()?.as_ref().map(|on| on.watch.clone())
    }

    /// End its watch, without waiting for that.
    fn end(&self) {
        if let Some(on) = self.on.lock().ok().and_then(|mut on| on.take()) {
            std::thread::spawn(move || drop(on));
        }
    }

    fn is_current(self: &Arc<Self>, id: &str) -> bool {
        keepers().is_ok_and(|m| m.get(id).is_some_and(|k| Arc::ptr_eq(k, self)))
    }

    /// Since when the disk hasn't answered, once that is long.
    fn silent_since(&self) -> Option<i64> {
        let heard = self.line.heard.load(Ordering::Relaxed);
        (self.line.turn.try_lock().is_err() && crate::commands::now_ts() - heard > SILENT.as_millis() as i64).then_some(heard)
    }
}

fn keepers() -> std::sync::LockResult<std::sync::MutexGuard<'static, HashMap<String, Arc<Keeper>>>> {
    static K: OnceLock<Mutex<HashMap<String, Arc<Keeper>>>> = OnceLock::new();
    K.get_or_init(Default::default).lock()
}

/// One at a time: changing who keeps a folder, and writing down what one of them saw. Otherwise a new one could read
/// `trigger_files` just before the old one writes to it, and fire for the same file. For the database alone: never held
/// while a disk is asked. Whoever has a [`Turn`] takes it before this.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Is this still the watch on that automation's folder? Asked with [`ONE`] held before anything it saw is written.
fn current(id: &str, w: &Arc<Watch>) -> bool {
    let k = keepers().ok().and_then(|m| m.get(id).cloned());
    k.and_then(|k| k.watch()).is_some_and(|on| Arc::ptr_eq(&on, w))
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

/// Every file the trigger is about, by its path. A folder in it that can't be read is passed over; not the folder itself.
/// A linked folder is gone into like any other, unless the link leads back to a folder the way there is already in.
/// shortcut: folders that all link to each other are listed once for each way through them, a visited set if that is ever slow.
fn list_files(root: &Path, recursive: bool, set: &GlobSet) -> std::io::Result<Vec<PathBuf>> {
    asks(root);
    std::fs::read_dir(root)?;
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let mut out = Vec::new();
    // Each with the folder it really is, and those the links on the way to it were in.
    let mut dirs = vec![(root.to_path_buf(), real(root), Vec::<PathBuf>::new())];
    while let Some((d, here, links)) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            asks(&p);
            if p.is_dir() {
                if !recursive || out.len() >= 100_000 {
                    continue;
                }
                if !e.file_type().is_ok_and(|t| t.is_symlink()) {
                    dirs.push((p, here.join(e.file_name()), links.clone()));
                    continue;
                }
                let (to, mut links) = (real(&p), links.clone());
                links.push(here.clone());
                // More links than a system follows in one path (32 on macOS, 40 on Linux) is a circle that couldn't be read.
                if links.len() <= 32 && !links.iter().any(|l| l.starts_with(&to)) {
                    dirs.push((p, to, links));
                }
            } else if wanted(set, root, &p) {
                out.push(p);
            }
        }
    }
    Ok(out)
}

/// A path as people write it: the watch works with the system's own form, `\\?\C:\x` on Windows.
fn shown(path: &Path) -> String {
    crate::grants::strip_verbatim(path).to_string_lossy().into_owned()
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn nanos(t: std::io::Result<std::time::SystemTime>) -> u128 {
    t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
}

/// What a file looks like: size and time.
fn look(path: &Path) -> Option<String> {
    asks(path);
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(format!("{}:{}", m.len(), nanos(m.modified())))
}

/// Not there any more. Any other error is a disk or network that didn't answer for a moment.
fn surely_gone(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// Does something have it open to write? A copy on Windows has its full size from the start, so its look says nothing.
/// Elsewhere a copy grows, which the look shows.
#[cfg(windows)]
fn open_to_write(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    // Asked for so that others may read and delete, not write: refused (32, a sharing violation) while one may write.
    std::fs::OpenOptions::new().read(true).share_mode(1 | 4).open(path).is_err_and(|e| e.raw_os_error() == Some(32))
}

#[cfg(not(windows))]
fn open_to_write(_: &Path) -> bool {
    false
}

/// Which folder is at a path now: the disk it is on and when it was made. A disk that goes may leave its empty folder.
fn which(root: &Path) -> Option<(u64, u128)> {
    asks(root);
    let m = std::fs::metadata(root).ok()?;
    #[cfg(unix)]
    let disk = std::os::unix::fs::MetadataExt::dev(&m);
    #[cfg(not(unix))]
    let disk = 0;
    Some((disk, nanos(m.created())))
}

/// Is it on the disk the system itself is on? Then its times are by this computer's clock, and it never goes away. Any other
/// may be a server's, with a clock of its own, or be unmounted.
#[cfg(unix)]
fn on_own_disk(root: &Path) -> bool {
    let disk = |p: &Path| std::fs::metadata(p).ok().map(|m| std::os::unix::fs::MetadataExt::dev(&m));
    let its = disk(root);
    its.is_some() && [std::env::temp_dir(), PathBuf::from("/")].iter().any(|p| disk(p) == its)
}

#[cfg(not(unix))]
fn on_own_disk(root: &Path) -> bool {
    use std::path::{Component, Prefix};
    let disk = |p: &Path| match p.canonicalize().ok()?.components().next()? {
        Component::Prefix(p) => match p.kind() {
            Prefix::VerbatimDisk(d) | Prefix::Disk(d) => Some(d),
            _ => None, // a server
        },
        _ => None,
    };
    let its = disk(root);
    its.is_some() && disk(&std::env::temp_dir()) == its
}

/// When something last happened to a file or folder, in ms. A move counts: one moved in keeps its old time of change.
#[cfg(unix)]
fn touched(path: &Path) -> i64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).map_or(0, |m| m.ctime() * 1000 + m.ctime_nsec() / 1_000_000)
}

#[cfg(windows)]
fn touched(path: &Path) -> i64 {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{FileBasicInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES};
    let changed = || {
        let f = std::fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path).ok()?;
        let mut info = FILE_BASIC_INFO::default();
        unsafe { GetFileInformationByHandleEx(HANDLE(f.as_raw_handle()), FileBasicInfo, (&raw mut info).cast(), std::mem::size_of::<FILE_BASIC_INFO>() as u32) }.ok()?;
        // 100 ns since 1601. 0: a file system that doesn't keep it (FAT).
        (info.ChangeTime > 0).then(|| info.ChangeTime / 10_000 - 11_644_473_600_000)
    };
    changed().unwrap_or_else(|| std::fs::metadata(path).map_or(0, |m| (nanos(m.created()).max(nanos(m.modified())) / 1_000_000) as i64))
}

/// A file dealt with, as it looked then (`trigger_files`).
pub struct Seen {
    path: String,
    /// None: it is gone, so the same name is new when it comes back.
    sig: Option<String>,
    /// Let go by: still new when it is saved again.
    missed: bool,
}

/// The row that says a file is waited for since `from`. No path of a file starts like that.
fn waits(path: &Path, from: Option<i64>) -> Seen {
    Seen { path: format!("?{}", path.to_string_lossy()), sig: from.map(|t| t.to_string()), missed: false }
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
    /// When it got here, by its own account.
    at: i64,
    /// When a folder it is in last changed, if later: one moved in whole says nothing about its files.
    around: i64,
    /// When it was last written, and made if it is new, where that was shortly before `at`: a tag or a sync client moves
    /// `at` alone.
    before: Vec<i64>,
    /// By this computer's clock: the time in which it came, where its own times are another's.
    heard: Option<(i64, i64)>,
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
        let path = shown(&self.path);
        let event = json!({ "path": path, "name": name_of(&self.path), "folder": shown(root), "change": what });
        (format!("a file was {what}{gap}: {path}"), event)
    }
}

/// A time nobody was watching the folder.
#[derive(Clone, Copy)]
struct Gap {
    from: i64,
    to: i64,
    why: &'static str,
}

impl Gap {
    const NONE: Gap = Gap { from: 0, to: 0, why: "" };
    const AWAY: &'static str = " while its folder was not there";

    fn closed() -> Gap {
        let (from, to) = super::closed();
        Gap { from, to, why: " while MultiZone was closed" }
    }

    /// Did a file that wasn't on the list afterwards come in it? One that is older than what the watch may not have
    /// dealt with yet came in it too, in a folder that was moved there whole.
    fn has(&self, at: i64, debounce: Duration) -> bool {
        at < self.to && (at > self.from || at < self.from - debounce.as_millis() as i64 - 300_000)
    }
}

/// What one trigger watches for, and the files it has dealt with.
struct Watch {
    line: Arc<Line>,
    /// When it was asked for: what came after that is not of the files that were there.
    asked_for: i64,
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
    /// [`on_own_disk`].
    own_disk: bool,
    /// Nobody watched before this watch, and the files its first look found then (None: no look has worked yet).
    gap: Gap,
    late: Mutex<Option<HashSet<PathBuf>>>,
    /// How many more of those it runs for.
    room: AtomicUsize,
    /// When to compare the folder with the list again.
    next_look: Mutex<Option<Instant>>,
    /// How many looks in a row found nothing, since the system last said something.
    calm: AtomicU32,
    /// When the last look that worked began: what a look finds came since.
    looked: AtomicI64,
    /// The files [`settle`] is waiting for.
    settling: Mutex<HashSet<PathBuf>>,
    /// Those the watch before this one was still waiting for, and since when: they came while somebody watched.
    waited: Mutex<HashMap<PathBuf, i64>>,
    /// The folder that was at `root` when this began ([`which`]).
    folder: Option<(u64, u128)>,
    /// The kept list is another folder's, which may come back; this one was empty.
    held: bool,
}

/// How often a folder is looked at at most, and at least.
const LOOKS: (Duration, Duration) = (Duration::from_secs(20), Duration::from_secs(300));
/// After this long a file that never goes quiet is mentioned.
const LONG: Duration = Duration::from_secs(600);
/// After this long without an answer its page says so.
const SILENT: Duration = Duration::from_secs(10);

/// A file that something happened to, waited for until it is quiet.
struct Growing {
    /// It came after this.
    from: i64,
    sig: String,
    /// Since when it looks like that.
    since: Instant,
    began: Instant,
    said: bool,
}

impl Growing {
    fn new(from: i64, sig: String) -> Self {
        Growing { from, sig, since: Instant::now(), began: Instant::now(), said: false }
    }
}

impl Watch {
    fn new(config: &str, most: i64) -> Result<Self, String> {
        let c: Value = serde_json::from_str(config).unwrap_or_default();
        let root = PathBuf::from(c["path"].as_str().unwrap_or(""));
        asks(&root);
        let root = root.canonicalize().map_err(|e| format!("can't watch {}: {e}", root.display()))?;
        let patterns: Vec<String> = serde_json::from_value(c["globs"].clone()).unwrap_or_else(|_| vec!["*".into()]);
        let events: Vec<String> = serde_json::from_value(c["events"].clone()).unwrap_or_default();
        let recursive = c["recursive"].as_bool().unwrap_or(false);
        let folder = which(&root);
        let own_disk = on_own_disk(&root);
        let born = format!("{}{}", folder.map_or(0, |f| f.1), if own_disk { HERE } else { "" });
        Ok(Watch {
            line: Default::default(),
            asked_for: crate::commands::now_ts(),
            folder,
            own_disk,
            scope: json!([root.to_string_lossy(), recursive, patterns, born]).to_string(),
            set: globs(&patterns),
            on_create: events.is_empty() || events.iter().any(|e| e == "created"),
            on_change: events.is_empty() || events.iter().any(|e| e == "changed"),
            debounce: Duration::from_millis(c["debounceMs"].as_u64().unwrap_or(2000)),
            most: most.max(0) as usize,
            known: Default::default(),
            gap: Gap::NONE,
            late: Default::default(),
            room: AtomicUsize::new(most.max(0) as usize),
            next_look: Default::default(),
            calm: Default::default(),
            looked: AtomicI64::new(crate::commands::now_ts()),
            settling: Default::default(),
            waited: Default::default(),
            held: false,
            root,
            recursive,
        })
    }

    fn knows(&self, path: &Path) -> bool {
        self.known.lock().is_ok_and(|k| k.contains_key(path.to_string_lossy().as_ref()))
    }

    /// How long after something happens to a file the watch may say so: the debouncer gathers for up to twice its time.
    fn lag(&self) -> i64 {
        self.debounce.as_millis() as i64 * 2 + 1000
    }

    /// Since when what a look finds now may have come. The first one after a gap: in the gap, not before, or a run that
    /// ended just before the app did would leave all of it in doubt. 0: not known.
    fn found_since(&self) -> i64 {
        if self.gap.to > 0 && self.late.lock().is_ok_and(|l| l.is_none()) {
            return self.gap.from;
        }
        self.looked.load(Ordering::Relaxed) - self.lag()
    }

    /// Is it still the folder this watch began with?
    fn there(&self) -> bool {
        self.folder.is_some() && which(&self.root) == self.folder
    }

    /// The system said something: look again soon.
    fn stir(&self) {
        self.calm.store(0, Ordering::Relaxed);
        if let Some(n) = self.next_look.lock().ok().as_mut().and_then(|n| n.as_mut()) {
            *n = (*n).min(Instant::now() + LOOKS.0);
        }
    }

    /// Take out of `waiting` the files that are quiet: they look as they did, and none is being written. With each, from
    /// when to when things happened to it.
    fn settled(&self, waiting: &mut HashMap<PathBuf, Growing>) -> Vec<(PathBuf, (i64, i64))> {
        let mut quiet = vec![];
        waiting.retain(|p, g| {
            // First: what happens to it from here on is told anew.
            let _ = self.settling.lock().map(|mut s| s.remove(p));
            match look(p) {
                None => return false,
                Some(now) if now != g.sig => (g.sig, g.since) = (now, Instant::now()),
                // A log that was there and stays open is not a copy.
                Some(_) if open_to_write(p) && (!self.knows(p) || g.since.elapsed() < LONG) => {}
                Some(_) => {
                    quiet.push((p.clone(), (g.from, crate::commands::now_ts() - g.since.elapsed().as_millis() as i64)));
                    return false;
                }
            }
            let _ = self.settling.lock().map(|mut s| s.insert(p.clone()));
            true
        });
        quiet
    }

    /// Wait for these, but those that are waited for already: they are looked at again anyway.
    fn wait_for(&self, files: HashMap<PathBuf, String>, from: i64) -> HashMap<PathBuf, Growing> {
        let (Ok(mut settling), Ok(waited)) = (self.settling.lock(), self.waited.lock()) else { return Default::default() };
        let new = files.into_iter().filter(|(p, _)| settling.insert(p.clone()));
        new.map(|(p, sig)| { let from = waited.get(&p).copied().unwrap_or(from); (p, Growing::new(from, sig)) }).collect()
    }

    /// The rows that make them count at the next start as what came while MultiZone was up. Not one from while it was closed.
    fn to_keep(&self, waiting: &HashMap<PathBuf, Growing>) -> Vec<Seen> {
        waiting.iter().filter(|(p, _)| !self.unseen(p, touched(p))).map(|(p, g)| waits(p, Some(g.from))).collect()
    }

    /// The history's lines for the files it would run for that have been written for long, one for each.
    fn still_written(&self, waiting: &mut HashMap<PathBuf, Growing>) -> Vec<(super::Happened, String)> {
        let long = waiting.iter_mut().filter(|(p, g)| !g.said && g.began.elapsed() >= LONG && if self.knows(p) { self.on_change } else { self.on_create });
        long.map(|(p, g)| {
            g.said = true;
            let what = (format!("a file is still changing: {}", shown(p)), json!({ "leftOut": 1, "names": [shown(p)] }));
            (what, format!("{} is still being written. It runs once it is quiet.", name_of(p)))
        })
        .collect()
    }

    /// Note every file there as dealt with; those that were still waited for stay as the list had them.
    fn start_list(&self) -> Result<Vec<Seen>, String> {
        let mut known = HashMap::new();
        for p in list_files(&self.root, self.recursive, &self.set).map_err(|e| format!("can't watch {}: {e}", shown(&self.root)))? {
            if self.own_disk && (self.asked_for + 1..=crate::commands::now_ts()).contains(&touched(&p)) {
                continue;
            }
            let key = p.to_string_lossy().into_owned();
            let k = if self.was_waited_for(&p) { self.known.lock().ok().and_then(|mut k| k.remove(&key)) } else { look(&p).map(|sig| Known { sig, missed: false }) };
            known.extend(k.map(|k| (key, k)));
        }
        if !self.there() {
            return Err(format!("can't watch {}: it went away", shown(&self.root)));
        }
        let seen = known.iter().map(|(p, k)| Seen { path: p.clone(), sig: Some(k.sig.clone()), missed: k.missed }).collect();
        if let Ok(mut k) = self.known.lock() {
            *k = known;
        }
        Ok(seen)
    }

    /// The files that differ from the list, with how they look now, and those of it that are gone (taken off it). None: the
    /// folder can't be read.
    fn differs(&self) -> Option<(HashMap<PathBuf, String>, Vec<Seen>)> {
        let files = list_files(&self.root, self.recursive, &self.set).ok()?;
        let there: HashSet<String> = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        let now: Vec<(PathBuf, String)> = files.into_iter().filter_map(|p| look(&p).map(|sig| (p, sig))).collect();
        let mut known = self.known.lock().ok()?;
        let gone: Vec<String> = known.keys().filter(|p| !there.contains(*p)).cloned().collect();
        // Only what is surely gone: a folder that can't be read for a moment loses nothing.
        let gone: Vec<String> = gone.into_iter().filter(|p| surely_gone(Path::new(p))).collect();
        // Its disk went while this looked, and left an empty folder: nothing seen here is so.
        if !self.there() {
            return None;
        }
        for p in &gone {
            known.remove(p);
        }
        let new = now.into_iter().filter(|(p, sig)| known.get(p.to_string_lossy().as_ref()).is_none_or(|k| k.sig != *sig)).collect();
        Some((new, gone.into_iter().map(|path| Seen { path, sig: None, missed: false }).collect()))
    }

    /// Take what happened to a file, once, whoever saw it first. None: nothing new about it.
    fn take(&self, path: &Path, heard: (i64, i64)) -> Option<Taken> {
        let sig = look(path)?;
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
        let at = touched(path);
        let around = path.ancestors().skip(1).take_while(|d| *d != self.root && d.starts_with(&self.root)).map(touched).fold(at, i64::max);
        let m = std::fs::metadata(path).ok()?;
        // Not a time from long before: another run may have been going then, and a file dropped in now is no work of its.
        let before = [Some(m.modified()), (created && !missed).then(|| m.created())].into_iter().flatten().map(|t| (nanos(t) / 1_000_000) as i64).filter(|t| (at - 600_000..at).contains(t)).collect();
        Some(Taken { path: path.to_path_buf(), sig, at, around, before, heard: (!self.own_disk && heard.0 > 0).then_some(heard), created, missed, fires: if created { self.on_create } else { self.on_change } })
    }

    fn was_waited_for(&self, path: &Path) -> bool {
        self.waited.lock().is_ok_and(|w| w.contains_key(path))
    }

    /// Nobody was watching when it came. Only for what the first look found: a file that comes now can have an old time.
    fn unseen(&self, path: &Path, at: i64) -> bool {
        self.gap.has(at, self.debounce) && self.late.lock().is_ok_and(|l| l.as_ref().is_none_or(|l| l.contains(path))) && !self.was_waited_for(path)
    }

    /// It is dealt with: what happens to it from here on is news.
    fn dealt_with(&self, path: &Path) {
        let _ = self.late.lock().map(|mut l| l.as_mut().map(|l| l.remove(path)));
        let _ = self.waited.lock().map(|mut w| w.remove(path));
    }

    /// [`Self::differs`], and when to do it again: it may take a two-hundredth of the time, however large the folder, and
    /// goes to a look every five minutes while nothing changes, so that a disk can sleep.
    fn compared(&self) -> (HashMap<PathBuf, String>, Vec<Seen>) {
        let (began, at) = (Instant::now(), crate::commands::now_ts());
        let found = self.differs();
        let (worked, mut found) = (found.is_some(), found.unwrap_or_default());
        if worked {
            self.looked.store(at, Ordering::Relaxed);
        }
        if let (true, Ok(mut late), Ok(mut waited)) = (worked, self.late.lock(), self.waited.lock()) {
            if late.is_none() {
                *late = Some(found.0.keys().cloned().collect());
                // Gone since, or as it was: nothing to wait for.
                waited.retain(|p, _| found.0.contains_key(p) || { found.1.push(waits(p, None)); false });
            }
        }
        let nothing = worked && found.0.is_empty() && found.1.is_empty();
        let calm = if nothing { self.calm.load(Ordering::Relaxed) } else { 0 };
        self.calm.store(calm + nothing as u32, Ordering::Relaxed);
        if let Ok(mut n) = self.next_look.lock() {
            *n = Some(Instant::now() + (began.elapsed() * 200).max((LOOKS.0 * 2u32.pow(calm.min(4))).min(LOOKS.1)));
        }
        found
    }

    fn let_by(&self, path: &Path) {
        if let Some(k) = self.known.lock().ok().as_mut().and_then(|k| k.get_mut(path.to_string_lossy().as_ref())) {
            k.missed = true;
        }
    }
}

/// Said in the scope of a list whose folder is [`on_own_disk`]. (Not in a list from before this was kept: then it isn't known.)
const HERE: &str = " here";

const UNSURE: &str = "Skipped: it came while this automation was running a command, so MultiZone can't tell whether that made it. Run it if the file is yours.";

/// Follow the triggers table, after any change to triggers. No disk is asked here, so nobody waits for one: what a paused,
/// deleted or changed automation still has going counts for nothing from here on, and a new one starts by itself. Boxed: a
/// run it starts may come back here.
pub fn sync(app: &AppHandle) -> futures_util::future::BoxFuture<'_, ()> {
    Box::pin(async move {
        let db = app.state::<AppState>().db.clone();
        let _one = ONE.lock().await;
        let rows: Vec<(String, String, i64)> = match sqlx::query_as("SELECT id, config, catch_up FROM triggers WHERE enabled = 1 AND kind = 'folder'").fetch_all(&db).await {
            Ok(r) => r,
            Err(e) => return tracing::warn!("reading the folder triggers: {e}"),
        };
        // What lands while a trigger is paused was not missed: its list is made afresh when it resumes.
        let _ = sqlx::query("DELETE FROM trigger_files WHERE trigger_id IN (SELECT id FROM triggers WHERE enabled = 0)").execute(&db).await;
        let _ = sqlx::query("UPDATE triggers SET last_error = NULL WHERE enabled = 0 AND kind = 'folder' AND last_error LIKE ?1 || '%'").bind(NO_ANSWER).execute(&db).await;
        for (id, k) in follow(rows) {
            tauri::async_runtime::spawn(tend(app.clone(), id, k));
        }
    })
}

/// Make the keepers those of these automations (id, config, catch-up), and give the new ones.
fn follow(rows: Vec<(String, String, i64)>) -> Vec<(String, Arc<Keeper>)> {
    let Ok(mut now) = keepers() else { return vec![] };
    let mut old = std::mem::take(&mut *now);
    let mut new = vec![];
    for (id, config, most) in rows {
        let made_for = (config, most);
        let k = match old.remove(&id) {
            Some(k) if k.made_for == made_for => k,
            was => {
                was.inspect(|k| k.end());
                let k = Arc::new(Keeper::new(&id, made_for));
                new.push((id.clone(), k.clone()));
                k
            }
        };
        now.insert(id, k);
    }
    old.values().for_each(|k| k.end());
    new
}

/// Try again the folders that could not be watched (a drive that was not there yet), look for what a watch was not told
/// of, and say which disks don't answer, for the life of the app.
pub async fn keep_trying(app: &AppHandle) {
    let all = || keepers().map(|m| m.iter().map(|(id, k)| (id.clone(), k.clone())).collect::<Vec<_>>()).unwrap_or_default();
    loop {
        let parts = if all().is_empty() { 1 } else { 4 }; // no folder to hear from: the computer isn't woken to ask
        for _ in 0..parts {
            tokio::time::sleep(LOOKS.0 / parts).await;
            for (id, k) in all() {
                say_if_silent(app, &id, &k).await;
            }
        }
        sync(app).await;
        for (id, k) in all() {
            if let Some(w) = k.watch().filter(|w| w.next_look.lock().is_ok_and(|mut n| n.take_if(|n| *n <= Instant::now()).is_some())) {
                tauri::async_runtime::spawn(compare(app.clone(), id.clone(), Arc::downgrade(&w)));
            }
            tauri::async_runtime::spawn(tend(app.clone(), id, k));
        }
    }
}

const NO_ANSWER: &str = "Its folder isn't answering, since ";

async fn say_if_silent(app: &AppHandle, id: &str, k: &Arc<Keeper>) {
    let since = k.silent_since();
    if since.is_some() == k.silent.load(Ordering::Relaxed) {
        return;
    }
    let _one = ONE.lock().await;
    if !k.is_current(id) {
        return;
    }
    k.silent.store(since.is_some(), Ordering::Relaxed);
    say(app, id, since.map(|t| no_answer(t, k.watch().is_some())), NO_ANSWER).await;
}

fn no_answer(since: i64, watched: bool) -> String {
    let at = chrono::DateTime::from_timestamp_millis(since).unwrap_or_default().with_timezone(&chrono::Local);
    let at = at.format(if at.date_naive() == chrono::Local::now().date_naive() { "%H:%M" } else { "%a %-d %b, %H:%M" });
    let then = if watched { "What came meanwhile counts once it answers." } else { "Once it answers, what came since MultiZone last looked at it counts. If it has never looked at this folder, the files there then count as old." };
    format!("{NO_ANSWER}{at}. MultiZone keeps waiting for it. {then} Your other automations go on.")
}

/// On the automation's page: what is wrong with its folder. None: what begins with `over` is so no more.
async fn say(app: &AppHandle, id: &str, error: Option<String>, over: &str) {
    let db = app.state::<AppState>().db.clone();
    if let Some(e) = &error {
        tracing::warn!("folder trigger {id}: {e}");
    }
    let said = match error {
        Some(e) => sqlx::query("UPDATE triggers SET last_error = ?1 WHERE id = ?2 AND last_error IS NOT ?1").bind(e).bind(id),
        None => sqlx::query("UPDATE triggers SET last_error = NULL WHERE id = ?2 AND last_error LIKE ?1 || '%'").bind(over).bind(id),
    };
    if said.execute(&db).await.is_ok_and(|r| r.rows_affected() > 0) {
        super::changed(app, json!({ "id": id }));
    }
}

/// The folders that are not there: since when, and until when that is known.
static AWAY: Mutex<Vec<(String, Gap)>> = Mutex::new(vec![]);

/// Not watched, now and since `gap` began (if there is one: nobody has looked at what came in it).
fn not_watched(id: &str, gap: Gap) {
    let now = crate::commands::now_ts();
    note_away(id, if gap.to > 0 { gap.from } else { now }, now);
}

fn note_away(id: &str, from: i64, now: i64) {
    if let Ok(mut a) = AWAY.lock() {
        match a.iter_mut().find(|(i, _)| i == id) {
            Some((_, g)) => g.to = now,
            None => a.push((id.to_string(), Gap { from, to: now, why: Gap::AWAY })),
        }
    }
}

fn away(id: &str) -> Option<Gap> {
    AWAY.lock().ok()?.iter().find(|(i, _)| i == id).map(|(_, g)| *g)
}

fn back(id: &str) {
    if let Ok(mut a) = AWAY.lock() {
        a.retain(|(i, _)| i != id);
    }
}

/// See to it that its folder is watched, if it is there.
async fn tend(app: AppHandle, id: String, k: Arc<Keeper>) {
    if !k.tending.swap(true, Ordering::Relaxed) {
        tend_to(&app, &id, &k).await;
        k.tending.store(false, Ordering::Relaxed);
    }
}

async fn tend_to(app: &AppHandle, id: &str, k: &Arc<Keeper>) {
    if let Some(w) = k.watch() {
        let asked = w.clone();
        let Some((there, _turn)) = ask(&k.line, move || asked.there()).await else { return };
        let _one = ONE.lock().await;
        if !k.is_current(id) {
            return;
        }
        if there {
            if w.held {
                not_watched(id, Gap::NONE); // the other folder is still away
            }
            return;
        }
        if !w.held {
            not_watched(id, if w.late.lock().is_ok_and(|l| l.is_none()) { w.gap } else { Gap::NONE });
        }
        k.end();
    }
    let gap = k.gap.lock().ok().and_then(|mut g| g.take());
    let started = start(app, id, k, gap).await;
    let _one = ONE.lock().await;
    if !k.is_current(id) {
        return;
    }
    match started {
        Ok(w) => {
            say(app, id, None, NO_ANSWER).await;
            say(app, id, None, "can't watch").await;
            tauri::async_runtime::spawn(compare(app.clone(), id.to_string(), Arc::downgrade(&w)));
        }
        Err(e) => {
            not_watched(id, gap.unwrap_or(Gap::NONE));
            say(app, id, Some(e), "").await;
        }
    }
}

/// `gap`: this is the keeper's first start.
async fn start(app: &AppHandle, id: &str, k: &Arc<Keeper>, gap: Option<Gap>) -> Result<Arc<Watch>, String> {
    let gone = || "can't watch it: it was changed meanwhile".to_string();
    let db = app.state::<AppState>().db.clone();
    let (kept_in, of, (config, most), asked_for) = (db.clone(), id.to_string(), k.made_for.clone(), gap.map(|_| k.made));
    let first = ask(&k.line, move || {
        let mut w = Watch::new(&config, most)?;
        w.asked_for = asked_for.unwrap_or(w.asked_for);
        let kept = tauri::async_runtime::block_on(recall(&kept_in, &of, &w))?;
        let seen = if kept == Kept::Yes { None } else { Some(w.start_list()?) };
        w.held = kept == Kept::OfAnother && seen.as_ref().is_some_and(Vec::is_empty);
        Ok::<_, String>((w, seen))
    });
    let (first, turn) = first.await.ok_or("can't watch its folder")?;
    let (mut w, seen) = first?;
    w.line = k.line.clone();
    let gap = gap.unwrap_or(Gap::NONE);
    {
        let _one = ONE.lock().await;
        if !k.is_current(id) {
            return Err(gone());
        }
        if w.held {
            // Nothing here, and a list of what was: its disk may be away, and what comes meanwhile is told of when it is back.
            not_watched(id, gap);
        } else {
            w.gap = away(id).unwrap_or(gap);
        }
        // Without a gap its first look finds what the watch before it didn't say, back to that one's last look.
        w.looked = AtomicI64::new(crate::commands::now_ts() - LOOKS.1.as_millis() as i64);
        match seen {
            Some(mut seen) if !w.held => {
                seen.extend(w.waited.lock().map_err(|e| e.to_string())?.iter().map(|(p, from)| waits(p, Some(*from))));
                list_anew(&db, id, &w.scope, seen).await.map_err(|e| e.to_string())?;
            }
            Some(_) => {}
            // It may say more than the one that was kept.
            None => note(&db, id, &[Seen { path: String::new(), sig: Some(w.scope.clone()), missed: false }]).await.map_err(|e| e.to_string())?,
        }
    }
    drop(turn);
    let watch = Arc::new(w);
    let (app, of, w) = (app.clone(), id.to_string(), watch.clone());
    let on = ask(&k.line, move || {
        let told = w.clone();
        let mut debouncer = new_debouncer(w.debounce, move |res: DebounceEventResult| {
            let Ok(events) = res else { return };
            let mut paths: Vec<PathBuf> = events.into_iter().map(|e| e.path).collect();
            paths.sort();
            paths.dedup();
            came(&app, &of, &told, paths);
        })
        .map_err(|e| e.to_string())?;
        asks(&w.root);
        debouncer
            .watcher()
            .watch(&w.root, if w.recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive })
            .map_err(|e| format!("can't watch {}: {e}", shown(&w.root)))?;
        Ok::<_, String>(On { watch: w, _debouncer: debouncer })
    });
    let (on, _turn) = on.await.ok_or("can't watch its folder")?;
    let on = on?;
    let _one = ONE.lock().await;
    if !k.is_current(id) {
        std::thread::spawn(move || drop(on));
        return Err(gone());
    }
    if !watch.held {
        back(id);
    }
    *k.on.lock().map_err(|e| e.to_string())? = Some(on);
    Ok(watch)
}

/// Is there a kept list for this folder?
#[derive(Debug, PartialEq)]
enum Kept {
    Yes,
    /// For these settings, but the folder was on another disk, which isn't there now.
    OfAnother,
    No,
}

/// Read the kept list, if it is this folder's.
async fn recall(db: &SqlitePool, id: &str, w: &Watch) -> Result<Kept, String> {
    let rows: Vec<(String, String, bool)> = sqlx::query_as("SELECT path, sig, missed FROM trigger_files WHERE trigger_id = ?1").bind(id).fetch_all(db).await.map_err(|e| e.to_string())?;
    let mut known: HashMap<String, Known> = rows.into_iter().map(|(p, sig, missed)| (p, Known { sig, missed })).collect();
    let Some(scope) = known.remove("").map(|k| k.sig) else { return Ok(Kept::No) };
    let mut waited = HashMap::new();
    known.retain(|p, k| p.strip_prefix('?').is_none_or(|p| { waited.insert(PathBuf::from(p), k.sig.parse().unwrap_or(0)); false }));
    *w.waited.lock().map_err(|e| e.to_string())? = waited;
    let any = !known.is_empty();
    *w.known.lock().map_err(|e| e.to_string())? = known;
    // The last of it says which folder.
    let parts = |s: &str| serde_json::from_str::<Vec<Value>>(s).ok().and_then(|mut v| Some((v.pop()?.as_str()?.to_string(), v)));
    let (Some((kept, of)), Some((here, settings))) = (parts(&scope), parts(&w.scope)) else { return Ok(Kept::No) };
    if of != settings {
        return Ok(Kept::No);
    }
    if kept.trim_end_matches(HERE) == here.trim_end_matches(HERE) {
        return Ok(Kept::Yes);
    }
    // One that was on this same disk, or is on another now, was deleted and made again.
    Ok(if any && !kept.ends_with(HERE) && w.own_disk { Kept::OfAnother } else { Kept::No })
}

async fn list_anew(db: &SqlitePool, id: &str, scope: &str, mut seen: Vec<Seen>) -> AppResult<()> {
    seen.push(Seen { path: String::new(), sig: Some(scope.to_string()), missed: false });
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query("DELETE FROM trigger_files WHERE trigger_id = ?1").bind(id).execute(&mut *tx).await?;
    save(&mut tx, id, &seen).await?;
    Ok(tx.commit().await?)
}

async fn note(db: &SqlitePool, id: &str, seen: &[Seen]) -> AppResult<()> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    save(&mut tx, id, seen).await?;
    Ok(tx.commit().await?)
}

/// The watch says something about these paths.
fn came(app: &AppHandle, id: &str, w: &Arc<Watch>, mut paths: Vec<PathBuf>) {
    let from = crate::commands::now_ts() - w.lag();
    w.stir();
    paths.retain(|p| (w.recursive || p.parent() == Some(w.root.as_path())) && wanted(&w.set, &w.root, p));
    if paths.is_empty() {
        return;
    }
    let (app, id, w) = (app.clone(), id.to_string(), w.clone());
    tauri::async_runtime::spawn(async move {
        let asked = w.clone();
        let Some(((files, gone), turn)) = ask(&w.line, move || {
            let files: HashMap<PathBuf, String> = paths.iter().filter_map(|p| look(p).map(|sig| (p.clone(), sig))).collect();
            paths.retain(|p| !files.contains_key(p) && surely_gone(p));
            // Its disk is away, and its files with it.
            if !paths.is_empty() && !asked.there() {
                paths.clear();
            }
            (files, paths)
        })
        .await
        else {
            return;
        };
        if !gone.is_empty() {
            let _one = ONE.lock().await;
            // Its list has a new keeper, which finds this by itself.
            if !current(&id, &w) {
                return;
            }
            let mut left = vec![];
            for p in &gone {
                let key = p.to_string_lossy().into_owned();
                if w.known.lock().is_ok_and(|mut k| k.remove(&key).is_some()) {
                    left.push(Seen { path: key, sig: None, missed: false });
                }
            }
            if !left.is_empty() {
                let _ = super::fire_all(&app, &id, vec![], vec![], super::Mark::Files(left), false).await;
            }
        }
        drop(turn);
        settle(app, id, Arc::downgrade(&w), files, from).await;
    });
}

/// Run for these files, each once it is quiet. One that never is, is said once. They came after `from`.
async fn settle(app: AppHandle, id: String, w: Weak<Watch>, files: HashMap<PathBuf, String>, from: i64) {
    let db = app.state::<AppState>().db.clone();
    let (mut waiting, quiet) = {
        // Without a watch its list has a new keeper, or gets one, which finds these files by itself.
        let Some(w) = w.upgrade().filter(|w| !files.is_empty() && current(&id, w)) else { return };
        let asked = w.clone();
        let Some(((mine, keep), _turn)) = ask(&w.line, move || {
            let mine = asked.wait_for(files, from);
            let keep = asked.to_keep(&mine);
            (mine, keep)
        })
        .await
        else {
            return;
        };
        if !mine.is_empty() {
            let _one = ONE.lock().await;
            if !current(&id, &w) {
                return;
            }
            if let Err(e) = note(&db, &id, &keep).await {
                tracing::warn!("folder trigger {id}: {e}");
            }
        }
        (mine, w.debounce.max(Duration::from_secs(2)))
    };
    while !waiting.is_empty() {
        tokio::time::sleep(quiet).await;
        let Some(w) = w.upgrade().filter(|w| current(&id, w)) else { return };
        let (asked, db, of) = (w.clone(), db.clone(), id.clone());
        let sorted = ask(&w.line, move || {
            // Its disk is away, and its files with it: they are not gone.
            if !asked.there() {
                return (waiting, Default::default());
            }
            let had: Vec<PathBuf> = waiting.keys().cloned().collect();
            let quiet = asked.settled(&mut waiting);
            let (run, mut skip, mut seen) = tauri::async_runtime::block_on(sort_out(&db, &of, &asked, quiet));
            skip.extend(asked.still_written(&mut waiting));
            seen.extend(had.iter().filter(|p| !waiting.contains_key(*p)).map(|p| waits(p, None)));
            (waiting, (run, skip, seen))
        });
        let Some(((left, (run, skip, seen)), _turn)) = sorted.await else { return };
        waiting = left;
        if seen.is_empty() && skip.is_empty() {
            continue;
        }
        let _one = ONE.lock().await;
        if !current(&id, &w) {
            return;
        }
        if let Err(e) = super::fire_all(&app, &id, run, skip, super::Mark::Files(seen), false).await {
            tracing::warn!("folder trigger {id}: {e}");
        }
    }
}

/// In order of what a wrong answer costs: a run that sets itself off goes on for ever.
#[derive(Debug, PartialEq, PartialOrd)]
enum Whose {
    /// Somebody put it there.
    Theirs,
    /// A run was in the middle of something that may have made it.
    Unsure,
    /// A run of this trigger wrote it with a file tool.
    Own,
}

/// The ways to leave something going behind a command, in any of the shells: words, in small letters.
const LEAVES_GOING: &[&str] = &[
    "nohup", "setsid", "disown", "coproc", "daemonize", "tmux", "screen", "crontab", "launchctl", "systemd-run",
    "start", "saps", "start-process", "start-job", "sajb", "start-threadjob", "-asjob", "wmic", "schtasks", "start-scheduledtask", "register-scheduledtask",
];

/// Can what a call started go on after its answer? Then a file that comes later may still be its work.
fn outlives_its_answer(call: &crate::llm::types::FunctionCall) -> bool {
    match call.name.as_str() {
        "bash" => {
            let args: Value = serde_json::from_str(&call.arguments).unwrap_or_default();
            let c = ["&&", ">&", "&>"].iter().fold(args["command"].as_str().unwrap_or("&").to_string(), |c, amp| c.replace(amp, " "));
            c.contains('&') || c.to_lowercase().split(|ch: char| !(ch.is_alphanumeric() || "-_.".contains(ch))).any(|word| word.ends_with(".start") || LEAVES_GOING.contains(&word.trim_end_matches(".exe")))
        }
        // A program that `execute_code` starts is nobody's to stop, on any system.
        _ => true,
    }
}

/// The files a file tool was asked for (an `edit` can name several): is it one of them? None: its arguments can't be read.
fn is_for(call: &crate::llm::types::FunctionCall, path: &Path) -> Option<bool> {
    let args: Value = serde_json::from_str(&call.arguments).ok()?;
    let asked = crate::tools::filesystem::edit_groups(&args);
    let is = |asked: &Path| {
        // One that can't be placed (relative to a folder not known here, or gone since) is known by its name alone.
        asked.file_name() == path.file_name() && (!asked.is_absolute() || asked.canonicalize().map_or(true, |a| path.canonicalize().map_or(true, |p| a == p)))
    };
    if asked.iter().any(|(p, _)| is(Path::new(p))) {
        return Some(true);
    }
    asked.iter().all(|(p, _)| !p.is_empty()).then_some(false)
}

/// Who a file is from, by what the trigger's runs (and their sub-agents) were doing when it came. Every call is in its
/// chat before it begins, so this holds across a crash too.
async fn whose(db: &SqlitePool, id: &str, f: &Taken) -> AppResult<Whose> {
    let mut whose = Whose::Theirs;
    // Disks round: FAT to 2 s, some to 1 s, and the others may be a few ms behind the clock.
    let near = |t: i64| if t % 1000 == 0 { (t - 2000, t + 2000) } else { (t - 100, t + 100) };
    let times = f.before.iter().copied().chain([f.at]).chain((f.around > f.at).then_some(f.around)).map(near);
    // A server's clock may be off by any amount, so what this computer knows counts as well, and the surer "no" wins.
    for (from, to) in times.chain(f.heard) {
        let then = whose_at(db, id, f, from, to, super::closed()).await?;
        if then > whose {
            whose = then;
        }
    }
    Ok(whose)
}

/// How long a command that a crash left going may still make files. One that takes longer has its limit raised by hand.
const LEFT_GOING: i64 = 120_000;

/// The same, for a file that came between `from` and `to`. `shut`: when the app was last closed, from (0: not known) and to.
async fn whose_at(db: &SqlitePool, id: &str, f: &Taken, from: i64, to: i64, shut: (i64, i64)) -> AppResult<Whose> {
    let rows: Vec<(String, Option<String>, Option<String>, i64)> = sqlx::query_as(
        "WITH RECURSIVE going(log) AS (
            SELECT steps_log FROM trigger_runs WHERE trigger_id = ?1 AND status != 'skipped' AND fired_at <= ?2 AND COALESCE(finished_at, ?3) >= ?3
               AND (status != 'waiting' OR EXISTS (SELECT 1 FROM json_each(steps_log) e WHERE json_extract(e.value, '$.status') IN ('running', 'retrying')
                        OR COALESCE(json_extract(e.value, '$.at'), CASE WHEN json_extract(e.value, '$.status') IN ('waiting', 'cut_off') THEN ?3 END) >= ?3))),
         c(id) AS (SELECT chats.id FROM chats, going WHERE instr(going.log, chats.id) > 0 UNION SELECT k.id FROM chats k JOIN c ON k.parent_chat_id = c.id)
         SELECT m.chat_id, m.tool_calls, m.tool_call_id, m.created_at FROM messages m WHERE m.chat_id IN (SELECT id FROM c) AND (m.tool_calls IS NOT NULL OR m.tool_call_id IS NOT NULL)",
    )
    .bind(id)
    .bind(to)
    .bind(from)
    .fetch_all(db)
    .await?;
    let answered: HashMap<(&str, &str), i64> = rows.iter().filter_map(|(chat, _, call, at)| Some(((chat.as_str(), call.as_deref()?), *at))).collect();
    let mut whose = Whose::Theirs;
    for (chat, calls, _, began) in rows.iter().filter(|r| r.3 <= to) {
        for call in calls.as_deref().and_then(|c| serde_json::from_str::<Vec<crate::llm::types::ToolCall>>(c).ok()).unwrap_or_default() {
            let c = &call.function;
            if crate::plans::allowed_in_plan_mode(&c.name) {
                continue;
            }
            let end = answered.get(&(chat.as_str(), call.id.as_str())).copied();
            // Without an answer when the app closed: cut off then. It may be made again since the start (allowed only now, or
            // "Run it again"), as the same call with its old time, so it is over only for as long as the app was closed.
            let cut_off = shut.0 > 0 && *began <= shut.0 && end.is_none_or(|end| end >= shut.1);
            let over = |grace| end.is_some_and(|end| end + grace < from) || cut_off && shut.0 + LEFT_GOING + grace < from && to < shut.1;
            if matches!(c.name.as_str(), "write" | "edit" | "create_folder" | "delete_file") {
                // A later save of the same file is somebody else's. A few seconds: another computer's clock on a network disk.
                if over(5000) {
                    continue;
                }
                match is_for(c, &f.path) {
                    // In a longer time somebody else may have saved it too.
                    Some(true) if to - from <= 10_000 => return Ok(Whose::Own),
                    Some(false) => {}
                    _ => whose = Whose::Unsure,
                }
                continue;
            }
            if !over(0) || outlives_its_answer(c) {
                whose = Whose::Unsure;
            }
        }
    }
    Ok(whose)
}

/// Compare the folder with the kept list, and run for what is new once it has stopped changing. The first look is at
/// what came before the watch: the newest few, the rest named in one line of the history. Later ones find what the
/// watch was not told of.
async fn compare(app: AppHandle, id: String, w: Weak<Watch>) {
    let (new, from) = {
        let Some(w) = w.upgrade() else { return };
        let (from, asked) = (w.found_since(), w.clone());
        let Some(((new, gone), _turn)) = ask(&w.line, move || asked.compared()).await else { return };
        if !gone.is_empty() {
            let _one = ONE.lock().await;
            // One back since is dealt with as it is now.
            let gone: Vec<Seen> = gone.into_iter().filter(|s| !w.knows(Path::new(&s.path))).collect();
            if current(&id, &w) {
                let _ = super::fire_all(&app, &id, vec![], vec![], super::Mark::Files(gone), false).await;
            }
        }
        (new, from)
    };
    settle(app, id, w, new, from).await;
}

/// Which of these files to run for (newest first), what to say about the others, and the marks that all of them are
/// dealt with. Of those that came while nobody was watching it runs for as many as there is room for.
async fn sort_out(db: &SqlitePool, id: &str, w: &Watch, files: Vec<(PathBuf, (i64, i64))>) -> (Vec<super::Happened>, Vec<(super::Happened, String)>, Vec<Seen>) {
    let mut taken: Vec<Taken> = files.iter().filter_map(|(p, heard)| w.take(p, *heard)).collect();
    taken.sort_by_key(|f| std::cmp::Reverse(f.around));
    let (mut run, mut skip, mut names, mut seen) = (vec![], vec![], vec![], vec![]);
    for f in taken {
        asks(&f.path);
        let unseen = w.unseen(&f.path, f.at);
        w.dealt_with(&f.path);
        // Not known: said, rather than let go.
        let whose = if f.fires { whose(db, id, &f).await.unwrap_or(Whose::Unsure) } else { Whose::Own };
        let missed = whose == Whose::Unsure && f.created;
        let what = f.happened(&w.root, if unseen { w.gap.why } else { "" });
        match whose {
            Whose::Unsure if !f.missed => skip.push((what, UNSURE.to_string())),
            Whose::Theirs if !unseen => run.push(what),
            Whose::Theirs if w.room.load(Ordering::Relaxed) > 0 => {
                w.room.fetch_sub(1, Ordering::Relaxed);
                run.push(what);
            }
            // With catching up off, what came while the app was closed is let go; that a folder was away is news.
            Whose::Theirs if w.most > 0 || w.gap.why == Gap::AWAY => names.push(shown(&f.path)),
            _ => {}
        }
        if missed {
            w.let_by(&f.path);
        }
        seen.push(f.seen(missed));
    }
    if !names.is_empty() {
        skip.push(super::left_out(names, w.most, w.gap.why));
    }
    (run, skip, seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_as_people_write_it() {
        let f = Taken { path: PathBuf::from(r"\\?\C:\Scans\a.pdf"), sig: String::new(), at: 0, around: 0, before: vec![], heard: None, created: true, missed: false, fires: true };
        let (said, event) = f.happened(Path::new(r"\\?\UNC\nas\Scans"), "");
        assert_eq!(said, r"a file was created: C:\Scans\a.pdf");
        assert_eq!((event["path"].as_str(), event["folder"].as_str()), (Some(r"C:\Scans\a.pdf"), Some(r"\\nas\Scans")));
    }

    #[test]
    fn patterns_match_names_and_skip_hidden_files() {
        let root = Path::new("/scans");
        let set = globs(&["*.pdf".into(), "in/**/*.png".into()]);
        assert!(wanted(&set, root, Path::new("/scans/a.pdf")));
        assert!(wanted(&set, root, Path::new("/scans/in/x/b.png")));
        assert!(!wanted(&set, root, Path::new("/scans/a.txt")));
        assert!(!wanted(&set, root, Path::new("/scans/.a.pdf")), "editor temp files");
    }

    #[cfg(unix)]
    #[test]
    fn links_that_go_in_a_circle_are_followed_once_and_other_links_as_ever() {
        use std::os::unix::fs::symlink;
        let (dir, far) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (root, away) = (dir.path().canonicalize().unwrap(), far.path().canonicalize().unwrap());
        for d in ["a/deep", "b"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::create_dir(away.join("in")).unwrap();
        for f in [root.join("a/deep/1.pdf"), root.join("b/2.pdf"), away.join("in/3.pdf")] {
            std::fs::write(f, "x").unwrap();
        }
        // Folders linked in: one from elsewhere, and one of its own twice.
        symlink(&away, root.join("far")).unwrap();
        symlink(root.join("a"), root.join("b/again")).unwrap();
        symlink("a/deep", root.join("short")).unwrap();
        let set = globs(&["*.pdf".into()]);
        let list = |set: &GlobSet| {
            let mut l: Vec<_> = list_files(&root, true, set).unwrap().iter().map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().into_owned()).collect();
            l.sort();
            l
        };
        let all = ["a/deep/1.pdf", "b/2.pdf", "b/again/deep/1.pdf", "far/in/3.pdf", "short/1.pdf"];
        assert_eq!(list(&set), all);
        // Back to the folder itself, to one above it, from the linked one back here, and two that point at each other.
        symlink(&root, root.join("a/up")).unwrap();
        symlink("..", root.join("a/deep/up")).unwrap();
        symlink(&root, away.join("in/back")).unwrap();
        symlink(root.join("b"), root.join("a/to-b")).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let (r, none) = (root.clone(), globs(&["*.nothing".into()]));
        std::thread::spawn(move || tx.send(list_files(&r, true, &none).map(|l| l.len())));
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).expect("it ends").unwrap(), 0);
        let now = list(&set);
        assert!(all.iter().all(|f| now.iter().any(|n| n == f)) && now.len() < 20, "{now:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_for_a_moment_is_not_gone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (sub, file) = (dir.path().join("in"), dir.path().join("in/a.txt"));
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(&file, "x").unwrap();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o000)).unwrap();
        let shut = surely_gone(&file);
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!shut && !surely_gone(&file));
        std::fs::remove_file(&file).unwrap();
        assert!(surely_gone(&file));
        let me = include_str!("folder.rs");
        assert!(!me[..me.find("mod tests").unwrap()].contains("!p.exists()"), "what the watch says goes through it too");
    }

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO triggers (id, name, kind, prompt, config, created_at, updated_at) VALUES ('t', 'T', 'folder', 'p', '{}', 1, 1)").execute(&db).await.unwrap();
        db
    }

    /// A watch made after the app was closed from `from` until now.
    fn after_closing(config: &str, most: i64, from: i64) -> Watch {
        Watch { gap: Gap { from, to: crate::commands::now_ts() + 1000, why: " while MultiZone was closed" }, ..Watch::new(config, most).unwrap() }
    }

    const NOW: (i64, i64) = (0, 0);

    fn files(m: HashMap<PathBuf, String>) -> Vec<(PathBuf, (i64, i64))> {
        m.into_keys().map(|p| (p, NOW)).collect()
    }

    /// Give a file a time of change long ago, as one in a folder that is moved in whole has. (Its own ctime can't be set.)
    fn taken(path: PathBuf, at: i64, around: i64) -> Taken {
        Taken { sig: look(&path).unwrap_or_default(), path, at, around, before: vec![], heard: None, created: true, missed: false, fires: true }
    }

    async fn keep(db: &SqlitePool, seen: &[Seen]) {
        let mut tx = db.begin_with(crate::db::WRITE).await.unwrap();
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
        assert_eq!(recall(&db, &t.id, &w).await.unwrap(), Kept::No, "a new one has no list yet");
        list_anew(&db, &t.id, &w.scope, w.start_list().unwrap()).await.unwrap();
        assert!(w.differs().unwrap().0.is_empty());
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
        assert_eq!(recall(&db, "t", &w).await.unwrap(), Kept::No);
        list_anew(&db, "t", &w.scope, w.start_list().unwrap()).await.unwrap();
        assert!(w.differs().unwrap().0.is_empty(), "what was there when it was made is not news");

        put("old.txt", "changed");
        put("no.pdf", "changed");
        std::fs::remove_file(dir.path().join("gone.txt")).unwrap();
        for n in ["n1.txt", "n2.txt", "n3.txt"] {
            put(n, "new");
        }
        let w = after_closing(&config, 2, 0);
        assert_eq!(recall(&db, "t", &w).await.unwrap(), Kept::Yes);
        let (new, gone) = w.compared();
        assert_eq!(names(&new), ["n1.txt", "n2.txt", "n3.txt", "old.txt"]);
        assert_eq!(gone.len(), 1);
        keep(&db, &gone).await;
        let (run, skip, seen) = sort_out(&db, "t", &w, files(new)).await;
        assert_eq!((run.len(), skip.len(), seen.len(), w.room.load(Ordering::Relaxed)), (2, 1, 4, 0));
        assert!(run[0].0.contains("while MultiZone was closed"), "{}", run[0].0);
        assert!(skip[0].0 .0.starts_with("2 more came"), "{skip:?}");
        assert!(w.take(&w.root.join("n1.txt"), NOW).is_none(), "the watch brings the same file: dealt with");
        keep(&db, &seen).await;

        let w = Watch::new(&config, 2).unwrap();
        assert_eq!(recall(&db, "t", &w).await.unwrap(), Kept::Yes);
        assert!(w.differs().unwrap().0.is_empty(), "and at the next start too");
        put("gone.txt", "1");
        assert!(w.take(&w.root.join("gone.txt"), NOW).unwrap().created, "dropped again after it was taken away");

        let other = Watch::new(&json!({ "path": dir.path(), "globs": ["*"] }).to_string(), 2).unwrap();
        assert_eq!(recall(&db, "t", &other).await.unwrap(), Kept::No, "other settings start a list of their own");
    }

    /// Without catching up, what landed just before the app ended still runs; what landed while it was closed is let go.
    #[tokio::test]
    async fn what_came_while_up_is_not_lost_with_the_app() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        std::fs::write(dir.path().join("up.txt"), "x").unwrap();
        let up = touched(&dir.path().join("up.txt"));
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(dir.path().join("shut.txt"), "x").unwrap();
        let w = after_closing(&json!({ "path": dir.path() }).to_string(), 0, up);
        let (run, skip, seen) = sort_out(&db, "t", &w, files(w.compared().0)).await;
        assert_eq!((run.len(), skip.len(), seen.len()), (1, 0, 2));
        assert!(run[0].0.ends_with("up.txt") && !run[0].0.contains("closed"), "{}", run[0].0);
        assert!(w.differs().unwrap().0.is_empty(), "both are dealt with");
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
            let at = touched(&dir.path().join(n));
            let (db, f) = (db.clone(), taken(dir.path().join(n), at, at));
            async move { whose(&db, "t", &f).await.unwrap() }
        };
        call("c", "write", json!({ "path": "/x/by-write.txt" }), -3, Some(-2)).await;
        assert_eq!((who("by-write.txt").await, who("by-hand.txt").await), (Whose::Own, Whose::Theirs));
        call("sub", "bash", json!({ "command": "make" }), -9, None).await;
        assert_eq!(who("mid-command.txt").await, Whose::Unsure, "a sub-agent's command was going");
        call("c", "bash", json!({ "command": "make 2>&1 && ls" }), -9, Some(-5)).await;
        assert_eq!(who("by-hand.txt").await, Whose::Theirs, "it was over");
        call("c", "bash", json!({ "command": "sleep 9 && make &" }), -9, Some(-5)).await;
        assert_eq!(who("behind.txt").await, Whose::Unsure, "one left going behind it");
        call("c", "read", json!({ "path": "/x/by-hand.txt" }), -9, None).await;
        assert_eq!(who("by-hand.txt").await, Whose::Theirs, "reading makes nothing");
        // It asks since a while ago; on its other path a step is still at work, or none is.
        for (other, says) in [("running", Whose::Unsure), ("done", Whose::Theirs)] {
            let log = json!([{ "status": "done", "chatId": "c", "at": 1 }, { "status": other, "at": 2 }, { "status": "waiting", "at": 3 }, { "status": "later" }]);
            sqlx::query("UPDATE trigger_runs SET status = 'waiting', steps_log = ?1").bind(log.to_string()).execute(&db).await.unwrap();
            call("c", "bash", json!({ "command": "make" }), -9, None).await;
            assert_eq!(who("by-hand.txt").await, says, "{other}");
        }
        sqlx::query("UPDATE trigger_runs SET status = 'running', finished_at = fired_at + 1").execute(&db).await.unwrap();
        assert_eq!(who("by-hand.txt").await, Whose::Theirs, "the run was over");

        sqlx::query("UPDATE trigger_runs SET finished_at = NULL").execute(&db).await.unwrap();
        let (run, skip, _) = sort_out(&db, "t", &w, vec![(w.root.join("mid-command.txt"), NOW)]).await;
        assert_eq!((run.len(), skip.len(), &skip[0].1[..]), (0, 1, UNSURE));
        assert!(w.take(&w.root.join("mid-command.txt"), NOW).is_none(), "not new until it is saved again");
        std::fs::write(dir.path().join("mid-command.txt"), "saved again").unwrap();
        assert!(w.take(&w.root.join("mid-command.txt"), NOW).unwrap().created);

        // One that was there and changed under a command is said too, and is no new file the next time.
        let w = Watch::new(&json!({ "path": dir.path() }).to_string(), 5).unwrap();
        w.start_list().unwrap();
        std::fs::write(dir.path().join("by-hand.txt"), "changed").unwrap();
        let (run, skip, seen) = sort_out(&db, "t", &w, vec![(w.root.join("by-hand.txt"), NOW)]).await;
        assert_eq!((run.len(), skip.len(), seen[0].missed), (0, 1, false), "{skip:?}");

        // A folder of old files moved in by the command: only the folder says when.
        call("c", "bash", json!({ "command": "mv /x/old in/" }), -9, None).await;
        assert_eq!(whose(&db, "t", &taken(dir.path().join("sub/a.txt"), now - 3_600_000, now)).await.unwrap(), Whose::Unsure);
        // The name alone is not the file: another folder's, or a word in what is written.
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/by-hand.txt"), "x").unwrap();
        for args in [json!({ "path": dir.path().join("sub/by-hand.txt"), "content": "x" }), json!({ "path": "notes.md", "content": "see by-hand.txt" })] {
            call("c", "write", args, -3, Some(-2)).await;
            assert_eq!(who("by-hand.txt").await, Whose::Theirs);
        }
        for path in [json!(dir.path().join("by-hand.txt")), json!("by-hand.txt")] {
            call("c", "write", json!({ "path": path, "content": "" }), -3, Some(-2)).await;
            assert_eq!(who("by-hand.txt").await, Whose::Own);
        }
        // One edit call that changes two files is each one's.
        call("c", "edit", json!({ "path": "a.txt", "edits": [{ "old_text": "x", "new_text": "y" }, { "path": "by-hand.txt", "old_text": "x", "new_text": "y" }] }), -3, Some(-2)).await;
        assert_eq!((who("by-hand.txt").await, who("behind.txt").await), (Whose::Own, Whose::Theirs));
        // Saved again a while after the run wrote it, with the run still going: that is somebody else.
        call("c", "write", json!({ "path": "by-hand.txt", "content": "" }), -20, Some(-19)).await;
        assert_eq!(who("by-hand.txt").await, Whose::Theirs);
    }

    /// Written by a run's command, then tagged or taken up by a sync client once the command is over: only its time of
    /// change moves.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_a_run_made_is_not_somebodys_for_being_tagged() {
        use std::os::unix::fs::PermissionsExt;
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let w = Watch::new(&json!({ "path": dir.path() }).to_string(), 0).unwrap();
        let now = crate::commands::now_ts();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, steps_log) VALUES ('r', 't', ?1, 's', 'running', '[{\"chatId\":\"c\"}]')").bind(now - 60_000).execute(&db).await.unwrap();
        let calls = json!([{ "id": "k", "type": "function", "function": { "name": "bash", "arguments": "{\"command\":\"make\"}" } }]);
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, created_at) VALUES ('m', 'c', 'assistant', '[]', ?1, ?2)").bind(calls.to_string()).bind(now - 9000).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_call_id, created_at) VALUES ('m2', 'c', 'tool', '[]', 'k', ?1)").bind(now - 5000).execute(&db).await.unwrap();
        let ago = |s| std::time::SystemTime::now() - Duration::from_secs(s);
        for (n, written) in [("out.txt", 7), ("dropped.txt", 3), ("old.txt", 86_400)] {
            let f = std::fs::File::create(dir.path().join(n)).unwrap();
            f.set_modified(ago(written)).unwrap();
            f.set_permissions(std::fs::Permissions::from_mode(0o640)).unwrap();
        }
        let mut whose = vec![];
        for n in ["out.txt", "dropped.txt", "old.txt"] {
            whose.push(super::whose(&db, "t", &w.take(&w.root.join(n), NOW).unwrap()).await.unwrap());
        }
        assert_eq!(whose, [Whose::Unsure, Whose::Theirs, Whose::Theirs]);
    }

    /// A copy that the system tells of at its first byte only: nothing is run for half of it.
    #[test]
    fn a_file_is_waited_for_until_it_is_quiet() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let w = Watch::new(&json!({ "path": dir.path(), "events": ["created"] }).to_string(), 0).unwrap();
        let p = w.root.join("slow.txt");
        let mut f = std::fs::File::create(&p).unwrap();
        let mut waiting = HashMap::from([(p.clone(), Growing::new(5, look(&p).unwrap()))]);
        for _ in 0..3 {
            f.write_all(b"more").unwrap();
            assert!(w.settled(&mut waiting).is_empty() && w.settling.lock().unwrap().contains(&p));
        }
        assert!(w.still_written(&mut waiting).is_empty());
        waiting.get_mut(&p).unwrap().began -= LONG;
        let said = w.still_written(&mut waiting);
        assert_eq!(said[0].1, "slow.txt is still being written. It runs once it is quiet.");
        assert!(said.len() == 1 && w.still_written(&mut waiting).is_empty(), "once");
        drop(f);
        let quiet = w.settled(&mut waiting);
        assert!(quiet.len() == 1 && quiet[0].0 == p && quiet[0].1 .0 == 5 && crate::commands::now_ts() - quiet[0].1 .1 < 5000, "{quiet:?}");
        assert!(waiting.is_empty() && w.settling.lock().unwrap().is_empty());

        // On this automation a change to a file that was there is no news, however long it takes.
        w.take(&p, NOW).unwrap();
        let mut log = HashMap::from([(p.clone(), Growing { began: Instant::now() - LONG, ..Growing::new(5, "other".into()) })]);
        assert!(w.settled(&mut log).is_empty() && w.still_written(&mut log).is_empty());
    }

    /// A disk that is unmounted and leaves its empty folder: its files are not gone, and not new when it is back.
    #[tokio::test]
    async fn a_disk_that_leaves_its_folder_takes_nothing_with_it() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let (path, disk) = (dir.path().join("nas"), dir.path().join("elsewhere"));
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("a.txt"), "x").unwrap();
        let config = json!({ "path": path }).to_string();
        let w = Watch::new(&config, 5).unwrap();
        assert!(w.own_disk && w.scope.ends_with(" here\"]"), "{}", w.scope);
        // As on another disk.
        list_anew(&db, "t", &w.scope.replace(HERE, ""), w.start_list().unwrap()).await.unwrap();

        std::fs::rename(&path, &disk).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::create_dir(&path).unwrap();
        assert!(!w.there());
        let (new, gone) = w.compared();
        assert!(new.is_empty() && gone.is_empty(), "{} gone", gone.len());
        let point = Watch::new(&config, 5).unwrap();
        assert_eq!((recall(&db, "t", &point).await.unwrap(), point.start_list().unwrap().len()), (Kept::OfAnother, 0), "so its list is kept");

        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&disk, &path).unwrap();
        std::fs::write(path.join("b.txt"), "x").unwrap();
        let w = Watch::new(&config, 5).unwrap();
        assert_eq!(recall(&db, "t", &w).await.unwrap(), Kept::Yes);
        assert_eq!(files(w.compared().0), [(w.root.join("b.txt"), NOW)]);
    }

    /// Its own folder deleted and made again, on the disk the system is on: no disk is away, so its list is of no use.
    #[tokio::test]
    async fn a_folder_made_again_starts_a_list_of_its_own() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let path = dir.path().join("in");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("a.txt"), "x").unwrap();
        let config = json!({ "path": path }).to_string();
        let w = Watch::new(&config, 5).unwrap();
        list_anew(&db, "t", &w.scope, w.start_list().unwrap()).await.unwrap();
        std::fs::remove_dir_all(&path).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::create_dir(&path).unwrap();
        let again = Watch::new(&config, 5).unwrap();
        assert!(!w.there());
        assert_eq!(recall(&db, "t", &again).await.unwrap(), Kept::No);
        // The same on a disk that is there now, whichever it was.
        list_anew(&db, "t", &w.scope.replace(HERE, ""), vec![Seen { path: "/x".into(), sig: Some("1".into()), missed: false }]).await.unwrap();
        assert_eq!(recall(&db, "t", &Watch { own_disk: false, ..again }).await.unwrap(), Kept::No);
    }

    /// Still being copied when the app ends, and whole while it is closed: it came while the app was up, so it runs, with
    /// catching up off as well.
    #[tokio::test]
    async fn a_file_waited_for_when_the_app_ends_still_runs() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let config = json!({ "path": dir.path() }).to_string();
        let put = |n: &str, text: &str| std::fs::write(dir.path().join(n), text).unwrap();
        let waiting_rows = || async { sqlx::query_scalar::<_, i64>("SELECT count(*) FROM trigger_files WHERE path LIKE '?%'").fetch_one(&db).await.unwrap() };
        put("log.txt", "1");
        let w = Watch::new(&config, 0).unwrap();
        list_anew(&db, "t", &w.scope, w.start_list().unwrap()).await.unwrap();
        for n in ["copy.txt", "log.txt", "gone.txt"] {
            put(n, "ha");
        }
        let found = w.compared().0;
        let from = crate::commands::now_ts() - 3000;
        let waiting = w.wait_for(found, from);
        assert_eq!(waiting.len(), 3);
        assert!(w.wait_for(waiting.iter().map(|(p, g)| (p.clone(), g.sig.clone())).collect(), from).is_empty(), "each by one");
        keep(&db, &w.to_keep(&waiting)).await;

        // Closed. The copy goes on, and another file comes.
        std::fs::remove_file(dir.path().join("gone.txt")).unwrap();
        for n in ["copy.txt", "log.txt", "shut.txt"] {
            put(n, "half and whole");
        }
        // Settings that were changed since start another list, and lose none of it either.
        for (config, kept) in [(config.clone(), Kept::Yes), (json!({ "path": dir.path(), "globs": ["*.txt"] }).to_string(), Kept::No)] {
            let w = after_closing(&config, 0, 1);
            assert_eq!(recall(&db, "t", &w).await.unwrap(), kept);
            if kept == Kept::No {
                assert_eq!(w.start_list().unwrap().iter().filter(|s| s.path.ends_with("shut.txt")).count(), 1);
            }
            let (new, gone) = w.compared();
            assert!(gone.len() == 1 && gone[0].path.starts_with('?') && gone[0].path.ends_with("gone.txt"));
            let waiting = w.wait_for(new, from + 999);
            assert!(waiting.iter().all(|(p, g)| p.ends_with("shut.txt") || g.from == from), "since when it was first heard of");
            assert_eq!(w.to_keep(&waiting).len(), 2, "what came while closed is not kept as if it had come before");
            let (run, skip, _) = sort_out(&db, "t", &w, files(waiting.into_iter().map(|(p, g)| (p, g.sig)).collect())).await;
            let mut run: Vec<_> = run.into_iter().map(|r| format!("{} {}", r.1["name"].as_str().unwrap(), r.1["change"].as_str().unwrap())).collect();
            run.sort();
            assert_eq!((run, skip.len()), (vec!["copy.txt created".to_string(), "log.txt changed".to_string()], 0));
        }
        assert_eq!(waiting_rows().await, 3);
        keep(&db, &["copy.txt", "log.txt", "gone.txt"].map(|n| waits(&w.root.join(n), None))).await;
        assert_eq!(waiting_rows().await, 0);
    }

    /// The first look doesn't work: what came while the app was closed is still that, not news, once one does.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_first_look_that_fails_is_done_again() {
        use std::os::unix::fs::PermissionsExt;
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let may = |mode| std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        let w = after_closing(&json!({ "path": dir.path() }).to_string(), 0, 1);
        std::fs::write(dir.path().join("shut.txt"), "x").unwrap();
        may(0o000);
        let found = w.compared();
        may(0o700);
        assert!(found.0.is_empty() && w.late.lock().unwrap().is_none());
        assert!(sort_out(&db, "t", &w, files(w.compared().0)).await.0.is_empty());

        // And when the folder couldn't be watched at first.
        let closed = Gap { from: 10, to: 20, why: "" };
        not_watched("fails", closed);
        not_watched("fails", Gap::NONE);
        assert_eq!(away("fails").unwrap().from, 10);
        back("fails");
    }

    /// A file on a server has times by the server's clock, and some disks round them: the run's own file never counts as
    /// somebody's for that, or it would set itself off for ever.
    #[tokio::test]
    async fn a_runs_own_file_is_its_own_whatever_the_clock_of_its_disk_says() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        // On no whole second, so that only the times below are rounded.
        let now = crate::commands::now_ts() / 2000 * 2000 + 777;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, steps_log) VALUES ('r', 't', ?1, 's', 'running', '[{\"chatId\":\"c\"}]')").bind(now - 1_000).execute(&db).await.unwrap();
        let did = |tool: &'static str, args: Value| {
            let db = db.clone();
            async move {
                sqlx::query("DELETE FROM messages").execute(&db).await.unwrap();
                let calls = json!([{ "id": "k", "type": "function", "function": { "name": tool, "arguments": args.to_string() } }]);
                sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, created_at) VALUES ('m', 'c', 'assistant', '[]', ?1, ?2)").bind(calls.to_string()).bind(now).execute(&db).await.unwrap();
                sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_call_id, created_at) VALUES ('m2', 'c', 'tool', '[]', 'k', ?1)").bind(now + 5).execute(&db).await.unwrap();
            }
        };
        let file = |at: i64, heard| Taken { heard, ..taken(dir.path().join("out.txt"), at, at) };
        let soon = Some((now - 1_000, now + 4_000));
        for (tool, args, its) in [("write", json!({ "path": dir.path().join("out.txt"), "content": "" }), Whose::Own), ("bash", json!({ "command": "make" }), Whose::Unsure)] {
            did(tool, args).await;
            for off in [-86_400_000, -3_600_000, -1_000, -20, 0, 6_000, 3_600_000] {
                assert_eq!(whose(&db, "t", &file(now + 3 + off, soon)).await.unwrap(), its, "{tool}, a clock {off} ms off");
            }
            for rounded in [now / 2000 * 2000, now / 2000 * 2000 + 2000] {
                assert_eq!(whose(&db, "t", &file(rounded, None)).await.unwrap(), its, "{tool}, rounded to 2 s");
            }
            assert_eq!(whose(&db, "t", &file(now + 60_000, Some((now + 58_000, now + 62_000)))).await.unwrap(), Whose::Theirs, "{tool}, a minute later");
            assert_eq!(whose(&db, "t", &file(now + 60_000, Some((now - 200_000, now + 62_000)))).await.unwrap(), Whose::Unsure, "{tool}, found by a look");
        }
        // Which of the two holds comes from where the folder is.
        std::fs::write(dir.path().join("out.txt"), "x").unwrap();
        for own_disk in [true, false] {
            let w = Watch { own_disk, ..Watch::new(&json!({ "path": dir.path() }).to_string(), 0).unwrap() };
            assert_eq!(w.take(&w.root.join("out.txt"), (1, 2)).unwrap().heard, (!own_disk).then_some((1, 2)));
        }
    }

    /// A command that ended shortly before the app did says nothing about the many files that came on another disk after that.
    #[tokio::test]
    async fn a_command_before_a_close_leaves_what_came_after_it_in_no_doubt() {
        let db = db().await;
        let from = crate::commands::now_ts() - 5000;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, finished_at, source, status, steps_log) VALUES ('r', 't', ?1, ?2, 's', 'done', '[{\"chatId\":\"c\"}]')").bind(from - 60_000).bind(from - 1000).execute(&db).await.unwrap();
        let calls = json!([{ "id": "k", "type": "function", "function": { "name": "bash", "arguments": "{\"command\":\"make\"}" } }]);
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, created_at) VALUES ('m', 'c', 'assistant', '[]', ?1, ?2)").bind(calls.to_string()).bind(from - 9000).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_call_id, created_at) VALUES ('m2', 'c', 'tool', '[]', 'k', ?1)").bind(from - 3000).execute(&db).await.unwrap();
        assert_eq!(super::super::closed().0, 0, "no sign of when the app was last up");
        for since in [from, 0] {
            for (most, runs, lines) in [(5, 5, 1), (0, 0, 0)] {
                let dir = tempfile::tempdir().unwrap();
                for i in 0..40 {
                    std::fs::write(dir.path().join(format!("{i}.txt")), "x").unwrap();
                }
                let w = Watch { own_disk: false, ..after_closing(&json!({ "path": dir.path() }).to_string(), most, since) };
                let since = w.found_since();
                let mut waiting = w.wait_for(w.compared().0, since);
                let (run, skip, seen) = sort_out(&db, "t", &w, w.settled(&mut waiting)).await;
                assert_eq!((run.len(), skip.len(), seen.len()), (runs, lines, 40), "catching up on {most}, closed since {since}");
                assert!(w.found_since() > from - 5000, "later looks go on from this one");
            }
        }
    }

    /// A command that a close cut off had its end then: what comes hours later, still closed, is not its work.
    #[tokio::test]
    async fn a_cut_off_command_is_over_soon_after_the_close() {
        let db = db().await;
        let (shut, back) = (1_000_000_000, 1_030_000_000);
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, steps_log) VALUES ('r', 't', ?1, 's', 'running', '[{\"chatId\":\"c\"}]')").bind(shut - 60_000).execute(&db).await.unwrap();
        let calls = json!([{ "id": "k", "type": "function", "function": { "name": "bash", "arguments": "{\"command\":\"make\"}" } }]);
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, created_at) VALUES ('m', 'c', 'assistant', '[]', ?1, ?2)").bind(calls.to_string()).bind(shut - 9000).execute(&db).await.unwrap();
        let f = taken("/x/a.txt".into(), 0, 0);
        let at = |t: i64, shut| { let (db, f) = (&db, &f); async move { whose_at(db, "t", f, t - 100, t + 100, shut).await.unwrap() } };
        for answered in [false, true] {
            if answered { // the run was carried on, and told that it was cut off
                sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_call_id, created_at) VALUES ('m2', 'c', 'tool', '[]', 'k', ?1)").bind(back + 3000).execute(&db).await.unwrap();
            }
            assert_eq!(at(shut + 14_400_000, (shut, back)).await, Whose::Theirs);
            assert_eq!((at(shut + 20_000, (shut, back)).await, at(shut - 5000, (shut, back)).await), (Whose::Unsure, Whose::Unsure));
            assert_eq!(at(shut + 14_400_000, (0, back)).await, Whose::Unsure, "not known when");
        }
        // Made again after the start, under its old time: allowed only then, or told to run again.
        for (tool, args, its) in [("bash", json!({ "command": "make" }), Whose::Unsure), ("write", json!({ "path": "/x/a.txt", "content": "" }), Whose::Own)] {
            let calls = json!([{ "id": "k", "type": "function", "function": { "name": tool, "arguments": args.to_string() } }]);
            sqlx::query("UPDATE messages SET tool_calls = ?1 WHERE id = 'm'").bind(calls.to_string()).execute(&db).await.unwrap();
            sqlx::query("DELETE FROM messages WHERE id = 'm2'").execute(&db).await.unwrap();
            assert_eq!(at(back + 600_000, (shut, back)).await, its, "{tool}: not answered yet");
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_call_id, created_at) VALUES ('m2', 'c', 'tool', '[]', 'k', ?1)").bind(back + 600_050).execute(&db).await.unwrap();
            assert_eq!(at(back + 600_000, (shut, back)).await, its, "{tool}: made ten minutes after the start");
            assert_eq!(at(back + 700_000, (shut, back)).await, Whose::Theirs, "{tool}: over");
            assert_eq!(at(shut + 14_400_000, (shut, back)).await, Whose::Theirs, "{tool}: while closed");
        }
    }

    fn hang(dir: &Path, on: bool) {
        let mark = dir.canonicalize().unwrap().with_extension("hangs");
        if on { std::fs::write(mark, "").unwrap() } else { std::fs::remove_file(mark).unwrap() }
    }

    /// A drive that doesn't answer: the other automations go on, no second thread waits for it, and an answer that comes after
    /// the automation was changed counts for nothing.
    #[tokio::test]
    async fn a_drive_that_does_not_answer_holds_up_its_own_automation_alone() {
        let (slow, good) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let of = |d: &Path| json!({ "path": d.canonicalize().unwrap() }).to_string();
        let row = |id: &str, d: &Path| (id.to_string(), of(d), 5);
        let soon = Duration::from_secs(5);
        let new: HashMap<_, _> = follow(vec![row("slow", slow.path()), row("good", good.path())]).into_iter().collect();
        assert!(new.len() == 2 && follow(vec![row("slow", slow.path()), row("good", good.path())]).is_empty(), "those that stay as they are are left alone");
        for (id, k) in &new {
            let watch = Arc::new(Watch::new(&k.made_for.0, 5).unwrap());
            *k.on.lock().unwrap() = Some(On { watch: watch.clone(), _debouncer: new_debouncer(Duration::from_secs(1), |_| {}).unwrap() });
            assert!(current(id, &watch));
        }
        let (k, w) = (new["slow"].clone(), new["slow"].watch().unwrap());
        hang(slow.path(), true);
        let looks = Arc::new(AtomicUsize::new(0));
        let look = |line: Arc<Line>| { let (w, n) = (w.clone(), looks.clone()); async move { ask(&line, move || { n.fetch_add(1, Ordering::Relaxed); w.there() }).await.map(|(there, _)| there) } };
        let waits = tokio::spawn(look(k.line.clone()));
        tokio::time::sleep(Duration::from_millis(200)).await;
        let g = new["good"].watch().unwrap();
        assert!(tokio::time::timeout(soon, ask(&new["good"].line, move || g.there())).await.expect("the other one answers").unwrap().0);

        // Its page says so after a while.
        assert_eq!(k.silent_since(), None);
        k.line.heard.fetch_sub(20_000, Ordering::Relaxed);
        assert!(no_answer(k.silent_since().unwrap(), true).starts_with(NO_ANSWER) && new["good"].silent_since().is_none());

        // Paused and resumed: the same drive isn't asked a second time while the first still waits.
        assert!(follow(vec![row("good", good.path())]).is_empty() && !current("slow", &w) && !k.is_current("slow"));
        let again = follow(vec![row("slow", slow.path()), row("good", good.path())]).remove(0).1;
        assert!(again.silent_since().is_some(), "and is known not to answer");
        let second = tokio::spawn(look(again.line.clone()));
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(looks.load(Ordering::Relaxed), 1);
        // Another folder starts at once.
        let moved = follow(vec![row("slow", good.path()), row("good", good.path())]).remove(0).1;
        assert!(!again.is_current("slow") && moved.is_current("slow"));
        assert!(tokio::time::timeout(soon, ask(&moved.line, || ())).await.is_ok());

        assert!(!waits.is_finished() && !second.is_finished());
        hang(slow.path(), false);
        assert_eq!((tokio::time::timeout(soon, waits).await.unwrap().unwrap(), tokio::time::timeout(soon, second).await.unwrap().unwrap()), (Some(true), Some(true)));
        assert!(!current("slow", &w), "what it saw is thrown away");
        assert!(k.silent_since().is_none() && again.silent_since().is_none());
        follow(vec![]);
    }

    /// Whoever saves an automation doesn't wait for its drive.
    #[tokio::test]
    async fn saving_does_not_wait_for_a_drive() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        let input = |id: Option<&str>, path: &Path, prompt: &str| crate::triggers::TriggerInput { id: id.map(String::from), kind: "folder".into(), prompt: prompt.into(), config: Some(json!({ "path": path })), ..Default::default() };
        let path = dir.path().canonicalize().unwrap();
        hang(&path, true);
        let saved = tokio::time::timeout(Duration::from_secs(5), crate::triggers::upsert(&db, input(None, &path, "a"))).await.expect("saved at once").unwrap();
        hang(&path, false);
        let e = crate::triggers::upsert(&db, input(None, &path.join("no"), "a")).await.unwrap_err();
        assert!(e.to_string().contains("is not a folder"), "{e}");
        // Its drive is away: the rest of it can still be changed.
        drop(dir);
        let again = crate::triggers::upsert(&db, input(Some(&saved.id), &path, "b")).await.unwrap();
        assert_eq!(again.prompt, "b");
    }

    /// Saving doesn't wait until the folder has been listed, so what comes right after is not taken for one that was there.
    #[test]
    fn a_file_that_comes_before_the_first_list_is_new() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("old.txt"), "x").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let w = Watch::new(&json!({ "path": dir.path() }).to_string(), 0).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(dir.path().join("new.txt"), "x").unwrap();
        assert_eq!(w.start_list().unwrap().len(), 1);
        assert_eq!(files(w.compared().0), [(w.root.join("new.txt"), NOW)]);
    }

    #[test]
    fn what_can_go_on_behind_its_answer() {
        let call = |name: &str, args: Value| outlives_its_answer(&crate::llm::types::FunctionCall { name: name.into(), arguments: args.to_string() });
        let bash = |c: &str| call("bash", json!({ "command": c }));
        for c in ["make &", "nohup make", "Start-Process notepad", "START-JOB { make }", "start /b make.exe", "cmd /c start /B make", "saps make", "sajb {make}", "Invoke-Command -AsJob {make}",
            "[Diagnostics.Process]::Start('make')", "$p.Start()", "Start-ThreadJob{make}", "wmic.exe process call create make", "schtasks /run /tn x", "/usr/bin/setsid make", "ls\nstart make"] {
            assert!(bash(c), "{c}");
        }
        for c in ["make 2>&1 && ls", "sh start.sh", "python startup.py", "cat restart-notes.txt", "Get-Process | Out-File p.txt"] {
            assert!(!bash(c), "{c}");
        }
        assert!(call("execute_code", json!({ "code": "print(1)" })) && call("anything_else", json!({})));
    }

    /// A folder where nothing happens is looked at less and less, until something does.
    #[test]
    fn a_calm_folder_is_left_in_peace() {
        let dir = tempfile::tempdir().unwrap();
        let w = Watch::new(&json!({ "path": dir.path() }).to_string(), 0).unwrap();
        let wait = || w.next_look.lock().unwrap().unwrap().duration_since(Instant::now()).as_secs_f64().round() as u64;
        let waits: Vec<u64> = (0..6).map(|_| { w.compared(); wait() }).collect();
        assert_eq!(waits, [20, 40, 80, 160, 300, 300]);
        w.stir();
        assert_eq!(wait(), 20);
        w.compared();
        assert_eq!(wait(), 20);
    }

    /// What a file's own time says about when it came, and when it says nothing.
    #[tokio::test]
    async fn an_old_file_counts_by_when_it_was_found() {
        let up = 1_000_000_000;
        let gap = Gap { from: up + 20_000, to: up + 3_600_000, why: "" };
        let debounce = Duration::from_secs(2);
        assert!(!gap.has(up - 5, debounce) && !gap.has(up + 19_000, debounce), "it landed as the app ended");
        assert!(gap.has(up + 21_000, debounce) && gap.has(gap.to - 1, debounce) && !gap.has(gap.to, debounce));
        assert!(gap.has(up - 86_400_000, debounce), "a day old, and never seen: it was moved in whole while closed");
        assert!(!Gap::NONE.has(up, debounce));

        // One that comes now with a time from while the app was closed did not come then.
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        std::fs::write(dir.path().join("late.txt"), "x").unwrap();
        let w = after_closing(&json!({ "path": dir.path() }).to_string(), 0, 0);
        assert_eq!(w.compared().0.len(), 1);
        std::fs::write(dir.path().join("now.txt"), "x").unwrap();
        let (run, ..) = sort_out(&db, "t", &w, vec![(w.root.join("now.txt"), NOW), (w.root.join("late.txt"), NOW)]).await;
        assert_eq!(run.len(), 1);
        assert!(run[0].0.ends_with("now.txt"), "{}", run[0].0);
    }

    /// A folder moved in whole, or a file the system said nothing of, is found by the next look.
    #[tokio::test]
    async fn a_later_look_finds_what_the_watch_was_not_told_of() {
        let (db, dir, other) = (db().await, tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::create_dir(other.path().join("batch")).unwrap();
        std::fs::write(other.path().join("batch/a.txt"), "x").unwrap();
        let w = Watch::new(&json!({ "path": dir.path(), "recursive": true }).to_string(), 0).unwrap();
        assert!(w.next_look.lock().unwrap().is_none() && w.compared().0.is_empty());
        std::fs::rename(other.path().join("batch"), dir.path().join("batch")).unwrap();
        let (run, ..) = sort_out(&db, "t", &w, files(w.compared().0)).await;
        assert!(run.len() == 1 && Path::new(&run[0].0).ends_with("batch/a.txt"), "{run:?}");
        assert!(w.compared().0.is_empty() && w.next_look.lock().unwrap().is_some());
    }

    /// A disk that was away: what came then is caught up on or listed, never let go without a word; the rest is news.
    #[tokio::test]
    async fn what_came_while_the_folder_was_away_is_listed() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        std::fs::write(dir.path().join("away.txt"), "x").unwrap();
        let at = touched(&dir.path().join("away.txt"));
        note_away("disk", at - 60_000, at - 60_000);
        note_away("disk", at + 1, at + 1);
        let gap = away("disk").unwrap();
        assert_eq!((gap.from, gap.to), (at - 60_000, at + 1));
        assert!(away("disk").is_some(), "kept until the watch is there again");
        back("disk");
        assert!(away("disk").is_none());
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(dir.path().join("after.txt"), "x").unwrap();
        let w = Watch { gap, ..Watch::new(&json!({ "path": dir.path() }).to_string(), 0).unwrap() };
        let (run, skip, _) = sort_out(&db, "t", &w, files(w.compared().0)).await;
        assert!(run.len() == 1 && run[0].0.ends_with("after.txt"), "{run:?}");
        assert_eq!(skip[0].0 .0, "1 came while its folder was not there");
        assert!(skip[0].1.contains("doesn't catch up") && skip[0].1.contains("away.txt"), "{}", skip[0].1);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cant_be_read_is_not_an_empty_one() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "x").unwrap();
        let may = |mode| std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        let w = Watch::new(&json!({ "path": dir.path() }).to_string(), 0).unwrap();
        may(0o000);
        let (list, found) = (w.start_list(), w.differs());
        may(0o700);
        assert!(list.err().is_some_and(|e| e.starts_with("can't watch")), "else every file in it is new once it can be read");
        assert!(found.is_none());
        assert_eq!(w.start_list().unwrap().len(), 1);
    }

    /// `cargo test --release --lib -- --ignored --nocapture how_long_a_look_takes`
    #[test]
    #[ignore]
    fn how_long_a_look_takes() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..100_000 {
            let d = dir.path().join(format!("{}", i / 1000));
            if i % 1000 == 0 {
                std::fs::create_dir(&d).unwrap();
            }
            std::fs::write(d.join(format!("{i}.txt")), "x").unwrap();
        }
        let w = Watch::new(&json!({ "path": dir.path(), "recursive": true }).to_string(), 0).unwrap();
        w.start_list().unwrap();
        for _ in 0..3 {
            let t = Instant::now();
            assert!(w.differs().unwrap().0.is_empty());
            println!("100,000 files: {:?}", t.elapsed());
        }
    }
}
