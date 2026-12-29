//! Checkpoints (0.10.0) — a way back from the file tools.
//!
//! `write`, `edit`, `move_file` and `delete_file` were one-way doors.
//! The user's only protection was the approval prompt, which asks *before* a
//! change and offers nothing after it, so approving an edit meant living with
//! it. A checkpoint is taken before the first mutating tool call of a turn and
//! extended by each later one, holding what was on disk before the turn touched
//! it; restoring puts those paths back.
//!
//! Three properties are worth stating because they shape the code:
//!
//! - **Per-path, not per-tree.** An agent that edits three files costs three
//!   files of storage. Snapshotting the working directory would be simpler and
//!   is not affordable on a real project.
//! - **Content-addressed.** A file unchanged across ten turns is stored once.
//!   Blobs live under `<app_data_dir>/checkpoints/blobs/<xx>/<hash>` and are
//!   shared by every checkpoint that saw those bytes.
//! - **Honest about what it cannot hold.** A directory, or a file past
//!   [`MAX_BLOB_BYTES`], is recorded as unstorable with the reason. A restore
//!   reports it rather than silently leaving that path as it found it.
//!
//! A folder a tool made, itself or on the way to a file, is recorded as one ([`FOLDER`]): undo removes it only while it is empty.

use crate::chat_lock::seal::is_sealed;
use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tokio::sync::mpsc;

/// Files past this are recorded by size alone. A checkpoint exists to make an
/// agent's edits reversible, and an agent does not hand-edit a 32 MB file — but
/// it can easily *generate* one, and silently copying that on every turn is how
/// a local-first app eats a disk.
const MAX_BLOB_BYTES: u64 = 32 * 1024 * 1024;

static STORE_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Point the blob store at `<app_data_dir>/checkpoints`. Called once at startup.
pub fn set_store_root(dir: PathBuf) {
    let _ = std::fs::create_dir_all(dir.join("blobs"));
    let _ = STORE_ROOT.set(dir);
}

/// Copies are taken beside each other (read); one is removed only while none is being taken (write).
static STORE: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

fn blob_path(hash: &str) -> Option<PathBuf> {
    let root = STORE_ROOT.get()?;
    // Two-character shard, so a store with many thousands of blobs doesn't put
    // them all in one directory.
    Some(root.join("blobs").join(&hash[..2]).join(hash))
}

/// The paths a tool call is about to change, as the model wrote them.
///
/// A copy only *writes* its destination, and a folder creation is worth being
/// able to undo even though it holds no content. An `edit` names every file of
/// a multi-file change (0.23.3), so one turn checkpoint covers them all.
fn mutating_paths(name: &str, args: &Value) -> Vec<String> {
    let pick = |keys: &[&str]| -> Vec<String> {
        keys.iter()
            .filter_map(|k| args.get(*k).and_then(|v| v.as_str()))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    };
    match name {
        "edit" if args.get("edits").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) => {
            crate::tools::filesystem::edit_groups(args).into_iter().map(|(p, _)| p).filter(|p| !p.is_empty()).collect()
        }
        "write" | "edit" | "delete_file" => pick(&["path", "file_path"]),
        // A move changes both ends: the source stops existing and the
        // destination starts, so both have to be restorable.
        "move_file" => pick(&["source_path", "destination_path", "from", "to"]),
        "copy_file" => pick(&["destination_path", "to"]),
        "create_folder" => pick(&["path"]),
        _ => Vec::new(),
    }
}

/// Absolute, normalised form — the key a path is recorded under. Matches
/// the review queue's key so the same file named three ways is one row.
fn norm_path(path: &str, project_dir: Option<&str>) -> String {
    key(&crate::tools::filesystem::resolve_path(path, project_dir))
}

pub(crate) fn key(resolved: &Path) -> String {
    // By its parts, so `./x` and `x` are one.
    let s = resolved.components().collect::<PathBuf>().to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

/// The file to write for a key. On Windows a key is all in small letters, and a file written by it would be renamed to them: what is there
/// keeps its name, and what isn't there gets the letters it was called by (`display`).
pub fn named(key: &str, display: &str) -> PathBuf {
    if !cfg!(windows) {
        return key.into();
    }
    let real = crate::grants::strip_verbatim(&crate::own_data::real(Path::new(key)));
    let missing = real.ancestors().take_while(|a| !a.exists()).count();
    spelled(&real.to_string_lossy(), missing, display).into()
}

/// A Windows path whose last `missing` names are written as `display` has them, as far as they are the same names.
fn spelled(path: &str, missing: usize, display: &str) -> String {
    let mut parts: Vec<&str> = path.split(['\\', '/']).collect();
    let as_called = display.split(['\\', '/']).filter(|p| !matches!(*p, "" | ".")).rev();
    for (part, called) in parts.iter_mut().rev().take(missing).zip(as_called) {
        if part.to_lowercase() != called.to_lowercase() {
            break;
        }
        *part = called;
    }
    parts.join("\\")
}

/// A file a call is about to change: how it is shown, the key it is recorded under, and whether it is a folder the call makes.
pub type Target = (String, String, bool);

/// The files a tool call will change, by the tool's own reading of its paths. Worked out once, before it runs: what `~/x` or
/// `project-name/x` stands for depends on what is on disk, which the call changes. A path the tool will refuse is left out.
pub fn targets(name: &str, args: &Value, zone_config: &Value, project_dir: Option<&str>) -> Vec<Target> {
    use crate::tools::filesystem::{opens, shown};
    let read = |raw: String| opens(name, &raw, zone_config, project_dir).map(|p| (shown(&raw, &p, project_dir), p));
    mutating_paths(name, args).into_iter().filter_map(read).flat_map(|(display, p)| recorded(name, display, &p)).collect()
}

/// What a call's path is recorded under: itself, and each folder on the way that isn't there yet, which the call makes too.
pub(crate) fn recorded(name: &str, display: String, path: &Path) -> Vec<Target> {
    let file = (name != "create_folder").then(|| (display.clone(), key(path), false));
    let (path, shown): (PathBuf, PathBuf) = (path.components().collect(), Path::new(&display).components().collect());
    let missing = path.ancestors().enumerate().skip(file.iter().len()).take_while(|(_, a)| matches!(a.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound));
    // Past the first name as it is shown, a folder is shown by its whole path.
    let called = |i: usize, a: &Path| shown.ancestors().nth(i).filter(|s| s.file_name().is_some()).unwrap_or(a).to_string_lossy().into_owned();
    file.into_iter().chain(missing.map(|(i, a)| (called(i, a) + "/", key(a), true))).collect()
}

/// The same for paths that mean exactly what they say: the app's own, not a model's.
pub(crate) fn literal(name: &str, args: &Value, project_dir: Option<&str>) -> Vec<Target> {
    mutating_paths(name, args).into_iter().flat_map(|p| { let at = crate::tools::filesystem::resolve_path(&p, project_dir); recorded(name, p, &at) }).collect()
}

/// What a path looked like at a moment in time.
enum Snapshot {
    /// Nothing there. Restoring means deleting whatever is there now.
    Absent,
    /// Captured: content hash, size, and its permissions where the system has them.
    Stored { hash: String, size: u64, mode: Option<u32> },
    /// Present but not captured, with the reason.
    Unstorable(String),
}

/// Read a path and, if it holds storable content, write it into the blob store.
fn snapshot(path: &Path) -> Snapshot {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        // Any error reaching it — missing, or a permission problem we would hit
        // again on restore — is recorded as absent only when it is genuinely
        // missing, so a restore never deletes a file we merely failed to read.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Snapshot::Absent,
        Err(e) => return Snapshot::Unstorable(format!("could not be read: {e}")),
    };
    if meta.is_dir() {
        return Snapshot::Unstorable("it is a folder, and undo copies are of single files".into());
    }
    if meta.len() > MAX_BLOB_BYTES {
        return Snapshot::Unstorable(format!("it is {} MB, and undo copies stop at {} MB", meta.len() >> 20, MAX_BLOB_BYTES >> 20));
    }
    let bytes = match crate::own_data::read(path) {
        Ok(b) => b,
        Err(e) => return Snapshot::Unstorable(format!("could not be read: {e}")),
    };
    let hash = hex(&Sha256::digest(&bytes));
    let Some(dest) = blob_path(&hash) else {
        return Snapshot::Unstorable("the checkpoint store is not configured".into());
    };
    // Content-addressed: identical bytes are already there and are the same
    // bytes, so re-writing them would be pure cost. One of another size was cut
    // short (a full disk, before these were written atomically): written again.
    if !dest.metadata().is_ok_and(|m| m.len() == bytes.len() as u64) {
        if let Some(parent) = dest.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                return Snapshot::Unstorable(format!("could not be stored: {e}"));
            }
        }
        if let Err(e) = crate::util::atomic::write(&dest, &bytes) {
            return Snapshot::Unstorable(format!("could not be stored: {e}"));
        }
    }
    #[cfg(unix)]
    let mode = Some(std::os::unix::fs::PermissionsExt::mode(&meta.permissions()));
    #[cfg(not(unix))]
    let mode = None;
    Snapshot::Stored { hash, size: meta.len(), mode }
}

/// The `mode` of a row for a folder an agent made: the system's own mark of a folder, which no file has.
const FOLDER: u32 = 0o040000;

/// What such a row says of a folder that is there, where a file's has its hash. No file name, and no hash.
const THERE: &str = "/";

/// Where the link at `path` points, as it is written in it.
fn link_at(path: &Path) -> Option<String> {
    std::fs::read_link(path).ok()?.into_os_string().into_string().ok()
}

/// The file a path is, through the links on the way. In small letters where a name is found in any.
fn leads_to(path: &Path) -> String {
    // A link to a file that isn't there yet: where that will be.
    let to = std::fs::read_link(path).ok().filter(|_| !path.exists()).and_then(|to| Some(path.parent()?.join(to)));
    let s = key(&crate::own_data::real(to.as_deref().unwrap_or(path)));
    if cfg!(target_os = "macos") { s.to_lowercase() } else { s }
}

/// Put a link at `path`, in the place of the file there if there is one.
fn link_back(to: &str, path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    let tmp = path.with_file_name(format!(".mz-link-{}.tmp", new_id()));
    path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    symlink(to, &tmp)?;
    std::fs::rename(&tmp, path).inspect_err(|_| _ = std::fs::remove_file(&tmp))
}

/// The folder itself, not a link to one.
fn is_folder(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

/// Take `path` as it is now into a checkpoint (`insert`: what to do when it holds the path already), `folder`: as one an agent
/// made. Some: why it can't be put back.
async fn store_state(db: &SqlitePool, insert: &'static str, checkpoint_id: &str, path: &str, display: &str, folder: bool) -> AppResult<Option<String>> {
    // Held until the row that names the copy is written.
    let _taking = STORE.read().await;
    let (existed, hash, size, mode, unstorable) = match snapshot(Path::new(path)) {
        Snapshot::Absent => (0i64, None, None, folder.then_some(FOLDER), None),
        _ if folder && is_folder(Path::new(path)) => (1, None, None, Some(FOLDER), None),
        Snapshot::Stored { hash, size, mode } => (1, Some(hash), Some(size as i64), mode, None),
        Snapshot::Unstorable(why) => (1, None, None, None, Some(why)),
    };
    // Also of a link to a file that isn't there yet, which the turn may make through it.
    let link = link_at(Path::new(path)).filter(|_| hash.is_some() || existed == 0);
    sqlx::query(&format!(
        "{insert} INTO checkpoint_files
           (checkpoint_id, path, display_path, existed, before_hash, before_size, unstorable, mode, link, led_to)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
    ))
    .bind(checkpoint_id)
    .bind(path)
    .bind(display)
    .bind(existed)
    .bind(&hash)
    .bind(size)
    .bind(&unstorable)
    .bind(mode)
    .bind(link)
    .bind(leads_to(Path::new(path)))
    .execute(db)
    .await?;
    Ok(unstorable)
}

/// Hash a path's current contents without storing them — used to tell "the
/// agent left it like this" from "somebody edited it afterwards".
fn current_hash(path: &Path) -> Option<String> {
    #[cfg(test)]
    tests::READS.set(tests::READS.get() + 1);
    match crate::tools::filesystem::read_whole(path) {
        Ok(bytes) => Some(hex(&Sha256::digest(&bytes))),
        // There, but too large or not ours to read. Taken for gone, undo wrote over it.
        Err(_) if path.is_file() => Some(UNREAD.into()),
        Err(_) => None,
    }
}

/// [`current_hash`], for a row of a folder an agent made ([`FOLDER`]) whether that is there.
fn state_of(path: &Path, folder: bool) -> Option<String> {
    if folder && is_folder(path) {
        return Some(THERE.into());
    }
    current_hash(path)
}

/// `after_hash` for a path that was not there when the turn (or a rewind) left
/// it. NULL stays "not known" (the app closed or crashed during the call); before this, an absent path
/// was NULL too, so a file the user created afterwards was overwritten without
/// a conflict (sweep 27).
const GONE: &str = "-";

/// `after_hash` for a file changed between two of the turn's own edits: by someone else, or by a command, which can't be told
/// from someone else's edit while it ran. What the turn left may now hold their work too, so no state of the file counts as "as it was left" and undo asks before it writes over it.
const MIXED: &str = "+";

/// What [`current_hash`] says of a file that is there and can't be read: equal to no recorded state.
const UNREAD: &str = "?";

/// With `after_hash` (?1), where the path leads now (?4), unless nothing is left there.
const LED_TO: &str = "led_to = IIF(?1 = '-', led_to, ?4)";

/// What a path is left as, for `after_hash`.
fn after_of(path: &Path, folder: bool) -> String {
    match state_of(path, folder) {
        // Whether it has changed since can't be told either: undo asks.
        Some(h) if h == UNREAD => MIXED.into(),
        h => h.unwrap_or_else(|| GONE.into()),
    }
}

/// Whether the path is still as it was left: `now` against a recorded `after_hash`.
fn still_as_left(after: &str, now: Option<&str>) -> bool {
    now == (after != GONE).then_some(after)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The chat of each call that is changing files now.
static CHANGING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The rows of these chats are being written: they are encrypted once that is over.
pub fn changing() -> Vec<String> {
    CHANGING.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

tokio::task_local! {
    /// Held by each [`step`] of a change until it is over.
    static STEPS: mpsc::Sender<std::convert::Infallible>;
}

/// `work`, one step of a change to the user's files, off the async runtime. Once asked for, it ends whole, also when its call
/// is dropped meanwhile; [`around`] knows when.
pub async fn step<T: Send + 'static>(work: impl FnOnce() -> std::io::Result<T> + Send + 'static) -> std::io::Result<T> {
    let held = STEPS.try_with(Clone::clone).ok();
    tokio::task::spawn_blocking(move || {
        let _held = held;
        work()
    })
    .await
    .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
}

/// A call that changes files.
struct Call {
    db: SqlitePool,
    chat_id: String,
    turn_id: String,
    zone_id: Option<String>,
    changes: Vec<Target>,
    since: std::time::Instant,
}

impl Call {
    async fn note(&self) {
        use crate::tools::filesystem::{lease, others_wrote};
        for t in &self.changes {
            let path = Path::new(&t.1);
            // Nobody writes it while it is looked at. The call itself has let go of its files by now and this holds one at a
            // time, so no two can wait for each other.
            let _lease = lease(&[path.to_path_buf()]).await;
            if others_wrote(path, &self.chat_id, self.since) {
                if let Err(e) = mixed(&self.db, &self.chat_id, &self.turn_id, self.zone_id.as_deref(), &t.1).await {
                    tracing::warn!("that others wrote {} too was not noted: {e}", t.0);
                }
            }
            if let Err(e) = record_files(&self.db, &self.chat_id, &self.turn_id, self.zone_id.as_deref(), std::slice::from_ref(t)).await {
                tracing::warn!("how {} was left was not noted: {e}", t.0);
            }
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let mut changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = changing.iter().position(|c| *c == self.chat_id) {
            changing.swap_remove(i);
        }
    }
}

/// Dropped with the call in it (Stop, a dropped turn, a panic): once the step it was in is over, how it left the files is noted all the same.
struct Unnoted(Option<(Call, mpsc::Receiver<std::convert::Infallible>, tokio::runtime::Handle)>);

impl Drop for Unnoted {
    fn drop(&mut self) {
        if let Some((call, mut steps, runtime)) = self.0.take() {
            runtime.spawn(async move {
                let _ = steps.recv().await; // none is ever sent: it ends when the last step lets go
                call.note().await;
            });
        }
    }
}

/// `change`, a change to these files, with an undo copy of each taken before it and how it left them noted after it, however it ends.
/// Also why one of them can't be put back. Best effort: a change is never refused because it could not be backed up.
pub async fn around<T>(db: &SqlitePool, chat_id: &str, turn_id: &str, zone_id: Option<&str>, name: &str, changes: Vec<Target>, change: impl std::future::Future<Output = T>) -> (T, Option<String>) {
    if changes.is_empty() {
        return (change.await, None);
    }
    CHANGING.lock().unwrap_or_else(|e| e.into_inner()).push(chat_id.to_string());
    let call = Call { db: db.clone(), chat_id: chat_id.into(), turn_id: turn_id.into(), zone_id: zone_id.map(Into::into), changes, since: std::time::Instant::now() };
    let (held, steps) = mpsc::channel(1);
    let mut unnoted = Unnoted(Some((call, steps, tokio::runtime::Handle::current())));
    let mut cant_undo = None;
    let Some((call, ..)) = &unnoted.0 else { unreachable!() };
    for t in &call.changes {
        let lost = capture_files(db, chat_id, turn_id, zone_id, name, std::slice::from_ref(t)).await.unwrap_or_else(|e| {
            tracing::warn!("no undo copy of {} for {name}: {e}", t.0);
            Some("its undo copy could not be saved".into())
        });
        cant_undo = cant_undo.or(lost);
    }
    let out = STEPS.scope(held, change).await;
    call.note().await;
    unnoted.0 = None;
    (out, cant_undo)
}

/// Wait, a second at most, for the calls that are changing files for this chat (`None`: for any): how they leave them isn't known before.
pub async fn settled(chat_id: Option<&str>) {
    for _ in 0..100 {
        if !CHANGING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|c| chat_id.is_none_or(|id| id == c)) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// [`capture_files`] for a change the app makes itself, to paths that mean what they say.
#[cfg(test)]
pub async fn capture(
    db: &SqlitePool,
    chat_id: &str,
    turn_id: &str,
    zone_id: Option<&str>,
    name: &str,
    args: &Value,
    project_dir: Option<&str>,
) -> AppResult<Option<String>> {
    capture_files(db, chat_id, turn_id, zone_id, name, &literal(name, args, project_dir)).await
}

/// Capture the pre-state of every file `name` is about to change ([`targets`]).
///
/// Called before the tool runs. A non-mutating tool, or one whose arguments
/// name no path, is a cheap no-op — which is the overwhelming majority of tool
/// calls, so nothing here touches the database until there is something to
/// record. A path already covered by this turn's checkpoint is left alone: the
/// pre-state is what the file looked like before the *turn*, not before the
/// second edit of it.
///
/// Some: why one of them can't be put back, for the step's card.
pub async fn capture_files(
    db: &SqlitePool,
    chat_id: &str,
    turn_id: &str,
    zone_id: Option<&str>,
    name: &str,
    paths: &[Target],
) -> AppResult<Option<String>> {
    let mut lost = None;
    if paths.is_empty() {
        return Ok(None);
    }
    let checkpoint_id = open_checkpoint(db, chat_id, turn_id, zone_id, name).await?;

    for (display, key, folder) in paths {
        let already: Option<(Option<String>, Option<String>, Option<u32>, Option<String>)> = sqlx::query_as(
            "SELECT unstorable, after_hash, mode, IIF(existed = 0, '-', before_hash) FROM checkpoint_files WHERE checkpoint_id = ?1 AND path = ?2",
        )
        .bind(&checkpoint_id)
        .bind(key)
        .fetch_optional(db)
        .await?;
        if let Some((why, after, mode, before)) = already {
            // Not noted how an earlier call left it: that call's work can't be told from someone else's either.
            if after.or(before).is_some_and(|a| !still_as_left(&a, state_of(Path::new(key), mode == Some(FOLDER)).as_deref())) {
                sqlx::query("UPDATE checkpoint_files SET after_hash = ?1 WHERE checkpoint_id = ?2 AND path = ?3")
                    .bind(MIXED)
                    .bind(&checkpoint_id)
                    .bind(key)
                    .execute(db)
                    .await?;
            }
            lost = lost.or(why);
            continue;
        }

        let unstorable = store_state(db, "INSERT", &checkpoint_id, key, display, *folder).await?;
        // A folder that is there already is left as it is.
        lost = lost.or(unstorable.filter(|_| !folder));
    }
    Ok(lost)
}

/// [`record_files`] for a change [`capture`] took.
#[cfg(test)]
pub async fn record_after(
    db: &SqlitePool,
    chat_id: &str,
    turn_id: &str,
    zone_id: Option<&str>,
    name: &str,
    args: &Value,
    project_dir: Option<&str>,
) -> AppResult<()> {
    record_files(db, chat_id, turn_id, zone_id, &literal(name, args, project_dir)).await
}

/// Somebody else's work may be in how this turn's call left `key`, or in the copy taken before it ([`MIXED`]).
async fn mixed(db: &SqlitePool, chat_id: &str, turn_id: &str, zone_id: Option<&str>, key: &str) -> AppResult<()> {
    if let Some(id) = find_checkpoint(db, chat_id, turn_id, zone_id).await? {
        sqlx::query("UPDATE checkpoint_files SET after_hash = ?1 WHERE checkpoint_id = ?2 AND path = ?3").bind(MIXED).bind(id).bind(key).execute(db).await?;
    }
    Ok(())
}

/// Record what the paths look like now the tool has run.
///
/// This is what makes a later restore able to say "somebody edited this after
/// the agent did" rather than overwriting whatever it finds. Called after the
/// tool returns, for the same paths [`capture_files`] took.
pub async fn record_files(db: &SqlitePool, chat_id: &str, turn_id: &str, zone_id: Option<&str>, paths: &[Target]) -> AppResult<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let Some(checkpoint_id) = find_checkpoint(db, chat_id, turn_id, zone_id).await? else {
        return Ok(());
    };
    for (_, key, _) in paths {
        let mode: Option<Option<u32>> = sqlx::query_scalar("SELECT mode FROM checkpoint_files WHERE checkpoint_id = ?1 AND path = ?2").bind(&checkpoint_id).bind(key).fetch_optional(db).await?;
        let after = after_of(Path::new(key), mode.flatten() == Some(FOLDER));
        sqlx::query(&format!("UPDATE checkpoint_files SET after_hash = ?1, {LED_TO} WHERE checkpoint_id = ?2 AND path = ?3 AND after_hash IS NOT ?5"))
            .bind(&after)
            .bind(&checkpoint_id)
            .bind(key)
            .bind(leads_to(Path::new(key)))
            .bind(MIXED)
            .execute(db)
            .await?;
        // Left as it was before the turn (a refused or no-op call): nothing to
        // list or revert, and a revert would undo someone else's change.
        sqlx::query(
            "DELETE FROM checkpoint_files WHERE checkpoint_id = ?1 AND path = ?2
               AND ((existed = 1 AND (before_hash = after_hash OR (mode = ?3 AND after_hash = ?4))) OR (existed = 0 AND after_hash = '-'))",
        )
        .bind(&checkpoint_id)
        .bind(key)
        .bind(FOLDER)
        .bind(THERE)
        .execute(db)
        .await?;
    }
    sqlx::query("DELETE FROM checkpoints WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM checkpoint_files WHERE checkpoint_id = ?1)")
        .bind(&checkpoint_id)
        .execute(db)
        .await?;
    Ok(())
}

async fn find_checkpoint(
    db: &SqlitePool,
    chat_id: &str,
    turn_id: &str,
    zone_id: Option<&str>,
) -> AppResult<Option<String>> {
    let row: Option<(String,)> = sqlx::query_as(
        "SELECT id FROM checkpoints
          WHERE chat_id = ?1 AND turn_id = ?2 AND COALESCE(zone_id, '') = COALESCE(?3, '')",
    )
    .bind(chat_id)
    .bind(turn_id)
    .bind(zone_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(|(id,)| id))
}

/// The turn's checkpoint, created on the first mutating call and reused after.
async fn open_checkpoint(
    db: &SqlitePool,
    chat_id: &str,
    turn_id: &str,
    zone_id: Option<&str>,
    label: &str,
) -> AppResult<String> {
    if let Some(id) = find_checkpoint(db, chat_id, turn_id, zone_id).await? {
        return Ok(id);
    }
    let id = new_id();
    sqlx::query(
        "INSERT INTO checkpoints (id, chat_id, turn_id, zone_id, created_at, label)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(turn_id)
    .bind(zone_id)
    .bind(now_ts())
    .bind(label)
    .execute(db)
    .await?;
    Ok(id)
}

/// Anchor this turn's checkpoint to the assistant message the turn opened with.
///
/// The turn id is internal to the agentic loop; the transcript is addressed by
/// message. Only the first assistant message of a turn wins, because that is
/// where "revert what this turn did" belongs — a turn that took five steps
/// should offer one revert, at the top, not five.
///
/// A no-op when the turn changed nothing, which is nearly every turn: the
/// checkpoint it would anchor was never created. Returns whether it linked
/// anything, so the caller can prune the store only on the turns that grew it.
pub async fn link_message(
    db: &SqlitePool,
    chat_id: &str,
    turn_id: &str,
    zone_id: Option<&str>,
    message_id: &str,
) -> AppResult<bool> {
    let done = sqlx::query(
        "UPDATE checkpoints SET message_id = ?1
          WHERE chat_id = ?2 AND turn_id = ?3
            AND COALESCE(zone_id, '') = COALESCE(?4, '')
            AND message_id IS NULL",
    )
    .bind(message_id)
    .bind(chat_id)
    .bind(turn_id)
    .bind(zone_id)
    .execute(db)
    .await?;
    Ok(done.rows_affected() > 0)
}

/// A turn that ended before the step that would have linked it (a stop, an error): its undo hangs on `message_id`.
pub async fn link_ended(db: &SqlitePool, chat_id: &str, turn_id: &str, message_id: &str) {
    let done = sqlx::query("UPDATE checkpoints SET message_id = ?1 WHERE chat_id = ?2 AND turn_id = ?3 AND message_id IS NULL")
        .bind(message_id)
        .bind(chat_id)
        .bind(turn_id)
        .execute(db)
        .await;
    if let Err(e) = done {
        tracing::warn!("checkpoint message link failed: {e}");
    }
}

/// The turns (or `turn_id` alone) the app closed or crashed in before their undo was linked: it hangs on the first message kept
/// of the answer, if any was. Looks at no words, so a locked chat stays shut.
pub async fn link_cut_off(db: &SqlitePool, turn_id: Option<&str>) {
    let answer = format!("SELECT m.id FROM session_events s JOIN messages m ON m.chat_id = s.chat_id AND m.zone_id IS s.zone_id AND m.created_at >= {}
         WHERE s.chat_id = checkpoints.chat_id AND s.turn_id = checkpoints.turn_id AND s.kind = 'turn_start'
           AND m.role = 'assistant' AND m.consult_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM session_events n WHERE n.chat_id = s.chat_id AND n.kind = 'turn_start' AND n.zone_id IS s.zone_id
                AND (n.created_at, n.rowid) > (s.created_at, s.rowid) AND {} <= m.created_at)
         ORDER BY m.created_at, m.rowid LIMIT 1", crate::events::next_message("s"), crate::events::next_message("n"));
    let done = sqlx::query(&format!("UPDATE checkpoints SET message_id = ({answer}) WHERE message_id IS NULL AND (?1 IS NULL OR turn_id = ?1)")).bind(turn_id).execute(db).await;
    if let Err(e) = done {
        tracing::warn!("undo of an answer cut off by a close was not linked: {e}");
    }
}

/// What `path` held before `turn_id` first changed it, from the turn's
/// checkpoint (0.22.1, for changed-file diffs): `None` when the checkpoint
/// doesn't cover it or its bytes weren't stored, `Some(None)` when nothing was there.
pub async fn pre_turn_bytes(db: &SqlitePool, turn_id: &str, path: &str) -> Option<Option<Vec<u8>>> {
    let key = norm_path(path, None);
    let (existed, hash): (i64, Option<String>) = sqlx::query_as(
        "SELECT f.existed, f.before_hash FROM checkpoint_files f
           JOIN checkpoints c ON c.id = f.checkpoint_id
          WHERE c.turn_id = ?1 AND f.path = ?2 LIMIT 1",
    )
    .bind(turn_id)
    .bind(&key)
    .fetch_optional(db)
    .await
    .ok()??;
    if existed == 0 {
        return Some(None);
    }
    std::fs::read(blob_path(&hash?)?).ok().map(Some)
}

/// Whether a file tool of `turn_id` changed `path` (its checkpoint covers it).
pub async fn turn_covers(db: &SqlitePool, turn_id: &str, path: &str) -> bool {
    sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM checkpoint_files f JOIN checkpoints c ON c.id = f.checkpoint_id
          WHERE c.turn_id = ?1 AND f.path = ?2 LIMIT 1",
    )
    .bind(turn_id)
    .bind(norm_path(path, None))
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .is_some()
}

/// One path a checkpoint covers, as the transcript lists it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointFile {
    pub path: String,
    pub display_path: String,
    /// What the turn did to it: `created` (nothing was there before),
    /// `changed`, or `deleted`.
    pub change: String,
    /// Set when the prior contents could not be captured, and why.
    pub unstorable: Option<String>,
    /// True when what is on disk now is not what the assistant left — someone
    /// has edited it since, so restoring would discard that edit.
    pub diverged: bool,
    /// With `diverged`: how the assistant left it was never noted, so it only may have changed since.
    pub left_unknown: bool,
    /// True when going back past this turn would leave the file as found. Not `diverged`: a file two turns changed is not
    /// as the first of them left it, and is once the second is undone.
    pub left_by_rewind: bool,
    /// True when this change is no longer there to undo: the file is back as it was before the
    /// turn, or it was undone and has not been put back as the turn left it since.
    pub undone: bool,
    /// A folder the assistant made.
    #[serde(skip)]
    pub folder: bool,
}

/// A turn's worth of file changes, addressed by the message it belongs to.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    pub id: String,
    pub chat_id: String,
    /// The turn it was taken in: an answer carried on after Stop or a close has more than one.
    pub turn_id: String,
    pub message_id: Option<String>,
    pub zone_id: Option<String>,
    pub created_at: i64,
    /// `created_at` as a message saved then would have it (`events::place`).
    pub place: i64,
    pub label: Option<String>,
    pub restored_at: Option<i64>,
    pub files: Vec<CheckpointFile>,
}

/// Every checkpoint in a chat, newest first, each with the paths it covers.
///
/// `diverged` is computed here rather than stored: it is a fact about the disk
/// right now, and a file the user edited two minutes ago must not still read as
/// safely revertible because that was true when the row was written.
pub async fn list_for_chat(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<Checkpoint>> {
    settled(Some(chat_id)).await;
    let gone = gone_copy(db, chat_id).await?;
    let heads: Vec<(String, String, String, Option<String>, Option<String>, i64, Option<String>, Option<i64>)> =
        sqlx::query_as(
            "SELECT id, chat_id, turn_id, message_id, zone_id, created_at, label, restored_at
               FROM checkpoints WHERE chat_id = ?1 ORDER BY created_at DESC",
        )
        .bind(chat_id)
        .fetch_all(db)
        .await?;

    // Many turns change the same file: it is read once.
    let mut read: std::collections::HashMap<(String, bool), Option<String>> = std::collections::HashMap::new();
    // How each file would stand once the newer turns are undone, as [`restore`] goes about it.
    let mut rewound: std::collections::HashMap<(String, bool), Option<String>> = std::collections::HashMap::new();
    let mut out = Vec::with_capacity(heads.len());
    for (id, chat_id, turn_id, message_id, zone_id, created_at, label, restored_at) in heads {
        let (mut rows, _) = rows_of(db, &id).await?;
        rows.sort_by(|a, b| a.display_path.cmp(&b.display_path));

        let mark = matches!(label.as_deref(), Some(REWIND_MARK | REVERT));
        let files: Vec<_> = rows
            .into_iter()
            .filter_map(|r| {
                let folder = r.folder();
                if r.sealed() {
                    let change = if r.existed == 0 { "created" } else { "changed" };
                    return Some(CheckpointFile { path: r.path, display_path: NO_NAME.into(), change: change.into(), unstorable: Some(NAME_LOST.into()), undone: false, diverged: false, left_unknown: false, left_by_rewind: false, folder });
                }
                let now = read.entry((r.path.clone(), folder)).or_insert_with(|| state_of(Path::new(&r.path), folder)).clone();
                let as_left = r.as_left(now.as_deref()) == Some(true);
                let asks = r.asks(now.as_deref());
                let at_before = |state: Option<&str>| if r.existed == 0 { state.is_none() } else { r.before_hash.is_some() && state == r.before_hash.as_deref() };
                // Cut off before it changed anything: no change to list.
                if !mark && r.after_hash.is_none() && restored_at.is_none() && at_before(now.as_deref()) {
                    return None;
                }
                let mut left_by_rewind = false;
                if !mark && !gone.as_ref().is_some_and(|dir| r.path.starts_with(dir)) {
                    let state = rewound.entry((r.path.clone(), folder)).or_insert_with(|| now.clone());
                    if !at_before(state.as_deref()) && r.asks(state.as_deref()) {
                        left_by_rewind = !r.undone;
                    } else if r.unstorable.is_none() && (r.existed == 0 || r.before_hash.is_some()) {
                        *state = r.before_hash.clone().filter(|_| r.existed != 0);
                    }
                }
                let FileRow { path, display_path, existed, before_hash, after_hash, unstorable, undone: was_undone, .. } = r;
                if gone.as_ref().is_some_and(|dir| path.starts_with(dir)) {
                    let change = if existed == 0 { "created" } else if after_hash.is_none() { "deleted" } else { "changed" };
                    return Some(CheckpointFile { path, display_path, change: change.into(), unstorable: Some(COPY_GONE.into()), undone: false, diverged: false, left_unknown: false, left_by_rewind: false, folder });
                }
                let change = match (existed == 1, now.is_some()) {
                    (false, _) => "created",
                    (true, false) => "deleted",
                    (true, true) => "changed",
                };
                let undone = (was_undone && (!as_left || folder))
                    || (now == before_hash
                        && after_hash != before_hash
                        && (existed == 0 || before_hash.is_some())
                        && (after_hash.is_some() || restored_at.is_some()));
                Some(CheckpointFile {
                    path,
                    display_path,
                    change: change.to_string(),
                    unstorable,
                    undone,
                    // Back as it was before the turn (a revert did that) is not a
                    // divergence: restoring again loses nothing.
                    diverged: !undone && asks && now != before_hash,
                    left_unknown: !undone && asks && now != before_hash && after_hash.is_none(),
                    left_by_rewind,
                    folder,
                })
            })
            .collect();
        if files.is_empty() && !mark {
            continue;
        }

        let place = crate::events::place(db, &chat_id, created_at).await?;
        out.push(Checkpoint {
            id,
            chat_id,
            turn_id,
            message_id,
            zone_id,
            created_at,
            place,
            label,
            restored_at,
            files,
        });
    }
    Ok(out)
}

/// One path's fate in a restore, for the report the user reads.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RestoredFile {
    pub path: String,
    pub display_path: String,
    /// `restored` · `deleted` (it did not exist before) · `unchanged` ·
    /// `conflict` · `skipped`.
    pub outcome: String,
    /// Why, when the outcome needs explaining.
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub checkpoint_id: String,
    pub files: Vec<RestoredFile>,
    /// The checkpoint taken of the restore itself, so undo is undoable.
    pub undo_checkpoint_id: Option<String>,
}

/// One path of a checkpoint as [`rows_of`] reads it.
struct FileRow {
    path: String,
    display_path: String,
    existed: i64,
    before_hash: Option<String>,
    after_hash: Option<String>,
    /// Later states the app itself took the file to from there, by swapping the answer it came from.
    swapped: Vec<String>,
    unstorable: Option<String>,
    undone: bool,
    mode: Option<u32>,
    link: Option<String>,
    led_to: Option<String>,
}

impl FileRow {
    /// Of a folder an agent made, not of a file.
    fn folder(&self) -> bool {
        self.mode == Some(FOLDER)
    }

    /// Whether its names are encrypted still: they don't open any more, or the chat was closed just now. They name no file then.
    fn sealed(&self) -> bool {
        [Some(&self.path), Some(&self.display_path), self.link.as_ref(), self.led_to.as_ref()].into_iter().flatten().any(|v| is_sealed(v))
    }

    /// Whether the path leads to another file than the turn changed: a link on the way, or in its place, is new or points elsewhere.
    fn elsewhere(&self) -> bool {
        let p = Path::new(&self.path);
        let Some(led_to) = &self.led_to else { return false };
        // A link that is gone, or has a file in its place, is put back.
        let lost = self.link.is_some() && !p.is_symlink();
        !lost && ((self.link.is_some() && self.link != link_at(p)) || *led_to != leads_to(p))
    }

    /// Whether `now` is a state the app left the file in; `None` when that was never recorded.
    fn as_left(&self, now: Option<&str>) -> Option<bool> {
        self.after_hash.as_deref().map(|a| still_as_left(a, now) || self.swapped.iter().any(|a| still_as_left(a, now)))
    }

    /// Whether undo asks before it changes what is there `now`, as that may hold someone's later work. How it was left not known: whenever there is something to lose.
    fn asks(&self, now: Option<&str>) -> bool {
        self.as_left(now).map_or_else(|| now.is_some() && self.unstorable.is_none() && !self.folder(), |as_left| !as_left)
    }
}

/// What a swap's turn id adds to the id of the turn that applied the change it swaps (Compete's "Use this one instead").
pub const SWAP: &str = "+swap-";

type StoredRow = (String, String, i64, Option<String>, Option<String>, Option<String>, bool, Option<u32>, Option<String>, Option<String>);

/// A checkpoint's paths, with any later swap of its change folded in: without that, undoing the turn after a swap
/// read the app's own write as an edit of the user's. A swap only counts for a file it found as the app had left it,
/// so an edit made by hand (or a later turn's change) is still refused. A file only the swapped-in change touches
/// joins the turn's. Also the swaps' own ids, ordered by path.
async fn rows_of(db: &SqlitePool, checkpoint_id: &str) -> AppResult<(Vec<FileRow>, Vec<String>)> {
    const COLS: &str = "f.path, f.display_path, f.existed, f.before_hash, f.after_hash, f.unstorable, f.undone_by IS NOT NULL, f.mode, f.link, f.led_to";
    let row = |(path, display_path, existed, before_hash, after_hash, unstorable, undone, mode, link, led_to): StoredRow| {
        // The database holds hashes there, which name stored copies.
        let before_hash = before_hash.or_else(|| (mode == Some(FOLDER) && existed == 1).then(|| THERE.into()));
        FileRow { path, display_path, existed, before_hash, after_hash, swapped: Vec::new(), unstorable, undone, mode, link, led_to }
    };
    let own: Vec<StoredRow> = sqlx::query_as(&format!("SELECT {COLS} FROM checkpoint_files f WHERE f.checkpoint_id = ?1"))
        .bind(checkpoint_id)
        .fetch_all(db)
        .await?;
    let mut rows: std::collections::BTreeMap<String, FileRow> = own.into_iter().map(row).map(|r| (r.path.clone(), r)).collect();
    let swaps: Vec<String> = sqlx::query_scalar(
        "SELECT s.id FROM checkpoints x JOIN checkpoints s ON s.chat_id = x.chat_id AND s.rowid > x.rowid
            AND instr(s.turn_id, substr(x.turn_id || ?2, 1, instr(x.turn_id || ?2, ?2) - 1) || ?2) = 1
          WHERE x.id = ?1 ORDER BY s.rowid",
    )
    .bind(checkpoint_id)
    .bind(SWAP)
    .fetch_all(db)
    .await?;
    for swap in &swaps {
        let theirs: Vec<StoredRow> = sqlx::query_as(&format!("SELECT {COLS} FROM checkpoint_files f WHERE f.checkpoint_id = ?1"))
            .bind(swap)
            .fetch_all(db)
            .await?;
        for new in theirs.into_iter().map(row) {
            match rows.get_mut(&new.path) {
                Some(old) => {
                    let found = if new.existed == 0 { Some(GONE) } else { new.before_hash.as_deref() };
                    if found.is_some_and(|f| old.after_hash.as_deref() == Some(f) || old.swapped.iter().any(|a| a == f)) {
                        old.swapped.extend(new.after_hash);
                    }
                }
                None => _ = rows.insert(new.path.clone(), new),
            }
        }
    }
    Ok((rows.into_values().collect(), swaps))
}

/// Put a checkpoint's paths back.
///
/// `only` restricts the restore to a subset, so a run that got three edits
/// right and one wrong doesn't have to be thrown away whole. `force` proceeds
/// past a file that changed after the agent left it — without it, that path is
/// reported as a conflict and left exactly as found, because overwriting an
/// edit the user made by hand is the one failure this feature must not have.
///
/// The restore is itself checkpointed before anything is written, so undoing an
/// undo is the same operation again.
pub async fn restore(
    db: &SqlitePool,
    checkpoint_id: &str,
    only: Option<&[String]>,
    force: bool,
) -> AppResult<RestoreReport> {
    let chat_id = chat_of(db, checkpoint_id).await?;
    settled(Some(&chat_id)).await;
    let (rows, swaps) = rows_of(db, checkpoint_id).await?;
    if rows.is_empty() {
        return Err(AppError::NotFound(format!("checkpoint {checkpoint_id}")));
    }

    let chosen: Vec<_> = rows
        .into_iter()
        .filter(|r| only.is_none_or(|list| list.contains(&r.path)))
        .collect();
    // Naming only paths it doesn't hold would still stamp it restored (and use up a rewind mark).
    if chosen.is_empty() {
        return Err(AppError::Invalid(format!("none of those paths are in checkpoint {checkpoint_id}")));
    }
    let (lost, mut chosen): (Vec<_>, Vec<_>) = chosen.into_iter().partition(FileRow::sealed);
    // A folder is made before what goes in it, and removed after it, the inner one first (they come by path).
    chosen.sort_by_key(|r| if !r.folder() { 1 } else if r.existed == 0 { 2 } else { 0 });
    let last = chosen.iter().take_while(|r| !r.folder() || r.existed != 0).count();
    chosen[last..].reverse();

    let gone = gone_copy(db, &chat_id).await?;

    // Snapshot the current state first, under a checkpoint of its own, so the
    // restore can itself be undone. Its turn id is the restore's own id, which
    // no agent turn can collide with.
    let undo_turn = new_id();
    let undo_id = open_checkpoint(db, &chat_id, &undo_turn, None, REVERT)
        .await?;
    for r in &chosen {
        store_state(db, "INSERT OR REPLACE", &undo_id, &r.path, &r.display_path, r.folder()).await?;
    }

    let mut files: Vec<_> =
        lost.into_iter().map(|r| RestoredFile { path: r.path, display_path: NO_NAME.into(), outcome: "skipped".into(), detail: Some(NAME_LOST.into()) }).collect();
    for r in chosen {
        let folder = r.folder();
        // An agent's edit between the look and the write would be lost. One at a time: nothing else is held.
        let _lease = crate::tools::filesystem::lease(&[PathBuf::from(&r.path)]).await;
        let now = state_of(Path::new(&r.path), folder);
        let as_left = r.as_left(now.as_deref());
        let asks = r.asks(now.as_deref());
        let elsewhere = r.elsewhere();
        // It was a file of its own, and the turn (or the app, putting a link back) left a link there.
        let was_plain = r.link.is_none() && r.led_to.is_some() && Path::new(&r.path).is_symlink();
        let FileRow { path, display_path, existed, before_hash, unstorable, undone: was_undone, mode, link, .. } = r;
        if gone.as_ref().is_some_and(|dir| path.starts_with(dir)) {
            files.push(RestoredFile { path, display_path, outcome: "skipped".into(), detail: Some(COPY_GONE.into()) });
            continue;
        }
        let p = Path::new(&path);

        // Already as the turn found it (that turn was reverted, or undone by
        // hand): nothing to put back and no edit to lose, so not a conflict.
        let at_before = if existed == 0 { now.is_none() } else { before_hash.is_some() && now == before_hash };
        if at_before {
            files.push(RestoredFile { path, display_path, outcome: "unchanged".into(), detail: None });
            continue;
        }

        // Undone before and edited since: there is no change of this turn's left to take out,
        // and forcing it would write over the later edit.
        // A folder that is there again is not the one that was removed.
        if was_undone && (as_left != Some(true) || folder) {
            files.push(RestoredFile { path, display_path, outcome: "unchanged".into(), detail: None });
            continue;
        }

        // Whatever is asked: that file isn't one the assistant changed.
        if elsewhere {
            files.push(RestoredFile {
                path,
                display_path,
                outcome: "skipped".into(),
                detail: Some("a link there now leads to another file than the one the assistant changed, so nothing was written".into()),
            });
            continue;
        }

        // Changed since the agent left it, or that can't be told.
        if !force && asks {
            files.push(RestoredFile {
                path,
                display_path,
                outcome: "conflict".into(),
                detail: Some(
                    if as_left.is_none() {
                        "the assistant was cut off before MultiZone noted how it left this file, so it can't tell whether \
                         you changed it since — restoring would discard such a change"
                    } else {
                        "changed since the assistant last wrote it, by you or by a command it ran — restoring \
                         would discard that change"
                    }
                    .into(),
                ),
            });
            continue;
        }

        if let Some(why) = unstorable {
            files.push(RestoredFile {
                path,
                display_path,
                outcome: "skipped".into(),
                detail: Some(format!("not captured: {why}")),
            });
            continue;
        }

        if folder {
            // Never with what is in it, and never a file that took its place.
            let done = if existed == 0 { std::fs::remove_dir(p) } else { std::fs::create_dir_all(named(&path, &display_path)) };
            let (outcome, detail) = match done {
                Ok(()) => (if existed == 0 { "deleted" } else { "restored" }, None),
                Err(_) if existed == 0 && std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_some()) => ("skipped", Some("the folder isn't empty, so it was left".to_string())),
                Err(e) => ("skipped", Some(format!("could not be {}: {e}", if existed == 0 { "removed" } else { "made" }))),
            };
            files.push(RestoredFile { path, display_path, outcome: outcome.into(), detail });
            continue;
        }

        // A file made through a link that led nowhere yet: the file goes, and the link stays.
        let through = p.is_symlink() && link.is_some();
        if existed == 0 && through && as_left != Some(true) {
            files.push(RestoredFile {
                path,
                display_path,
                outcome: "skipped".into(),
                detail: Some("it is a link, and the file it points to has changed since, so both were left".into()),
            });
            continue;
        }
        if existed == 0 {
            let made = if through { p.canonicalize() } else { Ok(p.to_path_buf()) };
            let outcome = match made.and_then(std::fs::remove_file) {
                Ok(()) => "deleted",
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => "unchanged",
                Err(e) => {
                    files.push(RestoredFile {
                        path,
                        display_path,
                        outcome: "skipped".into(),
                        detail: Some(format!("could not be removed: {e}")),
                    });
                    continue;
                }
            };
            files.push(RestoredFile { path, display_path, outcome: outcome.into(), detail: None });
            continue;
        }

        let Some(hash) = before_hash else {
            files.push(RestoredFile {
                path,
                display_path,
                outcome: "skipped".into(),
                detail: Some("its prior contents were never captured".into()),
            });
            continue;
        };
        if now.as_deref() == Some(hash.as_str()) {
            files.push(RestoredFile { path, display_path, outcome: "unchanged".into(), detail: None });
            continue;
        }
        // A link that went, or that a file has taken the place of, comes back as one. The file it points to is a path of its own, and is left as it is.
        if let Some(to) = link.filter(|_| !p.is_symlink()) {
            let (outcome, detail) = match link_back(&to, p) {
                Err(e) => ("skipped", Some(format!("it was a link to {to}, which could not be made again: {e}"))),
                Ok(()) if current_hash(p).as_deref() == Some(hash.as_str()) => ("restored", None),
                Ok(()) => ("restored", Some(format!("the link is back; {to}, which it points to, has changed since and was left as it is"))),
            };
            files.push(RestoredFile { path, display_path, outcome: outcome.into(), detail });
            continue;
        }
        let Some(blob) = blob_path(&hash).filter(|b| b.exists()) else {
            files.push(RestoredFile {
                path,
                display_path,
                outcome: "skipped".into(),
                detail: Some("its stored contents are no longer in the checkpoint store".into()),
            });
            continue;
        };
        let outcome = match std::fs::read(&blob).and_then(|bytes| {
            if hex(&Sha256::digest(&bytes)) != hash {
                return Err(std::io::Error::other("its stored copy is damaged, so the file was left as it is"));
            }
            let to = named(&path, &display_path);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if was_plain {
                let tmp = to.with_file_name(format!(".mz-{}.tmp", new_id()));
                crate::util::atomic::write(&tmp, &bytes)?;
                std::fs::rename(&tmp, &to).inspect_err(|_| _ = std::fs::remove_file(&tmp))?;
            } else {
                crate::util::atomic::write(&to, &bytes)?;
            }
            // A file that is still there keeps its own permissions; one made again had lost them.
            #[cfg(unix)]
            if let Some(mode) = mode.filter(|_| now.is_none()) {
                std::fs::set_permissions(&to, std::os::unix::fs::PermissionsExt::from_mode(mode))?;
            }
            #[cfg(not(unix))]
            let _ = mode;
            Ok(())
        }) {
            Ok(()) => RestoredFile { path, display_path, outcome: "restored".into(), detail: None },
            Err(e) => RestoredFile {
                path,
                display_path,
                outcome: "skipped".into(),
                detail: Some(format!("could not be written: {e}")),
            },
        };
        files.push(outcome);
    }

    // Restoring a restore's own checkpoint (or a rewind mark) puts the file back as it was when
    // that was taken, so it takes back every undo made since; any other restore is an undo.
    let label: Option<String> = sqlx::query_scalar("SELECT label FROM checkpoints WHERE id = ?1").bind(checkpoint_id).fetch_one(db).await?;
    let sql = if matches!(label.as_deref(), Some(REWIND_MARK | REVERT)) {
        "UPDATE checkpoint_files SET undone_by = NULL WHERE path = ?2 AND ?3 IS NOT NULL AND undone_by IN
           (SELECT id FROM checkpoints WHERE rowid >= (SELECT rowid FROM checkpoints WHERE id = ?1))"
    } else {
        "UPDATE checkpoint_files SET undone_by = ?3 WHERE checkpoint_id = ?1 AND path = ?2"
    };
    for f in files.iter().filter(|f| matches!(f.outcome.as_str(), "restored" | "deleted")) {
        // The swaps' rows too, or a later rewind calls the undone file "changed since".
        for id in std::iter::once(checkpoint_id).chain(swaps.iter().map(String::as_str)) {
            sqlx::query(sql).bind(id).bind(&f.path).bind(&undo_id).execute(db).await?;
        }
        // A removed folder is gone for every turn that made it: one that is there later is somebody else's.
        // shortcut: not for a chat that is locked now, whose undo could then remove an empty folder made there since. Note it when that chat is opened if it matters.
        if f.outcome == "deleted" {
            sqlx::query("UPDATE checkpoint_files SET undone_by = ?1 WHERE path = ?2 AND mode = ?3 AND existed = 0 AND undone_by IS NULL")
                .bind(&undo_id)
                .bind(&f.path)
                .bind(FOLDER)
                .execute(db)
                .await?;
        }
    }

    // Undoing this undo then stops at an edit made after it, like any other restore.
    seal_mark(db, &undo_id).await?;

    sqlx::query("UPDATE checkpoints SET restored_at = ?1 WHERE id = ?2")
        .bind(now_ts())
        .bind(checkpoint_id)
        .execute(db)
        .await?;

    Ok(RestoreReport {
        checkpoint_id: checkpoint_id.to_string(),
        files,
        undo_checkpoint_id: Some(undo_id),
    })
}

// ─── Rewinding to a point in the conversation ─────────────────────────────────
//
// "Branch from here" forks the conversation at a message; it has never had
// anything to say about the *files*, so a branch taken three turns back started
// its life with history from then and a working tree from now — which is the
// one combination that is true of no moment that ever existed.

/// The checkpoints for turns that came *after* `message_id` in this chat,
/// newest first — everything a rewind to that message would have to undo.
///
/// A checkpoint anchors to the assistant message its turn opened with; one that
/// never got anchored (a turn cancelled before it saved) is matched on its own
/// creation time instead, so a rewind doesn't step over it.
pub async fn since_message(
    db: &SqlitePool,
    chat_id: &str,
    message_id: &str,
) -> AppResult<Vec<Checkpoint>> {
    let pivot: Option<(i64,)> =
        sqlx::query_as("SELECT created_at FROM messages WHERE id = ?1 AND chat_id = ?2")
            .bind(message_id)
            .bind(chat_id)
            .fetch_optional(db)
            .await?;
    let Some((pivot_ts,)) = pivot else {
        return Err(AppError::NotFound(format!("message {message_id}")));
    };

    let all = list_for_chat(db, chat_id).await?;
    let mut keep = Vec::new();
    for cp in all {
        // A rewind mark records where the tree stood, it never moved it — so it
        // is not one of the changes a rewind has to undo. Leaving it in would
        // also consume the forward step of a rewind the user hasn't taken yet.
        // A restore's own undo is bookkeeping too: it knows no after-state, so
        // replaying it would overwrite a later hand edit without a conflict.
        if matches!(cp.label.as_deref(), Some(REWIND_MARK | REVERT)) {
            continue;
        }
        let anchor_ts = match &cp.message_id {
            Some(mid) => {
                let ts: Option<(i64,)> =
                    sqlx::query_as("SELECT created_at FROM messages WHERE id = ?1")
                        .bind(mid)
                        .fetch_optional(db)
                        .await?;
                // An anchor message that no longer exists (its turn was deleted)
                // falls back to the checkpoint's own time rather than vanishing
                // from the rewind.
                ts.map(|(t,)| t).unwrap_or(cp.place)
            }
            None => cp.place,
        };
        if anchor_ts > pivot_ts {
            keep.push(cp);
        }
    }
    // `list_for_chat` is already newest-first; the filter preserves that.
    Ok(keep)
}

/// Put the working tree back to how it stood at `message_id`.
///
/// Restores every later turn's checkpoint **newest first**, which is what makes
/// this work at all: each restore returns a file to the state the turn before it
/// left, so conflict detection stays meaningful the whole way down instead of
/// tripping on the app's own later edits. Only a file touched by something
/// *outside* the app reports a conflict, and it is left exactly as found unless
/// `force`.
///
/// Each restore is itself checkpointed by [`restore`], so a rewind is undoable
/// turn by turn like any other.
pub async fn restore_to_message(
    db: &SqlitePool,
    chat_id: &str,
    message_id: &str,
    force: bool,
) -> AppResult<Vec<RestoreReport>> {
    let mut reports = Vec::new();
    for cp in since_message(db, chat_id, message_id).await? {
        reports.push(restore(db, &cp.id, None, force).await?);
    }
    Ok(reports)
}

// ─── Rewind, and the way back out of one ──────────────────────────────────────
//
// Rewinding used to be reachable only as a side-effect of branching, and it was
// a one-way trip: putting the tree back three turns threw away everything those
// turns wrote, and "actually, I did want that edit" had no answer. A rewind now
// leaves a *mark* — one checkpoint holding the state of every path it is about
// to move, taken before it moves any of them — so walking forward again is the
// same restore in the other direction.

/// Label on the bookkeeping checkpoint a rewind leaves behind. Chosen so it is
/// distinguishable from a turn's checkpoint (labelled with the tool that opened
/// it) and from `restore`'s own per-restore undo (`revert`).
const REWIND_MARK: &str = "rewind";

/// Label on the checkpoint [`restore`] takes of the state it is about to replace.
const REVERT: &str = "revert";

/// The result of a rewind: what moved, and the mark it can be walked back from.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RewindReport {
    /// The mark to walk forward from, or `None` when the rewind found nothing
    /// to undo and so left no trace.
    pub mark_id: Option<String>,
    pub reports: Vec<RestoreReport>,
}

/// Whether this chat has a rewind that can be walked forward, and how much of
/// one — read by the transcript to decide whether to offer the button at all.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RewindStatus {
    pub can_forward: bool,
    /// Paths the forward step would put back.
    pub forward_files: i64,
    /// When the rewind that left this mark was taken.
    pub forward_at: Option<i64>,
    /// The message the rewind was taken at, so the transcript can offer the way
    /// forward at the same place the user asked to go back — and still offer it
    /// after a restart, which an in-memory note could not.
    pub forward_message_id: Option<String>,
}

/// Snapshot every path the coming rewind will touch, as one checkpoint.
///
/// `INSERT OR IGNORE`, not `OR REPLACE`: a path edited by several of the turns
/// being undone must be recorded once, at its *current* state, because that is
/// the single state walking forward has to get back to.
async fn mark_current(
    db: &SqlitePool,
    chat_id: &str,
    message_id: &str,
    later: &[Checkpoint],
) -> AppResult<String> {
    let mark_id = open_checkpoint(db, chat_id, &new_id(), None, REWIND_MARK).await?;
    // Anchored to the message the rewind was taken at, so the way forward is
    // offered where the user asked to go back. Harmless to `since_message`,
    // which skips marks outright.
    sqlx::query("UPDATE checkpoints SET message_id = ?1 WHERE id = ?2")
        .bind(message_id)
        .bind(&mark_id)
        .execute(db)
        .await?;
    for cp in later {
        for file in cp.files.iter().filter(|f| !is_sealed(&f.path)) {
            store_state(db, "INSERT OR IGNORE", &mark_id, &file.path, &file.display_path, file.folder).await?;
        }
    }
    Ok(mark_id)
}

/// Record what the rewind left on disk, so walking forward can tell a file the
/// user has since hand-edited from one that is still as the rewind left it.
async fn seal_mark(db: &SqlitePool, mark_id: &str) -> AppResult<()> {
    let paths: Vec<(String, Option<u32>)> =
        sqlx::query_as("SELECT path, mode FROM checkpoint_files WHERE checkpoint_id = ?1")
            .bind(mark_id)
            .fetch_all(db)
            .await?;
    for (path, mode) in paths {
        let after = after_of(Path::new(&path), mode == Some(FOLDER));
        sqlx::query(
            &format!("UPDATE checkpoint_files SET after_hash = ?1, {LED_TO} WHERE checkpoint_id = ?2 AND path = ?3"),
        )
        .bind(&after)
        .bind(mark_id)
        .bind(&path)
        .bind(leads_to(Path::new(&path)))
        .execute(db)
        .await?;
    }
    Ok(())
}

/// Put the working tree back to how it stood at `message_id`, reversibly.
///
/// [`restore_to_message`] with a mark taken first. A rewind that finds nothing
/// to undo leaves no mark, so the forward button never appears for a move that
/// never happened.
pub async fn rewind_to_message(
    db: &SqlitePool,
    chat_id: &str,
    message_id: &str,
    force: bool,
) -> AppResult<RewindReport> {
    let later = since_message(db, chat_id, message_id).await?;
    if later.is_empty() {
        return Ok(RewindReport { mark_id: None, reports: Vec::new() });
    }
    let mark_id = mark_current(db, chat_id, message_id, &later).await?;

    let mut reports = Vec::new();
    for cp in &later {
        reports.push(restore(db, &cp.id, None, force).await?);
    }
    // Every file was changed since, so nothing moved: there is no way forward to offer.
    if !reports.iter().flat_map(|r| &r.files).any(|f| matches!(f.outcome.as_str(), "restored" | "deleted")) {
        drop_checkpoints(db, vec![mark_id]).await?;
        return Ok(RewindReport { mark_id: None, reports });
    }
    seal_mark(db, &mark_id).await?;
    Ok(RewindReport { mark_id: Some(mark_id), reports })
}

/// The mark a forward step would act on: the newest rewind in this chat that
/// has not been walked forward yet.
async fn pending_mark(
    db: &SqlitePool,
    chat_id: &str,
) -> AppResult<Option<(String, i64, Option<String>)>> {
    let row: Option<(String, i64, Option<String>)> = sqlx::query_as(
        "SELECT id, created_at, message_id FROM checkpoints
          WHERE chat_id = ?1 AND label = ?2 AND restored_at IS NULL
          ORDER BY created_at DESC LIMIT 1",
    )
    .bind(chat_id)
    .bind(REWIND_MARK)
    .fetch_optional(db)
    .await?;
    Ok(row)
}

/// Walk the most recent rewind forward — back to the state the tree was in
/// before it. `None` when there is no rewind to undo.
///
/// Consumes the mark (the restore stamps `restored_at`), so successive calls
/// walk out through nested rewinds one at a time rather than repeating the
/// newest one. A forward that left a conflict keeps its mark, so the same
/// forward can be asked again with `force` to overwrite the edit (sweep 24).
pub async fn rewind_forward(
    db: &SqlitePool,
    chat_id: &str,
    force: bool,
) -> AppResult<Option<RestoreReport>> {
    let Some((mark_id, ..)) = pending_mark(db, chat_id).await? else {
        return Ok(None);
    };
    let report = restore(db, &mark_id, None, force).await?;
    if report.files.iter().any(|f| f.outcome == "conflict") {
        sqlx::query("UPDATE checkpoints SET restored_at = NULL WHERE id = ?1").bind(&mark_id).execute(db).await?;
    }
    Ok(Some(report))
}

/// Whether this chat has somewhere forward to go.
pub async fn rewind_status(db: &SqlitePool, chat_id: &str) -> AppResult<RewindStatus> {
    let Some((mark_id, created_at, message_id)) = pending_mark(db, chat_id).await? else {
        return Ok(RewindStatus::default());
    };
    let (files,): (i64,) =
        // Folders only where there is nothing else.
        sqlx::query_as("SELECT COALESCE(NULLIF(SUM(mode IS NOT ?2), 0), COUNT(*)) FROM checkpoint_files WHERE checkpoint_id = ?1")
            .bind(&mark_id)
            .bind(FOLDER)
            .fetch_one(db)
            .await?;
    Ok(RewindStatus {
        can_forward: true,
        forward_files: files,
        forward_at: Some(created_at),
        forward_message_id: message_id,
    })
}

// ─── Retention ────────────────────────────────────────────────────────────────
//
// A checkpoint store is the one part of the app that grows without anybody
// asking it to: every turn that writes a file adds to it, and nothing ever
// took anything away. The ceiling is a size rather than a count because that
// is the resource the user actually cares about — one turn that rewrote a
// 20 MB export is worth more disk than two hundred that touched a config file.

/// Keep-forever defaults would be dishonest, so both limits have a real value.
/// 30 days and 512 MB are generous for the case this feature exists for —
/// "I don't like what that run did, put it back" is a decision measured in
/// minutes, not months.
pub const DEFAULT_RETENTION_DAYS: i64 = 30;
pub const DEFAULT_MAX_MB: i64 = 512;

/// What the store is currently holding, for Settings → Data.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointUsage {
    pub checkpoints: i64,
    pub files: i64,
    /// Bytes on disk, counting shared content once — the store is
    /// content-addressed, so summing every row would report a number the disk
    /// does not agree with.
    pub bytes: i64,
    /// Creation time of the oldest checkpoint held, or `None` when empty.
    pub oldest_at: Option<i64>,
}

/// What a prune took away.
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PruneOutcome {
    pub removed_checkpoints: i64,
    pub removed_blobs: i64,
    pub freed_bytes: i64,
}

/// Distinct-blob bytes: what the store costs, not what the rows add up to.
async fn stored_bytes(db: &SqlitePool) -> AppResult<i64> {
    let total: Option<i64> = sqlx::query_scalar(
        "SELECT COALESCE(SUM(before_size), 0) FROM
           (SELECT DISTINCT before_hash, before_size FROM checkpoint_files
             WHERE before_hash IS NOT NULL)",
    )
    .fetch_one(db)
    .await?;
    Ok(total.unwrap_or(0))
}

pub async fn usage(db: &SqlitePool) -> AppResult<CheckpointUsage> {
    let checkpoints: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM checkpoints")
        .fetch_one(db)
        .await?;
    let files: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM checkpoint_files")
        .fetch_one(db)
        .await?;
    let oldest_at: Option<i64> = sqlx::query_scalar("SELECT MIN(created_at) FROM checkpoints")
        .fetch_optional(db)
        .await?
        .flatten();
    Ok(CheckpointUsage { checkpoints, files, bytes: stored_bytes(db).await?, oldest_at })
}

/// Drop checkpoints past the retention limits and garbage-collect their blobs.
///
/// Age first, then size, oldest first — the order a user would expect, and the
/// one that keeps the most recent (most likely to be reverted) work. **The
/// newest checkpoint is never pruned**, whatever the limits say: a ceiling of
/// zero should mean "keep almost nothing", not "the turn that just ran is
/// already irreversible".
///
/// `max_bytes` and `max_age_days` of `0` (or negative) mean no limit.
pub async fn prune(db: &SqlitePool, max_bytes: i64, max_age_days: i64) -> AppResult<PruneOutcome> {
    let ordered: Vec<(String, i64)> =
        sqlx::query_as("SELECT id, created_at FROM checkpoints ORDER BY created_at DESC")
            .fetch_all(db)
            .await?;
    // Nothing to do, and — with one checkpoint — nothing we are willing to do.
    if ordered.len() <= 1 {
        return Ok(PruneOutcome::default());
    }

    let cutoff = (max_age_days > 0).then(|| now_ts() - max_age_days * 86_400_000);
    let ceiling = (max_bytes > 0).then_some(max_bytes);

    // Walk newest → oldest, keeping until a limit is crossed. Sizes are summed
    // per checkpoint over blobs not already counted, so shared content is
    // charged to the newest checkpoint holding it — the one that would survive.
    let mut seen_hashes: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut running: i64 = 0;
    let mut doomed: Vec<String> = Vec::new();

    for (i, (id, created_at)) in ordered.iter().enumerate() {
        let rows: Vec<(Option<String>, Option<i64>)> = sqlx::query_as(
            "SELECT before_hash, before_size FROM checkpoint_files WHERE checkpoint_id = ?1",
        )
        .bind(id)
        .fetch_all(db)
        .await?;
        let mut own = 0i64;
        let mut hashes = Vec::new();
        for (hash, size) in rows {
            if let Some(h) = hash {
                if !seen_hashes.contains(&h) {
                    own += size.unwrap_or(0);
                    hashes.push(h);
                }
            }
        }

        let too_old = cutoff.is_some_and(|c| *created_at < c);
        let too_big = ceiling.is_some_and(|c| running + own > c);
        // `i > 0` is the newest-survives rule.
        if i > 0 && (too_old || too_big) {
            doomed.push(id.clone());
            continue;
        }
        running += own;
        seen_hashes.extend(hashes);
    }

    drop_checkpoints(db, doomed).await
}

/// A deleted chat can't be rewound: its checkpoints (copies of the user's files) go now, not when they age out.
/// Asks which chats are gone, so the sub-chats that cascaded with one are covered.
pub async fn forget_deleted_chats(db: &SqlitePool) -> AppResult<PruneOutcome> {
    let doomed = sqlx::query_scalar("SELECT id FROM checkpoints WHERE chat_id NOT IN (SELECT id FROM chats)").fetch_all(db).await?;
    drop_checkpoints(db, doomed).await
}

/// Remove these checkpoints, and the blobs nothing else refers to.
async fn drop_checkpoints(db: &SqlitePool, doomed: Vec<String>) -> AppResult<PruneOutcome> {
    if doomed.is_empty() {
        return Ok(PruneOutcome::default());
    }

    // Candidate blobs: everything the doomed checkpoints referenced. Deleting
    // the rows first means the "still referenced?" question is asked of the
    // store as it will be, not as it was.
    let mut candidates: std::collections::HashSet<(String, i64)> = std::collections::HashSet::new();
    for id in &doomed {
        let rows: Vec<(String, Option<i64>)> = sqlx::query_as(
            "SELECT before_hash, before_size FROM checkpoint_files
              WHERE checkpoint_id = ?1 AND before_hash IS NOT NULL",
        )
        .bind(id)
        .fetch_all(db)
        .await?;
        for (hash, size) in rows {
            candidates.insert((hash, size.unwrap_or(0)));
        }
        // `checkpoint_files` cascades on the foreign key, but the pragma is not
        // guaranteed on, so the child rows are deleted explicitly.
        sqlx::query("DELETE FROM checkpoint_files WHERE checkpoint_id = ?1")
            .bind(id)
            .execute(db)
            .await?;
        sqlx::query("DELETE FROM checkpoints WHERE id = ?1")
            .bind(id)
            .execute(db)
            .await?;
    }

    let mut removed_blobs = 0i64;
    let mut freed_bytes = 0i64;
    for (hash, size) in candidates {
        // One at a time, so a big clean-up doesn't hold up an edit.
        let _alone = STORE.write().await;
        let still: Option<(i64,)> =
            sqlx::query_as("SELECT 1 FROM checkpoint_files WHERE before_hash = ?1 LIMIT 1")
                .bind(&hash)
                .fetch_optional(db)
                .await?;
        if still.is_some() {
            continue;
        }
        if let Some(path) = blob_path(&hash) {
            if std::fs::remove_file(&path).is_ok() {
                removed_blobs += 1;
                freed_bytes += size;
            }
        }
    }

    Ok(PruneOutcome {
        removed_checkpoints: doomed.len() as i64,
        removed_blobs,
        freed_bytes,
    })
}

/// The user's configured limits, from the `app_settings` JSON the rest of the
/// app reads. Absent keys fall back to the defaults; an explicit `0` is "no
/// limit" and is honoured as written.
pub async fn configured_limits(db: &SqlitePool) -> (i64, i64) {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1")
        .bind("app_settings")
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    let v = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let read = |key: &str, default: i64| -> i64 {
        v.as_ref()
            .and_then(|v| v.get(key))
            .and_then(|n| n.as_i64())
            .filter(|n| *n >= 0)
            .unwrap_or(default)
    };
    let mb = read("checkpointMaxMb", DEFAULT_MAX_MB);
    (mb.saturating_mul(1024 * 1024), read("checkpointRetentionDays", DEFAULT_RETENTION_DAYS))
}

/// Prune to the user's configured limits. Called at startup and after a turn
/// that took a checkpoint, so the store stays bounded without the user ever
/// having to visit Settings.
pub async fn prune_to_settings(db: &SqlitePool) -> AppResult<PruneOutcome> {
    let (max_bytes, max_age_days) = configured_limits(db).await;
    prune(db, max_bytes, max_age_days).await
}

/// A file of a locked chat whose name is encrypted and doesn't open: how it is called, and why it can't be put back.
const NO_NAME: &str = "a file whose name can't be decrypted";
const NAME_LOST: &str = "its name is still encrypted: lock the chat and unlock it again. If that doesn't help, it can't be decrypted any more, and the file was left as it is";

/// Why nothing in a finished goal item's (or a compete candidate's) copy can be put back.
const COPY_GONE: &str = "these files were in this chat's own copy of the project, and that copy is gone";

/// The start of every key inside the chat's own copy of the project, once that copy has been cleared away. Its files are
/// missing because of that, not because anyone undid them, and putting one back would write where nobody looks.
pub(crate) async fn gone_copy(db: &SqlitePool, chat_id: &str) -> AppResult<Option<String>> {
    let dir: Option<Option<String>> = sqlx::query_scalar("SELECT work_dir FROM chats WHERE id = ?1").bind(chat_id).fetch_optional(db).await?;
    Ok(dir.flatten().filter(|d| !d.is_empty() && !Path::new(d).exists()).map(|d| key(Path::new(&d)) + "/"))
}

async fn chat_of(db: &SqlitePool, checkpoint_id: &str) -> AppResult<String> {
    let row: Option<(String,)> = sqlx::query_as("SELECT chat_id FROM checkpoints WHERE id = ?1")
        .bind(checkpoint_id)
        .fetch_optional(db)
        .await?;
    row.map(|(c,)| c)
        .ok_or_else(|| AppError::NotFound(format!("checkpoint {checkpoint_id}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    thread_local! {
        /// Files read by `current_hash`.
        pub(super) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    /// The blob store is process-global (a `OnceLock`, set once at startup), so
    /// the tests share one and each takes its own working directory inside it.
    /// Sharing the *store* is safe by construction — it is content-addressed,
    /// so two tests writing the same bytes are meant to collide.
    static TEST_ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();

    fn workspace(name: &str) -> PathBuf {
        let root = TEST_ROOT.get_or_init(|| tempfile::tempdir().unwrap());
        set_store_root(root.path().join("store"));
        let dir = root.path().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A checkpoint covers the tools that change files and nothing else. A read
    /// or a search taking a checkpoint would cost a hash of every file an agent
    /// looks at, which on a research turn is most of the project.
    #[test]
    fn only_mutating_tools_take_a_checkpoint() {
        let args = json!({ "path": "src/a.ts", "content": "x" });
        assert_eq!(mutating_paths("write", &args), vec!["src/a.ts"]);
        assert_eq!(mutating_paths("edit", &args), vec!["src/a.ts"]);
        assert_eq!(mutating_paths("delete_file", &args), vec!["src/a.ts"]);
        assert_eq!(mutating_paths("create_folder", &args), vec!["src/a.ts"]);
        assert!(mutating_paths("read", &args).is_empty());
        assert!(mutating_paths("grep", &args).is_empty());
        assert!(mutating_paths("smart_search", &args).is_empty());

        // A move changes both ends; a copy only writes its destination, so the
        // source needs no checkpoint.
        let two = json!({ "source_path": "a.ts", "destination_path": "b.ts" });
        assert_eq!(mutating_paths("move_file", &two), vec!["a.ts", "b.ts"]);
        assert_eq!(mutating_paths("copy_file", &two), vec!["b.ts"]);
    }

    /// A copy cut short (the disk was full when it was taken) was taken for the whole file from then on, and undo
    /// wrote the stump over the user's file.
    #[test]
    fn a_file_put_back_on_windows_has_the_letters_it_was_called_by() {
        let key = r"C:\Work\Tides\docs\notes\readme.md";
        for (missing, display, want) in [
            (1, "docs/notes/README.md", r"C:\Work\Tides\docs\notes\README.md"),
            (2, r"Docs\Notes\README.md", r"C:\Work\Tides\docs\Notes\README.md"), // `docs` is there: it keeps its name
            (3, "./README.md", r"C:\Work\Tides\docs\notes\README.md"),
            (1, "another.md", key),
            (0, "README.md", key),
        ] {
            assert_eq!(spelled(key, missing, display), want, "{display}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_key_names_the_file_that_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let (there, new) = (dir.path().join("ReadMe.md"), dir.path().join("Sub").join("New.md"));
        std::fs::write(&there, "x").unwrap();
        for f in [&there, &new] {
            assert!(named(&key(f), &f.to_string_lossy()).ends_with(f.strip_prefix(dir.path()).unwrap()), "{f:?}");
        }
    }

    #[tokio::test]
    async fn a_stored_copy_cut_short_is_never_restored() {
        let (db, dir) = (pool().await, workspace("cut-short"));
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        let file = dir.join("a.txt");
        let args = json!({ "path": file.to_str().unwrap(), "content": "x" });
        let whole = "the whole of the user's file, cut short once";
        let blob = blob_path(&hex(&Sha256::digest(whole))).unwrap();
        std::fs::create_dir_all(blob.parent().unwrap()).unwrap();
        std::fs::write(&blob, "").unwrap();

        std::fs::write(&file, whole).unwrap();
        capture(&db, "c", "t1", None, "write", &args, None).await.unwrap();
        assert_eq!(std::fs::read_to_string(&blob).unwrap(), whole, "the stump was replaced");
        std::fs::write(&file, "x").unwrap();
        let id: String = sqlx::query_scalar("SELECT id FROM checkpoints").fetch_one(&db).await.unwrap();
        // Damaged after it was taken: the file is left alone, and the report says why.
        std::fs::write(&blob, "the whole").unwrap();
        let report = restore(&db, &id, None, true).await.unwrap();
        assert_eq!((report.files[0].outcome.as_str(), std::fs::read_to_string(&file).unwrap().as_str()), ("skipped", "x"));
        // Whole again: it comes back.
        std::fs::write(&blob, whole).unwrap();
        restore(&db, &id, None, true).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), whole);
    }

    /// The whole point: an edit lands, the user dislikes it, the file comes back.
    #[tokio::test]
    async fn an_edited_file_is_restored_to_its_prior_contents() {
        let dir = workspace("an_edited_file_is_restored_to_its_prior_contents");
        let db = pool().await;

        let file = dir.join("notes.md");
        std::fs::write(&file, "original").unwrap();
        let args = json!({ "path": file.to_string_lossy() });

        capture(&db, "chat1", "turn1", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "the agent's version").unwrap();
        record_after(&db, "chat1", "turn1", None, "edit", &args, None).await.unwrap();

        let id = find_checkpoint(&db, "chat1", "turn1", None).await.unwrap().unwrap();
        let report = restore(&db, &id, None, false).await.unwrap();

        assert_eq!(report.files.len(), 1);
        assert_eq!(report.files[0].outcome, "restored");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "original");
    }

    /// `~/x`, `/x` and `project-name/x` are read as files of the project; so are they undone. A file made that way is gone by then
    /// for the next reading of its name, so the name is read once.
    #[tokio::test]
    async fn a_file_named_another_way_is_put_back() {
        use crate::tools::filesystem as fs;
        let (db, dir) = (pool().await, workspace("spelled").join("proj"));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        let (project, file, cfg) = (dir.to_str(), dir.join("docs/a.txt"), Value::Null);
        let forms = ["docs/a.txt", "./docs/a.txt", "~/docs/a.txt", "/docs/a.txt", "proj/docs/a.txt"];
        for (i, path) in forms.iter().enumerate() {
            for name in ["write", "edit", "delete_file", "move_file", "new"] {
                let (chat, was) = (format!("c{i}{name}"), (name != "new").then_some("one\n"));
                // Nothing there yet to tell `proj/docs/a.txt` from a folder of that name.
                if name == "new" && path.starts_with("proj") {
                    continue;
                }
                let _ = std::fs::remove_file(dir.join("moved.txt"));
                match was {
                    Some(text) => std::fs::write(&file, text).unwrap(),
                    None => { let _ = std::fs::remove_file(&file); }
                }
                fs::note_seen(&chat, &file);
                let args = serde_json::json!({ "path": path, "content": "two\n", "old_text": "one", "new_text": "two", "from": path, "to": "~/moved.txt" });
                let tool = if name == "new" { "write" } else { name };
                let files = targets(tool, &args, &cfg, project);
                assert_eq!(files[0].0.trim_start_matches("./"), "docs/a.txt", "shown by its place in the project");
                capture_files(&db, &chat, "t", None, tool, &files).await.unwrap();
                let out = match tool {
                    "write" => fs::create_file(&args, &cfg, project, &chat).await,
                    "edit" => fs::edit_file(&args, &cfg, project, &chat).await,
                    "delete_file" => fs::delete_file(&args, &cfg, project).await,
                    _ => fs::move_file(&args, &cfg, project).await,
                }.unwrap();
                assert!(out.contains("\"ok\":true"), "{name} {path}: {out}");
                record_files(&db, &chat, "t", None, &files).await.unwrap();
                let now = || std::fs::read_to_string(&file).ok();
                let left = now();
                assert_ne!(left.as_deref(), was);

                let listed = list_for_chat(&db, &chat).await.unwrap();
                assert!(listed[0].files.iter().any(|f| f.path == key(&file) && !f.diverged && !f.undone), "{name} {path}: {listed:?}");
                let undo = restore(&db, &listed[0].id, None, false).await.unwrap();
                assert_eq!((now().as_deref(), dir.join("moved.txt").exists()), (was, false), "{name} {path} undone");
                restore(&db, &undo.undo_checkpoint_id.unwrap(), None, false).await.unwrap();
                assert_eq!((now(), dir.join("moved.txt").exists()), (left, name == "move_file"), "{name} {path} redone");
                assert!(!dir.join("~").exists() && !dir.join("proj").exists());
            }
        }
        assert!(targets("write", &serde_json::json!({ "path": "/etc/hosts" }), &cfg, project).is_empty(), "the tool refuses it");
    }

    /// A call that left the file as it was (an edit refused as a conflict)
    /// leaves nothing to list or revert, even when another chat changed it.
    #[tokio::test]
    async fn a_call_that_changed_nothing_leaves_no_checkpoint() {
        let dir = workspace("a_call_that_changed_nothing_leaves_no_checkpoint");
        let db = pool().await;
        let file = dir.join("shared.md");
        std::fs::write(&file, "theirs").unwrap();
        let args = json!({ "path": file.to_string_lossy() });
        capture(&db, "chat1", "turn1", None, "edit", &args, None).await.unwrap();
        record_after(&db, "chat1", "turn1", None, "edit", &args, None).await.unwrap();
        assert!(find_checkpoint(&db, "chat1", "turn1", None).await.unwrap().is_none());
        let missing = json!({ "path": dir.join("never.md").to_string_lossy() });
        capture(&db, "chat1", "turn1", None, "write", &missing, None).await.unwrap();
        record_after(&db, "chat1", "turn1", None, "write", &missing, None).await.unwrap();
        assert!(find_checkpoint(&db, "chat1", "turn1", None).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_change_that_cannot_be_undone_says_why_each_time() {
        let dir = workspace("a_change_that_cannot_be_undone_says_why_each_time");
        let db = pool().await;
        let (big, small) = (dir.join("big.bin"), dir.join("small.txt"));
        std::fs::File::create(&big).unwrap().set_len(MAX_BLOB_BYTES + (1 << 20)).unwrap();
        std::fs::write(&small, "a").unwrap();
        let args = json!({ "path": big.to_string_lossy() });
        for _ in 0..2 {
            let why = capture(&db, "chat1", "turn1", None, "write", &args, None).await.unwrap();
            assert_eq!(why.as_deref(), Some("it is 33 MB, and undo copies stop at 32 MB"));
        }
        let fine = json!({ "path": small.to_string_lossy() });
        assert_eq!(capture(&db, "chat1", "turn1", None, "write", &fine, None).await.unwrap(), None);
        let folder = json!({ "path": dir.to_string_lossy() });
        assert_eq!(capture(&db, "chat1", "turn2", None, "create_folder", &folder, None).await.unwrap(), None, "it is there already");
    }

    /// A finished goal item's copy of the project is cleared away: its merged work must not read as undone, nor be written back there.
    #[tokio::test]
    async fn work_in_a_copy_that_is_gone_is_neither_undone_nor_put_back() {
        let dir = workspace("work_in_a_copy_that_is_gone").join("item-1");
        std::fs::create_dir_all(&dir).unwrap();
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, work_dir, created_at, updated_at) VALUES ('c', 't', ?1, 0, 0)").bind(dir.to_str()).execute(&db).await.unwrap();
        let (old, new) = (dir.join("old.txt"), dir.join("new.txt"));
        std::fs::write(&old, "a").unwrap();
        for (file, content) in [(&old, "b"), (&new, "n")] {
            let args = json!({ "path": file.to_str().unwrap(), "content": content });
            capture(&db, "c", "t1", None, "write", &args, None).await.unwrap();
            std::fs::write(file, content).unwrap();
            record_after(&db, "c", "t1", None, "write", &args, None).await.unwrap();
        }
        assert!(list_for_chat(&db, "c").await.unwrap()[0].files.iter().all(|f| f.unstorable.is_none()));
        assert!(gone_copy(&db, "c").await.unwrap().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(gone_copy(&db, "c").await.unwrap().is_some()); // the Files panel asks for nothing there
        let c = list_for_chat(&db, "c").await.unwrap().remove(0);
        assert_eq!(
            c.files.iter().map(|f| (f.change.as_str(), f.undone, f.diverged, f.unstorable.as_deref())).collect::<Vec<_>>(),
            [("created", false, false, Some(COPY_GONE)), ("changed", false, false, Some(COPY_GONE))]
        );
        assert!(restore(&db, &c.id, None, true).await.unwrap().files.iter().all(|f| f.outcome == "skipped"));
        assert!(!dir.exists());
    }

    /// One multi-file edit is one change: the turn's checkpoint holds every
    /// file it named, and a restore puts them all back.
    #[tokio::test]
    async fn a_multi_file_edit_is_checkpointed_and_restored_whole() {
        let dir = workspace("a_multi_file_edit_is_checkpointed_and_restored_whole");
        let db = pool().await;
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        std::fs::write(&a, "a\n").unwrap();
        std::fs::write(&b, "b\n").unwrap();
        let args = json!({ "path": a.to_string_lossy(), "edits": [
            { "old_text": "a", "new_text": "A" },
            { "path": b.to_string_lossy(), "old_text": "b", "new_text": "B" },
        ]});
        assert_eq!(mutating_paths("edit", &args).len(), 2);

        capture(&db, "chat1", "turn1", None, "edit", &args, None).await.unwrap();
        std::fs::write(&a, "A\n").unwrap();
        std::fs::write(&b, "B\n").unwrap();
        record_after(&db, "chat1", "turn1", None, "edit", &args, None).await.unwrap();

        let id = find_checkpoint(&db, "chat1", "turn1", None).await.unwrap().unwrap();
        let report = restore(&db, &id, None, false).await.unwrap();
        assert_eq!(report.files.len(), 2);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b\n");
    }

    /// A crash takes a turn's in-memory change tracker with it; the resume rebuilds
    /// the turn's changed files from its checkpoint, once.
    #[tokio::test]
    async fn a_crashed_turns_changed_files_come_back_from_its_checkpoint() {
        let dir = workspace("a_crashed_turns_changed_files_come_back_from_its_checkpoint");
        let db = pool().await;

        let edited = dir.join("notes.md");
        std::fs::write(&edited, "one\n").unwrap();
        let created = dir.join("crash.txt");
        // A turn's checkpoint carries its zone, and two zones touching one file list it once.
        for (tool, file, zone) in [("edit", &edited, Some("z1")), ("write", &created, Some("z1")), ("edit", &edited, Some("z2"))] {
            let args = json!({ "path": file.to_string_lossy() });
            capture(&db, "chat1", "turn1", zone, tool, &args, None).await.unwrap();
            std::fs::write(file, "one\ntwo\n").unwrap();
            record_after(&db, "chat1", "turn1", zone, tool, &args, None).await.unwrap();
        }

        // The crash came before the checkpoint was linked; the turn's first answer anchors it.
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('chat1', 't', 0, 0)").execute(&db).await.unwrap();
        crate::events::record(&db, "chat1", Some("turn1"), None, "turn_start", "started", None).await;
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m1', 'chat1', 'assistant', '[]', ?1)")
            .bind(i64::MAX / 2)
            .execute(&db)
            .await
            .unwrap();

        let files = crate::turn_changes::record_from_checkpoint(&db, "chat1", "turn1").await;
        let mut got: Vec<_> = files.iter().map(|f| (f.change.as_str(), f.added, f.removed)).collect();
        got.sort();
        assert_eq!(got, vec![("changed", Some(1), Some(0)), ("created", Some(2), Some(0))]);
        assert!(crate::turn_changes::record_from_checkpoint(&db, "chat1", "turn1").await.is_empty());
        let id = find_checkpoint(&db, "chat1", "turn1", Some("z1")).await.unwrap().unwrap();
        let linked: Option<String> = sqlx::query_scalar("SELECT message_id FROM checkpoints WHERE id = ?1").bind(&id).fetch_one(&db).await.unwrap();
        assert_eq!(linked.as_deref(), Some("m1"));
        let listed = crate::turn_changes::list(&db, "chat1").await.unwrap();
        assert_eq!((listed.len(), listed[0].message_id.as_deref(), listed[0].files.len()), (1, Some("m1"), 2));
    }

    /// Undone, then edited again: the old change must not offer an Undo that writes over the edit.
    #[tokio::test]
    async fn an_undone_change_stays_undone_after_a_later_edit() {
        let dir = workspace("an_undone_change_stays_undone_after_a_later_edit");
        let db = pool().await;
        let file = dir.join("note.txt");
        std::fs::write(&file, "zero").unwrap();
        let args = json!({ "path": file.to_string_lossy() });
        capture(&db, "c", "t1", None, "write", &args, None).await.unwrap();
        std::fs::write(&file, "one").unwrap();
        record_after(&db, "c", "t1", None, "write", &args, None).await.unwrap();
        let id = find_checkpoint(&db, "c", "t1", None).await.unwrap().unwrap();
        let undone = restore(&db, &id, None, false).await.unwrap().undo_checkpoint_id.unwrap();
        std::fs::write(&file, "two").unwrap();

        let row = |list: Vec<Checkpoint>| list.into_iter().find(|c| c.id == id).map(|c| (c.files[0].undone, c.files[0].diverged)).unwrap();
        assert_eq!(row(list_for_chat(&db, "c").await.unwrap()), (true, false));
        assert_eq!(restore(&db, &id, None, true).await.unwrap().files[0].outcome, "unchanged");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
        // Undoing the undo puts the change back, and it can be undone again.
        restore(&db, &undone, None, true).await.unwrap();
        std::fs::write(&file, "one").unwrap();
        assert_eq!(row(list_for_chat(&db, "c").await.unwrap()), (false, false));

        // Taking back a later turn's undo leaves this one undone.
        restore(&db, &id, None, true).await.unwrap();
        std::fs::write(&file, "two").unwrap();
        capture(&db, "c", "t2", None, "write", &args, None).await.unwrap();
        std::fs::write(&file, "three").unwrap();
        record_after(&db, "c", "t2", None, "write", &args, None).await.unwrap();
        let second = find_checkpoint(&db, "c", "t2", None).await.unwrap().unwrap();
        let back = restore(&db, &second, None, false).await.unwrap().undo_checkpoint_id.unwrap();
        restore(&db, &back, None, true).await.unwrap();
        assert_eq!(row(list_for_chat(&db, "c").await.unwrap()), (true, false));
    }

    /// A file the turn *created* did not exist before, so putting it back means
    /// removing it — the case a naive "write the old contents" restore misses
    /// entirely, leaving the agent's new file behind.
    #[tokio::test]
    async fn a_created_file_is_removed_on_restore() {
        let dir = workspace("a_created_file_is_removed_on_restore");
        let db = pool().await;

        let file = dir.join("new.txt");
        let args = json!({ "path": file.to_string_lossy() });

        capture(&db, "chat1", "turn1", None, "write", &args, None).await.unwrap();
        std::fs::write(&file, "brand new").unwrap();
        record_after(&db, "chat1", "turn1", None, "write", &args, None).await.unwrap();

        let id = find_checkpoint(&db, "chat1", "turn1", None).await.unwrap().unwrap();
        let report = restore(&db, &id, None, false).await.unwrap();

        assert_eq!(report.files[0].outcome, "deleted");
        assert!(!file.exists());
    }

    /// Several mutating calls in one turn extend one checkpoint, so "revert this
    /// turn" is one action — and the pre-state kept is the state before the
    /// *turn*, not before the second edit of the same file.
    #[tokio::test]
    async fn a_turn_is_one_checkpoint_holding_the_pre_turn_state() {
        let dir = workspace("a_turn_is_one_checkpoint_holding_the_pre_turn_state");
        let db = pool().await;

        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "a original").unwrap();
        std::fs::write(&b, "b original").unwrap();
        let arg_a = json!({ "path": a.to_string_lossy() });
        let arg_b = json!({ "path": b.to_string_lossy() });

        capture(&db, "c", "t", None, "edit", &arg_a, None).await.unwrap();
        std::fs::write(&a, "first edit").unwrap();
        record_after(&db, "c", "t", None, "edit", &arg_a, None).await.unwrap();
        // Same file again, later in the same turn: the pre-state must not be
        // overwritten with "first edit".
        capture(&db, "c", "t", None, "edit", &arg_a, None).await.unwrap();
        std::fs::write(&a, "second edit").unwrap();
        record_after(&db, "c", "t", None, "edit", &arg_a, None).await.unwrap();
        capture(&db, "c", "t", None, "edit", &arg_b, None).await.unwrap();
        std::fs::write(&b, "b edited").unwrap();
        record_after(&db, "c", "t", None, "edit", &arg_b, None).await.unwrap();

        let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM checkpoints")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(count.0, 1, "one turn, one checkpoint");

        let id = find_checkpoint(&db, "c", "t", None).await.unwrap().unwrap();
        restore(&db, &id, None, false).await.unwrap();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a original");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b original");
    }

    /// A file the user edited by hand after the agent left it is never
    /// clobbered. This is the failure the feature must not have: an undo that
    /// silently discards the user's own work is worse than no undo.
    #[tokio::test]
    async fn a_file_edited_after_the_turn_is_reported_not_overwritten() {
        let dir = workspace("a_file_edited_after_the_turn_is_reported_not_overwritten");
        let db = pool().await;

        let file = dir.join("notes.md");
        std::fs::write(&file, "original").unwrap();
        let args = json!({ "path": file.to_string_lossy() });

        capture(&db, "c", "t", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "the agent's version").unwrap();
        record_after(&db, "c", "t", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "and then the user's own edit").unwrap();

        let id = find_checkpoint(&db, "c", "t", None).await.unwrap().unwrap();
        let report = restore(&db, &id, None, false).await.unwrap();
        assert_eq!(report.files[0].outcome, "conflict");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "and then the user's own edit",
        );

        // Told what it is, the user can still insist.
        let report = restore(&db, &id, None, true).await.unwrap();
        assert_eq!(report.files[0].outcome, "restored");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "original");
    }

    /// Restoring is itself checkpointed, so a revert can be reverted.
    #[tokio::test]
    async fn undo_is_undoable() {
        let dir = workspace("undo_is_undoable");
        let db = pool().await;

        let file = dir.join("notes.md");
        std::fs::write(&file, "original").unwrap();
        let args = json!({ "path": file.to_string_lossy() });

        capture(&db, "c", "t", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "agent version").unwrap();
        record_after(&db, "c", "t", None, "edit", &args, None).await.unwrap();

        let id = find_checkpoint(&db, "c", "t", None).await.unwrap().unwrap();
        let report = restore(&db, &id, None, false).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "original");

        let undo = report.undo_checkpoint_id.unwrap();
        restore(&db, &undo, None, true).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "agent version");
    }

    /// A turn that took five steps offers one revert, anchored at the message
    /// it opened with — not one per step, and not moving to the last step's
    /// message as the turn goes on.
    #[tokio::test]
    async fn a_turn_is_anchored_to_its_first_assistant_message() {
        let dir = workspace("a_turn_is_anchored_to_its_first_assistant_message");
        let db = pool().await;

        let file = dir.join("a.txt");
        std::fs::write(&file, "before").unwrap();
        capture(&db, "c", "t", None, "edit", &json!({ "path": file.to_string_lossy() }), None)
            .await
            .unwrap();
        std::fs::write(&file, "after").unwrap();

        link_message(&db, "c", "t", None, "msg-step-1").await.unwrap();
        link_message(&db, "c", "t", None, "msg-step-2").await.unwrap();

        let list = list_for_chat(&db, "c").await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].message_id.as_deref(), Some("msg-step-1"));

        // A turn that changed nothing has no checkpoint to anchor, and saying so
        // must not be an error — that is the overwhelming majority of turns.
        link_message(&db, "c", "quiet-turn", None, "msg").await.unwrap();
        assert_eq!(list_for_chat(&db, "c").await.unwrap().len(), 1);
    }

    /// The listing tells the transcript what each path's state is *now*, so a
    /// file the user edited since the turn is flagged before they click revert
    /// rather than after.
    #[tokio::test]
    async fn listing_flags_a_path_that_diverged_since_the_turn() {
        let dir = workspace("listing_flags_a_path_that_diverged_since_the_turn");
        let db = pool().await;

        let calm = dir.join("calm.txt");
        let touched = dir.join("touched.txt");
        std::fs::write(&calm, "before").unwrap();
        std::fs::write(&touched, "before").unwrap();
        for f in [&calm, &touched] {
            let args = json!({ "path": f.to_string_lossy() });
            capture(&db, "c", "t", None, "edit", &args, None).await.unwrap();
            std::fs::write(f, "the agent's version").unwrap();
            record_after(&db, "c", "t", None, "edit", &args, None).await.unwrap();
        }
        std::fs::write(&touched, "and then the user's own edit").unwrap();

        let list = list_for_chat(&db, "c").await.unwrap();
        let files = &list[0].files;
        assert_eq!(files.len(), 2);
        let by_name = |n: &str| files.iter().find(|f| f.display_path.ends_with(n)).unwrap();
        assert!(!by_name("calm.txt").diverged);
        assert!(by_name("touched.txt").diverged);
        assert_eq!(by_name("calm.txt").change, "changed");
        assert!(!files.iter().any(|f| f.undone));

        // Put back the way it was before the turn: nothing to lose, so not
        // flagged — the transcript otherwise warns about the revert itself.
        std::fs::write(&touched, "before").unwrap();
        let list = list_for_chat(&db, "c").await.unwrap();
        assert!(!list[0].files.iter().any(|f| f.diverged));
        assert_eq!(list[0].files.iter().map(|f| (f.display_path.ends_with("touched.txt"), f.undone)).collect::<Vec<_>>(), [(false, false), (true, true)]);
    }

    /// Insert a message row, since a rewind is addressed by message and the
    /// engine reads their timestamps to order the turns.
    async fn message(db: &SqlitePool, chat: &str, id: &str, ts: i64) {
        // `messages` keys to `chats`, so the row has to exist first.
        sqlx::query(
            "INSERT OR IGNORE INTO chats (id, title, created_at, updated_at)
             VALUES (?1, 'test', ?2, ?2)",
        )
        .bind(chat)
        .bind(ts)
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, created_at)
             VALUES (?1, ?2, 'assistant', '', ?3)",
        )
        .bind(id)
        .bind(chat)
        .bind(ts)
        .execute(db)
        .await
        .unwrap();
    }

    /// Another chat's edit of the same file while this one's call is under way: undo asks before it takes that out.
    #[tokio::test]
    async fn an_edit_by_another_chat_at_the_same_moment_is_not_undone_unasked() {
        use crate::tools::filesystem as fs;
        let db = pool().await;
        for (i, (before, after)) in [(false, false), (true, false), (false, true)].into_iter().enumerate() {
            let file = workspace(&format!("same-moment-{i}")).join("shared.md");
            let was = (0..40).map(|n| format!("line {n}\n")).collect::<String>();
            std::fs::write(&file, &was).unwrap();
            let (a, b, turn) = (format!("same-a{i}"), format!("same-b{i}"), format!("same-t{i}"));
            for c in [&a, &b] {
                sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(c).execute(&db).await.unwrap();
                fs::note_seen(c, &file);
            }
            let edit = |line: usize, by: &str| json!({ "path": file.to_string_lossy(), "old_text": format!("line {line}\n"), "new_text": format!("{by}\n") });
            let (mine, theirs, none) = (edit(2, "mine"), edit(30, "theirs"), Value::Null);
            let ok = |out: AppResult<String>| assert!(out.unwrap().contains("\"ok\":true"));
            around(&db, &a, &turn, None, "edit", literal("edit", &mine, None), async {
                if before { ok(fs::edit_file(&theirs, &none, file.parent().unwrap().to_str(), &b).await) }
                ok(fs::edit_file(&mine, &none, file.parent().unwrap().to_str(), &a).await);
                if after { ok(fs::edit_file(&theirs, &none, file.parent().unwrap().to_str(), &b).await) }
            })
            .await;
            let id = find_checkpoint(&db, &a, &turn, None).await.unwrap().unwrap();
            let done = restore(&db, &id, None, false).await.unwrap().files.remove(0).outcome;
            let now = std::fs::read_to_string(&file).unwrap();
            if before || after {
                assert!(done == "conflict" && now.contains("theirs") && now.contains("mine"), "{before} {after}: {done}");
            } else {
                assert_eq!((done.as_str(), now), ("restored", was));
            }
        }
    }

    /// Every file changed since, so the rewind moved nothing: there is no way forward to offer.
    #[tokio::test]
    async fn a_rewind_that_moved_nothing_leaves_no_mark() {
        let dir = workspace("a_rewind_that_moved_nothing_leaves_no_mark");
        let db = pool().await;
        let file = dir.join("notes.md");
        std::fs::write(&file, "base").unwrap();
        let args = json!({ "path": file.to_string_lossy() });
        message(&db, "c", "pivot", 100).await;
        capture(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "agent").unwrap();
        record_after(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "mine").unwrap();
        let r = rewind_to_message(&db, "c", "pivot", false).await.unwrap();
        assert_eq!((r.mark_id, r.reports[0].files[0].outcome.as_str()), (None, "conflict"));
        assert!(!rewind_status(&db, "c").await.unwrap().can_forward);
        // Asked again with force, it moves, and can be walked back.
        assert!(rewind_to_message(&db, "c", "pivot", true).await.unwrap().mark_id.is_some());
        assert!(rewind_status(&db, "c").await.unwrap().can_forward);
    }

    /// Branching three turns back and rewinding to that point puts the tree
    /// where the copied history says it was. The reason this needs its own test
    /// rather than falling out of `restore`: the turns have to be undone
    /// newest-first, and getting that backwards leaves the file holding the
    /// *middle* turn's work while reporting success.
    #[tokio::test]
    async fn rewinding_to_a_message_undoes_every_later_turn_in_order() {
        let dir = workspace("rewinding_to_a_message_undoes_every_later_turn_in_order");
        let db = pool().await;

        let file = dir.join("draft.md");
        std::fs::write(&file, "the state at the branch point").unwrap();
        let args = json!({ "path": file.to_string_lossy() });

        message(&db, "c", "msg-pivot", 100).await;

        // Three later turns, each rewriting the same file.
        for (i, text) in ["first rewrite", "second rewrite", "third rewrite"].iter().enumerate() {
            let turn = format!("t{i}");
            capture(&db, "c", &turn, None, "edit", &args, None).await.unwrap();
            std::fs::write(&file, text).unwrap();
            record_after(&db, "c", &turn, None, "edit", &args, None).await.unwrap();
            let mid = format!("msg-{i}");
            message(&db, "c", &mid, 200 + i as i64).await;
            link_message(&db, "c", &turn, None, &mid).await.unwrap();
        }

        let later = since_message(&db, "c", "msg-pivot").await.unwrap();
        assert_eq!(later.len(), 3, "every turn after the pivot");
        assert!(later.iter().all(|c| !c.files[0].left_by_rewind), "nobody else edited it, so nothing is said to stay: {later:?}");
        assert_eq!(later.iter().filter(|c| c.files[0].diverged).count(), 2, "though each but the last was changed again");

        let reports = restore_to_message(&db, "c", "msg-pivot", false).await.unwrap();
        assert_eq!(reports.len(), 3);
        assert!(
            reports.iter().all(|r| r.files.iter().all(|f| f.outcome == "restored")),
            "no conflicts: each turn hands the one before it the state it expects",
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "the state at the branch point",
        );
    }

    /// A second rewind after walking forward must not replay the first one's
    /// bookkeeping: those undo checkpoints know no after-state, so they wrote
    /// over a hand edit made in between instead of reporting a conflict.
    #[tokio::test]
    async fn a_rewind_after_a_forward_keeps_a_hand_edit() {
        let dir = workspace("a_rewind_after_a_forward_keeps_a_hand_edit");
        let db = pool().await;
        let file = dir.join("notes.md");
        std::fs::write(&file, "base").unwrap();
        let args = json!({ "path": file.to_string_lossy() });
        message(&db, "c", "pivot", 100).await;
        capture(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "agent").unwrap();
        record_after(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        message(&db, "c", "m0", 200).await;
        link_message(&db, "c", "t0", None, "m0").await.unwrap();

        rewind_to_message(&db, "c", "pivot", false).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "base");
        rewind_forward(&db, "c", false).await.unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "agent");
        assert_eq!(since_message(&db, "c", "pivot").await.unwrap().len(), 1, "only the turn");

        std::fs::write(&file, "mine").unwrap();
        assert!(since_message(&db, "c", "pivot").await.unwrap()[0].files[0].left_by_rewind);
        let r = rewind_to_message(&db, "c", "pivot", false).await.unwrap();
        assert_eq!(r.reports.len(), 1);
        assert_eq!(r.reports[0].files[0].outcome, "conflict");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
    }

    /// A forward that meets a hand edit leaves it and keeps the way forward
    /// open; asked again with force, it overwrites the edit and is used up.
    #[tokio::test]
    async fn a_forward_that_conflicts_can_be_forced_after() {
        let dir = workspace("a_forward_that_conflicts_can_be_forced_after");
        let db = pool().await;
        let file = dir.join("notes.md");
        std::fs::write(&file, "base").unwrap();
        let args = json!({ "path": file.to_string_lossy() });
        message(&db, "c", "pivot", 100).await;
        capture(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "agent").unwrap();
        record_after(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        message(&db, "c", "m0", 200).await;
        link_message(&db, "c", "t0", None, "m0").await.unwrap();

        rewind_to_message(&db, "c", "pivot", false).await.unwrap();
        std::fs::write(&file, "mine").unwrap();
        let first = rewind_forward(&db, "c", false).await.unwrap().unwrap();
        assert_eq!(first.files[0].outcome, "conflict");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
        assert!(rewind_status(&db, "c").await.unwrap().can_forward, "still there to force");

        let forced = rewind_forward(&db, "c", true).await.unwrap().unwrap();
        assert_eq!(forced.files[0].outcome, "restored");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "agent");
        assert!(!rewind_status(&db, "c").await.unwrap().can_forward);
        assert!(rewind_forward(&db, "c", true).await.unwrap().is_none());
    }

    /// A file a rewind removed and the user then made again is theirs: the
    /// forward reports a conflict instead of overwriting it, as does reverting
    /// a turn that deleted a file the user has since put back.
    #[tokio::test]
    async fn a_file_made_where_one_was_removed_is_a_conflict() {
        let dir = workspace("a_file_made_where_one_was_removed_is_a_conflict");
        let db = pool().await;
        let file = dir.join("new.md");
        let args = json!({ "path": file.to_string_lossy() });
        message(&db, "c", "pivot", 100).await;
        capture(&db, "c", "t0", None, "write", &args, None).await.unwrap();
        std::fs::write(&file, "agent").unwrap();
        record_after(&db, "c", "t0", None, "write", &args, None).await.unwrap();
        message(&db, "c", "m0", 200).await;
        link_message(&db, "c", "t0", None, "m0").await.unwrap();

        rewind_to_message(&db, "c", "pivot", false).await.unwrap();
        assert!(!file.exists());
        std::fs::write(&file, "mine").unwrap();
        let r = rewind_forward(&db, "c", false).await.unwrap().unwrap();
        assert_eq!(r.files[0].outcome, "conflict");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine");
        assert_eq!(rewind_forward(&db, "c", true).await.unwrap().unwrap().files[0].outcome, "restored");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "agent");

        // A turn that deleted the file, which the user then wrote again.
        capture(&db, "c", "t1", None, "delete_file", &args, None).await.unwrap();
        std::fs::remove_file(&file).unwrap();
        record_after(&db, "c", "t1", None, "delete_file", &args, None).await.unwrap();
        std::fs::write(&file, "mine again").unwrap();
        let cp = find_checkpoint(&db, "c", "t1", None).await.unwrap().unwrap();
        assert_eq!(restore(&db, &cp, None, false).await.unwrap().files[0].outcome, "conflict");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine again");
    }

    /// A turn already reverted on its own is "unchanged" when a rewind passes
    /// it, not a conflict: the file is as that turn found it.
    #[tokio::test]
    async fn a_reverted_turn_is_unchanged_not_a_conflict() {
        let dir = workspace("a_reverted_turn_is_unchanged_not_a_conflict");
        let db = pool().await;
        let file = dir.join("a.txt");
        std::fs::write(&file, "one").unwrap();
        let args = json!({ "path": file.to_string_lossy() });
        let created = dir.join("b.txt");
        let new_args = json!({ "path": created.to_string_lossy() });
        message(&db, "c", "pivot", 100).await;
        capture(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        capture(&db, "c", "t0", None, "write", &new_args, None).await.unwrap();
        std::fs::write(&file, "two").unwrap();
        std::fs::write(&created, "new").unwrap();
        record_after(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        record_after(&db, "c", "t0", None, "write", &new_args, None).await.unwrap();
        message(&db, "c", "m0", 200).await;
        link_message(&db, "c", "t0", None, "m0").await.unwrap();
        let t0 = since_message(&db, "c", "pivot").await.unwrap().remove(0).id;

        restore(&db, &t0, None, false).await.unwrap();
        let r = rewind_to_message(&db, "c", "pivot", false).await.unwrap();
        assert!(r.reports[0].files.iter().all(|f| f.outcome == "unchanged"), "{:?}", r.reports);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one");
        assert!(!created.exists());
    }

    /// Paths the checkpoint doesn't hold are refused, and leave it unrestored.
    #[tokio::test]
    async fn a_restore_naming_no_path_it_holds_is_refused() {
        let dir = workspace("a_restore_naming_no_path_it_holds_is_refused");
        let db = pool().await;
        let file = dir.join("a.txt");
        std::fs::write(&file, "one").unwrap();
        let args = json!({ "path": file.to_string_lossy() });
        message(&db, "c", "m0", 200).await;
        capture(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "two").unwrap();
        record_after(&db, "c", "t0", None, "edit", &args, None).await.unwrap();
        let id = list_for_chat(&db, "c").await.unwrap().remove(0).id;
        let err = restore(&db, &id, Some(&["/nope".to_string()]), false).await.unwrap_err();
        assert!(matches!(err, AppError::Invalid(_)));
        let cps = list_for_chat(&db, "c").await.unwrap();
        assert_eq!(cps.len(), 1, "no empty undo checkpoint");
        assert!(cps[0].restored_at.is_none());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
    }

    /// A rewind to the newest message is a no-op — there is nothing after it —
    /// so "branch from the latest answer" never touches the disk.
    #[tokio::test]
    async fn rewinding_to_the_latest_message_changes_nothing() {
        let dir = workspace("rewinding_to_the_latest_message_changes_nothing");
        let db = pool().await;

        let file = dir.join("current.txt");
        std::fs::write(&file, "before").unwrap();
        let args = json!({ "path": file.to_string_lossy() });

        capture(&db, "c", "t", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "after").unwrap();
        record_after(&db, "c", "t", None, "edit", &args, None).await.unwrap();
        message(&db, "c", "msg-latest", 500).await;
        link_message(&db, "c", "t", None, "msg-latest").await.unwrap();

        assert!(since_message(&db, "c", "msg-latest").await.unwrap().is_empty());
        assert!(restore_to_message(&db, "c", "msg-latest", false).await.unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "after");
    }

    /// A deleted chat can't be rewound, so the copies of its files go with it.
    #[tokio::test]
    async fn deleting_a_chat_drops_its_checkpoints_and_their_blobs() {
        let dir = workspace("deleting_a_chat_drops_its_checkpoints_and_their_blobs");
        let db = pool().await;
        let file = dir.join("secret.txt");
        std::fs::write(&file, "only the deleted chat ever held this").unwrap();
        let args = json!({ "path": file.to_string_lossy() });
        message(&db, "gone", "m1", 1).await;
        capture(&db, "gone", "t", None, "edit", &args, None).await.unwrap();
        let (hash,): (String,) = sqlx::query_as("SELECT before_hash FROM checkpoint_files").fetch_one(&db).await.unwrap();
        let blob = blob_path(&hash).unwrap();
        assert!(blob.exists());

        sqlx::query("DELETE FROM chats WHERE id = 'gone'").execute(&db).await.unwrap();
        crate::commands::chats::after_delete(&db, "gone").await;

        let left: (i64,) = sqlx::query_as("SELECT (SELECT count(*) FROM checkpoints) + (SELECT count(*) FROM checkpoint_files)").fetch_one(&db).await.unwrap();
        assert_eq!(left.0, 0);
        assert!(!blob.exists(), "the copy of the file is still on disk");
    }

    /// A size ceiling drops the oldest checkpoints and takes their blobs with
    /// them — a store that pruned rows but left the files behind would report a
    /// number the disk disagrees with, which is the failure worth testing.
    #[tokio::test]
    async fn a_size_ceiling_drops_the_oldest_and_collects_its_blobs() {
        let dir = workspace("a_size_ceiling_drops_the_oldest_and_collects_its_blobs");
        let db = pool().await;

        // Three turns, each editing its own file with distinct contents so
        // nothing is shared and the accounting is unambiguous.
        let mut blobs = Vec::new();
        for (i, name) in ["old.txt", "middle.txt", "new.txt"].iter().enumerate() {
            let file = dir.join(name);
            std::fs::write(&file, format!("contents of {name} — unique to this test")).unwrap();
            let args = json!({ "path": file.to_string_lossy() });
            let turn = format!("t{i}");
            capture(&db, "c", &turn, None, "edit", &args, None).await.unwrap();
            std::fs::write(&file, "the agent's version").unwrap();
            record_after(&db, "c", &turn, None, "edit", &args, None).await.unwrap();
            // created_at is millisecond-resolution and these run inside one
            // millisecond, so the ordering is set explicitly.
            let id = find_checkpoint(&db, "c", &turn, None).await.unwrap().unwrap();
            sqlx::query("UPDATE checkpoints SET created_at = ?1 WHERE id = ?2")
                .bind(1_000i64 + i as i64)
                .bind(&id)
                .execute(&db)
                .await
                .unwrap();
            let hash: (String,) = sqlx::query_as(
                "SELECT before_hash FROM checkpoint_files WHERE checkpoint_id = ?1",
            )
            .bind(&id)
            .fetch_one(&db)
            .await
            .unwrap();
            blobs.push(blob_path(&hash.0).unwrap());
        }

        let before = usage(&db).await.unwrap();
        assert_eq!(before.checkpoints, 3);
        assert!(before.bytes > 0);

        // A ceiling that fits roughly one checkpoint: the newest survives on the
        // budget, the two older ones go.
        let one = before.bytes / 3;
        let out = prune(&db, one, 0).await.unwrap();
        assert_eq!(out.removed_checkpoints, 2);
        assert_eq!(out.removed_blobs, 2);
        assert!(out.freed_bytes > 0);

        let after = usage(&db).await.unwrap();
        assert_eq!(after.checkpoints, 1);
        assert!(after.bytes < before.bytes);
        assert!(!blobs[0].exists(), "the pruned checkpoint's blob is gone from disk");
        assert!(!blobs[1].exists());
        assert!(blobs[2].exists(), "the surviving checkpoint keeps its content");
    }

    /// The newest checkpoint is never pruned, whatever the limits say. A
    /// ceiling of one byte means "keep almost nothing", not "the turn that just
    /// ran is already irreversible".
    #[tokio::test]
    async fn the_newest_checkpoint_always_survives() {
        let dir = workspace("the_newest_checkpoint_always_survives");
        let db = pool().await;

        for (i, name) in ["a.txt", "b.txt"].iter().enumerate() {
            let file = dir.join(name);
            std::fs::write(&file, format!("something {name}")).unwrap();
            let args = json!({ "path": file.to_string_lossy() });
            capture(&db, "c", &format!("t{i}"), None, "edit", &args, None).await.unwrap();
            let id = find_checkpoint(&db, "c", &format!("t{i}"), None).await.unwrap().unwrap();
            sqlx::query("UPDATE checkpoints SET created_at = ?1 WHERE id = ?2")
                .bind(i as i64)
                .bind(&id)
                .execute(&db)
                .await
                .unwrap();
        }

        // Both limits at their harshest: one byte, and everything older than
        // "now" (these are stamped at epoch).
        prune(&db, 1, 1).await.unwrap();
        assert_eq!(usage(&db).await.unwrap().checkpoints, 1);

        // And a store with a single checkpoint is left entirely alone.
        prune(&db, 1, 1).await.unwrap();
        assert_eq!(usage(&db).await.unwrap().checkpoints, 1);
    }

    /// A blob two checkpoints share outlives the pruning of one of them —
    /// content addressing means deleting a file because *a* referrer went away
    /// would silently break the other's restore.
    #[tokio::test]
    async fn shared_content_survives_pruning_one_of_its_referrers() {
        let dir = workspace("shared_content_survives_pruning_one_of_its_referrers");
        let db = pool().await;

        let a = dir.join("shared_a.txt");
        let b = dir.join("shared_b.txt");
        // Identical bytes → one blob, referenced by two checkpoints.
        for f in [&a, &b] {
            std::fs::write(f, "identical bytes across two turns").unwrap();
        }
        for (i, f) in [&a, &b].iter().enumerate() {
            let args = json!({ "path": f.to_string_lossy() });
            capture(&db, "c", &format!("t{i}"), None, "edit", &args, None).await.unwrap();
            let id = find_checkpoint(&db, "c", &format!("t{i}"), None).await.unwrap().unwrap();
            sqlx::query("UPDATE checkpoints SET created_at = ?1 WHERE id = ?2")
                .bind(i as i64)
                .bind(&id)
                .execute(&db)
                .await
                .unwrap();
        }
        let hash: (String,) =
            sqlx::query_as("SELECT DISTINCT before_hash FROM checkpoint_files WHERE before_hash IS NOT NULL")
                .fetch_one(&db)
                .await
                .unwrap();
        let blob = blob_path(&hash.0).unwrap();

        let out = prune(&db, 1, 0).await.unwrap();
        assert_eq!(out.removed_checkpoints, 1);
        assert_eq!(out.removed_blobs, 0, "still referenced by the surviving checkpoint");
        assert!(blob.is_file(), "the survivor can still be restored");
    }

    /// Zero means no limit — the setting a user picks when they want the store
    /// to keep everything, and the one an off-by-one would turn into "delete
    /// everything".
    #[tokio::test]
    async fn zero_limits_prune_nothing() {
        let dir = workspace("zero_limits_prune_nothing");
        let db = pool().await;

        for (i, name) in ["p.txt", "q.txt", "r.txt"].iter().enumerate() {
            let file = dir.join(name);
            std::fs::write(&file, format!("keep {name}")).unwrap();
            let args = json!({ "path": file.to_string_lossy() });
            capture(&db, "c", &format!("t{i}"), None, "edit", &args, None).await.unwrap();
        }
        let out = prune(&db, 0, 0).await.unwrap();
        assert_eq!(out, PruneOutcome::default());
        assert_eq!(usage(&db).await.unwrap().checkpoints, 3);
    }

    /// Identical bytes are stored once however many checkpoints see them.
    #[tokio::test]
    async fn identical_contents_are_stored_once() {
        let dir = workspace("identical_contents_are_stored_once");
        let db = pool().await;

        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "same bytes").unwrap();
        std::fs::write(&b, "same bytes").unwrap();

        capture(&db, "c", "t1", None, "edit", &json!({ "path": a.to_string_lossy() }), None)
            .await
            .unwrap();
        capture(&db, "c", "t2", None, "edit", &json!({ "path": b.to_string_lossy() }), None)
            .await
            .unwrap();

        let hashes: Vec<(String,)> =
            sqlx::query_as("SELECT DISTINCT before_hash FROM checkpoint_files")
                .fetch_all(&db)
                .await
                .unwrap();
        assert_eq!(hashes.len(), 1, "two files, identical bytes, one content address");
        // And that address holds exactly one file in the store — content
        // addressing is what makes a file unchanged across ten turns cost one copy.
        let blob = blob_path(&hashes[0].0).unwrap();
        assert!(blob.is_file());
    }

    /// The turn edits a file, the user edits it, the turn edits it again: undoing the turn puts back what was there
    /// before the first edit, which would lose the user's, so it asks first.
    #[tokio::test]
    async fn the_users_edit_between_two_of_a_turns_is_not_undone_unasked() {
        let (db, dir) = (pool().await, workspace("between"));
        let file = dir.join("a.txt");
        let args = json!({ "path": file.to_string_lossy() });
        std::fs::write(&file, "one\n").unwrap();
        for text in ["one\nagent\n", "one\nagent\nuser\nagent again\n"] {
            capture(&db, "c", "t", None, "edit", &args, None).await.unwrap();
            std::fs::write(&file, text).unwrap();
            record_after(&db, "c", "t", None, "edit", &args, None).await.unwrap();
            if text == "one\nagent\n" {
                std::fs::write(&file, "one\nagent\nuser\n").unwrap();
            }
        }
        let id = find_checkpoint(&db, "c", "t", None).await.unwrap().unwrap();
        assert!(list_for_chat(&db, "c").await.unwrap()[0].files[0].diverged);
        assert_eq!(restore(&db, &id, None, false).await.unwrap().files[0].outcome, "conflict");
        assert!(std::fs::read_to_string(&file).unwrap().contains("user"));
        assert_eq!(restore(&db, &id, None, true).await.unwrap().files[0].outcome, "restored");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\n");
    }

    /// What changes while the turn's command runs may be the user's edit: nothing tells it from the command's, so undo asks.
    #[tokio::test]
    async fn a_file_changed_while_a_command_ran_is_not_undone_unasked() {
        let (db, dir) = (pool().await, workspace("own-command"));
        let file = dir.join("a.txt");
        let args = json!({ "path": file.to_string_lossy() });
        std::fs::write(&file, "one\n").unwrap();
        for text in ["two\n", "three\n"] {
            capture(&db, "c", "t", None, "edit", &args, None).await.unwrap();
            std::fs::write(&file, text).unwrap();
            record_after(&db, "c", "t", None, "edit", &args, None).await.unwrap();
            std::fs::write(&file, format!("formatted {text}")).unwrap();
        }
        let id = find_checkpoint(&db, "c", "t", None).await.unwrap().unwrap();
        assert!(list_for_chat(&db, "c").await.unwrap()[0].files[0].diverged);
        assert_eq!(restore(&db, &id, None, false).await.unwrap().files[0].outcome, "conflict");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "formatted three\n");
        assert_eq!(restore(&db, &id, None, true).await.unwrap().files[0].outcome, "restored");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\n");
    }

    /// A turn cut off by a crash, or a record from before 0.23.16: how it left its files was not noted.
    #[tokio::test]
    async fn undo_asks_about_a_file_it_does_not_know_the_turn_left_like_this() {
        let (db, dir) = (pool().await, workspace("unknown"));
        message(&db, "c", "m0", 1_000).await;
        let at = |n: &str| dir.join(n);
        let named = |n: &str| json!({ "path": at(n).to_string_lossy() });
        for n in ["changed.txt", "same.txt", "gone.txt"] {
            std::fs::write(at(n), "before").unwrap();
        }
        for n in ["changed.txt", "same.txt", "gone.txt", "new.txt"] {
            capture(&db, "c", "t", None, "write", &named(n), None).await.unwrap();
        }
        capture(&db, "c", "t", None, "create_folder", &named("folder"), None).await.unwrap();
        for n in ["changed.txt", "new.txt"] {
            std::fs::write(at(n), "whose?").unwrap();
        }
        std::fs::remove_file(at("gone.txt")).unwrap();
        std::fs::create_dir(at("folder")).unwrap();

        let list = list_for_chat(&db, "c").await.unwrap();
        assert!(list[0].files.len() == 4 && !list[0].files.iter().any(|f| f.display_path.ends_with("same.txt")), "cut off before it was changed: {list:?}");
        for f in &list[0].files {
            let asks = f.display_path.ends_with("changed.txt") || f.display_path.ends_with("new.txt");
            assert_eq!((f.diverged, f.left_unknown, f.left_by_rewind), (asks, asks, asks), "{f:?}");
        }
        let outcomes = |r: &RestoreReport| r.files.iter().map(|f| (Path::new(&f.path).file_name().unwrap().to_string_lossy().into_owned(), f.outcome.clone())).collect::<std::collections::BTreeMap<_, _>>();
        // A rewind, then "Undo these changes": alike.
        let rewound = rewind_to_message(&db, "c", "m0", false).await.unwrap();
        let first = outcomes(&rewound.reports[0]);
        assert_eq!((first["changed.txt"].as_str(), first["new.txt"].as_str(), first["same.txt"].as_str()), ("conflict", "conflict", "unchanged"));
        assert_eq!((first["gone.txt"].as_str(), first["folder"].as_str()), ("restored", "deleted"), "nothing there to lose");
        let done = outcomes(&restore(&db, &list[0].id, None, false).await.unwrap());
        assert_eq!((done["changed.txt"].as_str(), done["new.txt"].as_str()), ("conflict", "conflict"));
        assert_eq!(std::fs::read_to_string(at("changed.txt")).unwrap(), "whose?");
        // "Undo anyway".
        let done = outcomes(&restore(&db, &list[0].id, None, true).await.unwrap());
        assert_eq!((done["changed.txt"].as_str(), done["new.txt"].as_str()), ("restored", "deleted"));
        assert_eq!(std::fs::read_to_string(at("changed.txt")).unwrap(), "before");
        assert!(list_for_chat(&db, "c").await.unwrap().iter().find(|c| c.id == list[0].id).unwrap().files.iter().all(|f| !f.diverged));
    }

    /// Stop, a dropped turn, a bug in the tool: undo then puts the files back without a question, until someone edits one.
    #[tokio::test]
    async fn a_call_cut_off_in_the_middle_still_notes_how_it_left_the_files() {
        let (db, dir) = (pool().await, workspace("cut-off"));
        let file = |n: &str| dir.join(n);
        for turn in ["dropped", "panics", "not-begun"] {
            let (a, b) = (file(&format!("{turn}-a.txt")), file(&format!("{turn}-b.txt")));
            std::fs::write(&a, "before").unwrap();
            let changes = [&a, &b].iter().flat_map(|p| literal("write", &json!({ "path": p.to_string_lossy() }), None)).collect();
            let (begun, to) = (std::sync::Arc::new(tokio::sync::Notify::new()), a.clone());
            let begins = begun.clone();
            let (db2, chat) = (db.clone(), format!("c-{turn}"));
            let call = tokio::spawn(async move {
                around(&db2, &chat, turn, None, "write", changes, async {
                    if turn == "not-begun" {
                        begins.notify_one();
                        std::future::pending::<()>().await;
                    }
                    let writing = step(move || {
                        std::thread::sleep(std::time::Duration::from_millis(150));
                        std::fs::write(&to, "the agent's")
                    });
                    tokio::pin!(writing);
                    assert!(futures_util::poll!(&mut writing).is_pending());
                    begins.notify_one();
                    assert!(turn != "panics", "a bug in the tool");
                    let _ = writing.await;
                    std::fs::write(b, "a step after Stop").unwrap();
                })
                .await
            });
            begun.notified().await;
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            call.abort();
            assert!(call.await.is_err());

            // Pressed at once, before the step it was in is over.
            let chat = format!("c-{turn}");
            let list = list_for_chat(&db, &chat).await.unwrap();
            if turn == "not-begun" {
                assert!(list.is_empty(), "it changed nothing: {list:?}");
                continue;
            }
            assert_eq!(std::fs::read_to_string(&a).unwrap(), "the agent's", "{turn}");
            assert!(list[0].files.len() == 1 && !list[0].files[0].diverged, "{turn}: {list:?}");
            std::fs::write(&a, "mine").unwrap();
            let f = &restore(&db, &list[0].id, None, false).await.unwrap().files[0];
            assert!(f.outcome == "conflict" && f.detail.as_ref().unwrap().starts_with("changed since"), "{turn}: {f:?}");
            std::fs::write(&a, "the agent's").unwrap();
            assert_eq!(restore(&db, &list[0].id, None, false).await.unwrap().files[0].outcome, "restored", "{turn}");
            assert_eq!(std::fs::read_to_string(&a).unwrap(), "before");
        }
    }

    /// A change to the disk that is no [`step`] could still land after a cut-off call's files were looked at.
    #[test]
    fn the_file_tools_change_the_disk_only_in_steps() {
        for code in [include_str!("tools/filesystem.rs"), include_str!("util/atomic.rs")] {
            let code = code.split("\n#[cfg(test)]\nmod tests").next().unwrap();
            for not in ["fs::rename(", "fs::remove_file(", "fs::remove_dir_all(", "fs::create_dir_all(", "fs::write(", "fs::copy("] {
                assert!(!code.contains(&format!("tokio::{not}")), "tokio::{not}");
            }
            assert!(!code.contains("spawn_blocking(move || write") && !code.contains("spawn_blocking(move || crate::util::atomic"));
        }
    }

    /// Undoing an undo is a restore like any other: an edit made since stops it.
    #[tokio::test]
    async fn undoing_an_undo_keeps_a_later_edit() {
        let (db, dir) = (pool().await, workspace("undo-undo"));
        let file = dir.join("a.txt");
        let args = json!({ "path": file.to_string_lossy() });
        std::fs::write(&file, "one\n").unwrap();
        capture(&db, "c", "t", None, "edit", &args, None).await.unwrap();
        std::fs::write(&file, "two\n").unwrap();
        record_after(&db, "c", "t", None, "edit", &args, None).await.unwrap();
        let id = find_checkpoint(&db, "c", "t", None).await.unwrap().unwrap();
        let undo = restore(&db, &id, None, false).await.unwrap().undo_checkpoint_id.unwrap();
        std::fs::write(&file, "mine\n").unwrap();
        assert_eq!(restore(&db, &undo, None, false).await.unwrap().files[0].outcome, "conflict");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "mine\n");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_deleted_script_comes_back_able_to_run() {
        use std::os::unix::fs::PermissionsExt;
        let (db, dir) = (pool().await, workspace("mode"));
        for (name, mode) in [("run.sh", 0o755), ("private.txt", 0o600)] {
            let file = dir.join(name);
            std::fs::write(&file, name).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            let args = json!({ "path": file.to_string_lossy() });
            capture(&db, "c", name, None, "delete_file", &args, None).await.unwrap();
            std::fs::remove_file(&file).unwrap();
            record_after(&db, "c", name, None, "delete_file", &args, None).await.unwrap();
            let id = find_checkpoint(&db, "c", name, None).await.unwrap().unwrap();
            restore(&db, &id, None, false).await.unwrap();
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, mode, "{name}");
        }
    }

    /// A file of yours too large to read whole, where the turn removed one, is there all the same.
    #[tokio::test]
    async fn undo_does_not_write_over_a_file_it_cannot_read() {
        let (db, dir) = (pool().await, workspace("unread"));
        let file = dir.join("data.bin");
        std::fs::write(&file, "small").unwrap();
        let args = json!({ "path": file.to_string_lossy() });
        capture(&db, "c", "t", None, "delete_file", &args, None).await.unwrap();
        std::fs::remove_file(&file).unwrap();
        record_after(&db, "c", "t", None, "delete_file", &args, None).await.unwrap();
        // Sparse: it takes no room.
        std::fs::File::create(&file).unwrap().set_len(300 << 20).unwrap();
        let listed = &list_for_chat(&db, "c").await.unwrap()[0].files[0];
        assert!(listed.diverged && listed.change == "changed", "{listed:?}");
        let id = find_checkpoint(&db, "c", "t", None).await.unwrap().unwrap();
        assert_eq!(restore(&db, &id, None, false).await.unwrap().files[0].outcome, "conflict");
        assert_eq!(std::fs::metadata(&file).unwrap().len(), 300 << 20);
        std::fs::remove_file(&file).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_deleted_link_comes_back_as_a_link() {
        let (db, dir) = (pool().await, workspace("link"));
        std::fs::write(dir.join("real.txt"), "one").unwrap();
        let link = dir.join("link.txt");
        for (turn, now) in [("same", "one"), ("changed", "mine")] {
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink("real.txt", &link).unwrap();
            let args = json!({ "path": link.to_string_lossy() });
            capture(&db, "c", turn, None, "delete_file", &args, None).await.unwrap();
            std::fs::remove_file(&link).unwrap();
            record_after(&db, "c", turn, None, "delete_file", &args, None).await.unwrap();
            std::fs::write(dir.join("real.txt"), now).unwrap();
            let id = find_checkpoint(&db, "c", turn, None).await.unwrap().unwrap();
            let done = restore(&db, &id, None, false).await.unwrap();
            assert_eq!(done.files[0].outcome, "restored");
            assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("real.txt"));
            assert_eq!(std::fs::read_to_string(dir.join("real.txt")).unwrap(), now, "the file it points to is left as it is");
            assert_eq!(done.files[0].detail.is_some(), turn == "changed");
        }
    }

    /// What `create_folder` does to a turn: the folder, its record, and the turn's checkpoint, if it kept one.
    async fn make_folder(db: &SqlitePool, turn: &str, at: &Path, then: impl FnOnce()) -> Option<String> {
        let made = targets("create_folder", &json!({ "path": at.to_string_lossy() }), &json!({ "file_system": { "allowed_roots": [std::env::temp_dir()] } }), None);
        capture_files(db, "c", turn, None, "create_folder", &made).await.unwrap();
        std::fs::create_dir_all(at).unwrap();
        record_files(db, "c", turn, None, &made).await.unwrap();
        then();
        find_checkpoint(db, "c", turn, None).await.unwrap()
    }

    #[tokio::test]
    async fn a_folder_the_assistant_made_goes_with_undo_only_when_it_is_empty() {
        let (db, dir) = (pool().await, workspace("folders"));
        let at = dir.join("new/deep");
        let id = make_folder(&db, "t1", &at, || ()).await.expect("the folder is recorded");
        let files = list_for_chat(&db, "c").await.unwrap().remove(0).files;
        assert_eq!(files.iter().map(|f| (f.change.as_str(), f.undone, f.diverged, f.unstorable.is_some())).collect::<Vec<_>>(), [("created", false, false, false); 2]);
        let done = restore(&db, &id, None, false).await.unwrap();
        assert!(done.files.iter().all(|f| f.outcome == "deleted") && !dir.join("new").exists() && dir.exists(), "{done:?}");
        assert!(list_for_chat(&db, "c").await.unwrap().iter().find(|c| c.id == id).unwrap().files.iter().all(|f| f.undone));
        // Undoing that makes them again, and once more takes them away.
        let again = restore(&db, &done.undo_checkpoint_id.unwrap(), None, false).await.unwrap();
        assert!(at.is_dir(), "{again:?}");
        restore(&db, &again.undo_checkpoint_id.unwrap(), None, false).await.unwrap();
        assert!(!dir.join("new").exists());
        // Made again by the user: not the assistant's any more.
        std::fs::create_dir_all(&at).unwrap();
        restore(&db, &id, None, true).await.unwrap();
        assert!(at.is_dir());

        // One that holds something stays, whatever is asked; so does one that was there before.
        let used = dir.join("used");
        let id = make_folder(&db, "t2", &used, || ()).await.unwrap();
        std::fs::write(used.join(".mine"), "x").unwrap();
        let done = restore(&db, &id, None, true).await.unwrap();
        assert_eq!(done.files[0].outcome, "skipped");
        assert!(done.files[0].detail.as_deref().unwrap().contains("isn't empty") && used.join(".mine").exists());
        let there = dir.join("there");
        std::fs::create_dir(&there).unwrap();
        assert_eq!(make_folder(&db, "t3", &there, || ()).await, None, "it was there");

        // With a file the same turn wrote into it, both go.
        let both = dir.join("both");
        let f = both.join("a.txt");
        make_folder(&db, "t4", &both, || ()).await.unwrap();
        let args = json!({ "path": f.to_string_lossy() });
        capture(&db, "c", "t4", None, "write", &args, None).await.unwrap();
        std::fs::write(&f, "x").unwrap();
        record_after(&db, "c", "t4", None, "write", &args, None).await.unwrap();
        let id = find_checkpoint(&db, "c", "t4", None).await.unwrap().unwrap();
        let done = restore(&db, &id, None, false).await.unwrap();
        assert!(!both.exists(), "{done:?}");
        restore(&db, &done.undo_checkpoint_id.unwrap(), None, false).await.unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "x");

        // Made and taken away again in one turn: nothing to undo.
        let brief = dir.join("brief");
        make_folder(&db, "t5", &brief, || ()).await.unwrap();
        let args = json!({ "path": brief.to_string_lossy() });
        capture(&db, "c", "t5", None, "delete_file", &args, None).await.unwrap();
        std::fs::remove_dir(&brief).unwrap();
        record_after(&db, "c", "t5", None, "delete_file", &args, None).await.unwrap();
        assert_eq!(find_checkpoint(&db, "c", "t5", None).await.unwrap(), None);
    }

    /// `write new/deep/a.txt`: the folders on the way go with the file, and stay with whatever else is in them.
    #[tokio::test]
    async fn the_folders_made_for_a_file_go_with_it_when_nothing_else_is_in_them() {
        let (db, dir) = (pool().await, workspace("on-the-way"));
        let file = dir.join("new/deep/a.txt");
        let write = |turn: &'static str, to: PathBuf, lands: bool| {
            let db = db.clone();
            async move {
                let made = targets("write", &json!({ "path": to.to_string_lossy() }), &json!({ "file_system": { "allowed_roots": [std::env::temp_dir()] } }), None);
                let n = made.len();
                around(&db, "c", turn, None, "write", made, async {
                    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                    if lands { std::fs::write(&to, "x").unwrap() }
                })
                .await;
                (n, find_checkpoint(&db, "c", turn, None).await.unwrap().unwrap())
            }
        };
        let (n, first) = write("t1", file.clone(), true).await;
        assert_eq!(n, 3, "the file, deep and new");
        let done = restore(&db, &first, None, false).await.unwrap();
        assert!(!dir.join("new").exists() && dir.exists(), "{done:?}");
        let again = restore(&db, &done.undo_checkpoint_id.unwrap(), None, false).await.unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "x", "{again:?}");

        // Something of the user's in one of them: that one stays, whatever is asked, and so does what is in it.
        std::fs::write(dir.join("new/mine.txt"), "mine").unwrap();
        let (n, _) = write("t2", dir.join("new/b.txt"), true).await;
        assert_eq!(n, 1, "the folder is there");
        let done = restore(&db, &again.undo_checkpoint_id.unwrap(), None, true).await.unwrap();
        assert!(!dir.join("new/deep").exists() && dir.join("new/mine.txt").exists() && dir.join("new/b.txt").exists(), "{done:?}");
        assert!(done.files.iter().any(|f| f.outcome == "skipped" && f.detail.as_deref().unwrap().contains("isn't empty")), "{done:?}");

        // A write that failed after its folders were made: they are what there is to undo.
        let (_, id) = write("t3", dir.join("half/a.txt"), false).await;
        assert_eq!(list_for_chat(&db, "c").await.unwrap().iter().find(|c| c.id == id).unwrap().files.len(), 1);
        restore(&db, &id, None, false).await.unwrap();
        assert!(!dir.join("half").exists());
    }

    /// Not one the assistant made: an empty folder it moved would be lost.
    #[tokio::test]
    async fn a_folder_that_was_moved_is_never_removed() {
        let (db, dir) = (pool().await, workspace("moved-folder"));
        let (from, to) = (dir.join("from"), dir.join("to"));
        std::fs::create_dir(&from).unwrap();
        let args = json!({ "source_path": from.to_string_lossy(), "destination_path": to.to_string_lossy() });
        capture(&db, "c", "t", None, "move_file", &args, None).await.unwrap();
        std::fs::rename(&from, &to).unwrap();
        record_after(&db, "c", "t", None, "move_file", &args, None).await.unwrap();
        if let Some(id) = find_checkpoint(&db, "c", "t", None).await.unwrap() {
            restore(&db, &id, None, true).await.unwrap();
        }
        assert!(to.is_dir());
    }

    /// A clean-up while the same content is being kept for another turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_copy_being_made_is_not_cleaned_away() {
        let dir = workspace("race");
        let file = tempfile::tempdir().unwrap();
        let how = sqlx::sqlite::SqliteConnectOptions::new().filename(file.path().join("t.db")).create_if_missing(true).journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        let db = SqlitePool::connect_with(how).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let mut lost = 0;
        for i in 0..150 {
            let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
            std::fs::write(&a, format!("same {i}")).unwrap();
            std::fs::write(&b, format!("same {i}")).unwrap();
            let of = |p: &Path| json!({ "path": p.to_string_lossy() });
            let (old, new) = (format!("old{i}"), format!("new{i}"));
            capture(&db, "gone", &old, None, "write", &of(&a), None).await.unwrap();
            let id = find_checkpoint(&db, "gone", &old, None).await.unwrap().unwrap();
            let (d1, d2, args) = (db.clone(), db.clone(), of(&b));
            let clean = tokio::spawn(async move { drop_checkpoints(&d1, vec![id]).await.unwrap() });
            let take = tokio::spawn(async move { capture(&d2, "c", &new, None, "write", &args, None).await.unwrap() });
            clean.await.unwrap();
            take.await.unwrap();
            let hash = hex(&Sha256::digest(format!("same {i}").as_bytes()));
            lost += !blob_path(&hash).unwrap().exists() as i32;
        }
        assert_eq!(lost, 0, "of 150");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_edit_made_through_a_link_is_undone_in_the_file_it_points_to() {
        use std::os::unix::fs::symlink;
        let (db, dir) = (pool().await, workspace("through-link"));
        let (real, link, other) = (dir.join("real.txt"), dir.join("link.txt"), dir.join("other.txt"));
        let args = json!({ "path": link.to_string_lossy() });
        let edited = |turn: &'static str| {
            let (db, args, link) = (db.clone(), args.clone(), link.clone());
            async move {
                capture(&db, "c", turn, None, "edit", &args, None).await.unwrap();
                crate::util::atomic::write(&link, b"theirs").unwrap();
                record_after(&db, "c", turn, None, "edit", &args, None).await.unwrap();
                find_checkpoint(&db, "c", turn, None).await.unwrap().unwrap()
            }
        };
        std::fs::write(&real, "mine").unwrap();
        symlink("real.txt", &link).unwrap();
        let id = edited("t1").await;
        let done = restore(&db, &id, None, false).await.unwrap();
        assert_eq!((done.files[0].outcome.as_str(), std::fs::read_to_string(&real).unwrap().as_str()), ("restored", "mine"));
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("real.txt"), "still a link");

        // It points somewhere else now: that file was never edited, so nothing is written, whatever is asked.
        let id = edited("t2").await;
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&other, "theirs").unwrap();
        symlink("other.txt", &link).unwrap();
        for force in [false, true] {
            let done = restore(&db, &id, None, force).await.unwrap();
            assert_eq!(done.files[0].outcome, "skipped", "{done:?}");
            assert_eq!(std::fs::read_to_string(&other).unwrap(), "theirs");
        }
        // The same for a file that has become a link.
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, "plain").unwrap();
        let id = edited("t3").await;
        std::fs::remove_file(&link).unwrap();
        symlink("other.txt", &link).unwrap();
        restore(&db, &id, None, true).await.unwrap();
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "theirs");

        // A link to a file that wasn't there yet: the file made through it goes, the link stays.
        std::fs::remove_file(&link).unwrap();
        symlink("later.txt", &link).unwrap();
        let id = edited("t4").await;
        assert!(dir.join("later.txt").exists());
        let done = restore(&db, &id, None, false).await.unwrap();
        assert_eq!(done.files[0].outcome, "deleted");
        assert!(link.is_symlink() && !dir.join("later.txt").exists(), "{done:?}");
        restore(&db, &done.undo_checkpoint_id.unwrap(), None, false).await.unwrap();
        assert!(link.is_symlink() && std::fs::read_to_string(dir.join("later.txt")).unwrap() == "theirs");

        // Taken away and written anew as a plain file in one turn: the link is back.
        std::fs::write(&real, "mine").unwrap();
        std::fs::remove_file(&link).unwrap();
        symlink("real.txt", &link).unwrap();
        capture(&db, "c", "t5", None, "delete_file", &args, None).await.unwrap();
        std::fs::remove_file(&link).unwrap();
        record_after(&db, "c", "t5", None, "delete_file", &args, None).await.unwrap();
        let id = edited("t5").await;
        assert!(!link.is_symlink());
        let done = restore(&db, &id, None, false).await.unwrap();
        assert_eq!((std::fs::read_link(&link).unwrap().as_path(), std::fs::read_to_string(&real).unwrap().as_str()), (Path::new("real.txt"), "mine"));
        // And undoing that puts the plain file in the link's place, not in the file it points to.
        restore(&db, &done.undo_checkpoint_id.unwrap(), None, false).await.unwrap();
        assert_eq!((link.is_symlink(), std::fs::read_to_string(&link).unwrap().as_str(), std::fs::read_to_string(&real).unwrap().as_str()), (false, "theirs", "mine"));

        // A folder on the way that has become a link leads to another file as well.
        let (sub, kept) = (dir.join("sub"), dir.join("kept"));
        for d in [&sub, &kept] {
            std::fs::create_dir(d).unwrap();
            std::fs::write(d.join("a.txt"), "theirs").unwrap();
        }
        let args = json!({ "path": sub.join("a.txt").to_string_lossy() });
        capture(&db, "c", "t6", None, "write", &args, None).await.unwrap();
        std::fs::write(sub.join("a.txt"), "new").unwrap();
        record_after(&db, "c", "t6", None, "write", &args, None).await.unwrap();
        let id = find_checkpoint(&db, "c", "t6", None).await.unwrap().unwrap();
        std::fs::rename(&sub, dir.join("sub-old")).unwrap();
        std::fs::write(kept.join("a.txt"), "new").unwrap();
        symlink(&kept, &sub).unwrap();
        assert_eq!(restore(&db, &id, None, true).await.unwrap().files[0].outcome, "skipped");
        assert_eq!(std::fs::read_to_string(kept.join("a.txt")).unwrap(), "new");
        // One from before the update is undone as it was then.
        sqlx::query("UPDATE checkpoint_files SET led_to = NULL").execute(&db).await.unwrap();
        assert_eq!(restore(&db, &id, None, false).await.unwrap().files[0].outcome, "restored");
    }
    /// Forty turns on one file read it forty times, each time the list was drawn.
    #[tokio::test]
    async fn listing_reads_a_file_once() {
        let (db, dir) = (pool().await, workspace("reads"));
        let args = json!({ "path": dir.join("a.txt").to_string_lossy() });
        for i in 0..40 {
            let turn = format!("t{i}");
            capture(&db, "c", &turn, None, "write", &args, None).await.unwrap();
            std::fs::write(dir.join("a.txt"), &turn).unwrap();
            record_after(&db, "c", &turn, None, "write", &args, None).await.unwrap();
        }
        READS.set(0);
        assert_eq!(list_for_chat(&db, "c").await.unwrap().len(), 40);
        assert_eq!(READS.get(), 1);
    }

    use crate::chat_lock::{as_holder, close_everywhere, seal_closed, tests_support::lock_and_seal, unlock_as, Holder};

    /// A chat with a lock ("pw") that `me` has open, and its turn `t` that ended in the middle: `kept.txt` changed and noted, `cut.txt` changed and not noted.
    async fn locked_and_cut_off(db: &SqlitePool, dir: &Path, chat: &str, me: &Holder) -> String {
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(chat).execute(db).await.unwrap();
        lock_and_seal(db, chat, "pw").await;
        assert!(unlock_as(db, me, chat, "pw").await.unwrap());
        message(db, chat, &format!("{chat}-m0"), 1_000).await;
        for (n, noted) in [("kept.txt", true), ("cut.txt", false)] {
            let (file, turn) = (dir.join(format!("{chat}-{n}")), format!("{chat}-t"));
            let args = json!({ "path": file.to_string_lossy() });
            std::fs::write(&file, "before").unwrap();
            capture(db, chat, &turn, None, "write", &args, None).await.unwrap();
            std::fs::write(&file, "after").unwrap();
            if noted {
                record_after(db, chat, &turn, None, "write", &args, None).await.unwrap();
            }
        }
        find_checkpoint(db, chat, &format!("{chat}-t"), None).await.unwrap().unwrap()
    }

    /// Closed, or found readable after a crash, a locked chat's list of changed files is encrypted with it. Opened again it is
    /// as it was: what is asked, undo, the way back from it, and a rewind.
    #[tokio::test]
    async fn a_locked_chats_undo_is_encrypted_with_it_and_works_once_it_is_open() {
        let me = Holder::Device("cp-lock".into());
        as_holder(me.clone(), async move {
            let (dir, data) = (workspace("cplock"), tempfile::tempdir().unwrap());
            let db = crate::db::init(data.path()).await.unwrap();
            let id = locked_and_cut_off(&db, &dir, "cplockword", &me).await;
            let read = |n: &str| std::fs::read_to_string(dir.join(format!("cplockword-{n}"))).unwrap();
            let shown = |l: Vec<Checkpoint>| serde_json::to_string(&l).unwrap();
            let before = shown(list_for_chat(&db, "cplockword").await.unwrap());
            assert!(before.contains("cplockword-cut.txt"));
            let on_disk = || ["multizone.db", "multizone.db-wal"].iter().map(|f| String::from_utf8_lossy(&std::fs::read(data.path().join(f)).unwrap_or_default()).matches("cplockword-kept").count()).sum::<usize>();
            let again = || async {
                close_everywhere("cplockword");
                seal_closed(&db, &Default::default()).await;
                link_cut_off(&db, None).await; // the next start
                assert_eq!(on_disk(), 0);
                assert!(unlock_as(&db, &me, "cplockword", "pw").await.unwrap());
            };
            assert!(on_disk() > 0);
            again().await;
            assert_eq!(shown(list_for_chat(&db, "cplockword").await.unwrap()), before);
            let done = restore(&db, &id, None, false).await.unwrap();
            assert_eq!((read("kept.txt").as_str(), read("cut.txt").as_str()), ("before", "after"), "one is asked about: {done:?}");
            again().await;
            restore(&db, &done.undo_checkpoint_id.unwrap(), None, false).await.unwrap();
            assert_eq!(read("kept.txt"), "after");
            again().await;
            rewind_to_message(&db, "cplockword", "cplockword-m0", true).await.unwrap();
            assert_eq!((read("kept.txt").as_str(), read("cut.txt").as_str()), ("before", "before"));
            again().await;
            rewind_forward(&db, "cplockword", false).await.unwrap().unwrap();
            assert_eq!((read("kept.txt").as_str(), read("cut.txt").as_str()), ("after", "after"));
            close_everywhere("cplockword");
        })
        .await;
    }

    /// A name that doesn't open any more, or that was written again meanwhile, keeps neither the chat shut nor the other files from undo.
    #[tokio::test]
    async fn a_name_that_does_not_open_is_said_and_nothing_is_written_for_it() {
        let me = Holder::Device("cp-lost".into());
        as_holder(me.clone(), async move {
            let (db, dir) = (pool().await, workspace("cplost"));
            let id = locked_and_cut_off(&db, &dir, "cplost", &me).await;
            close_everywhere("cplost");
            seal_closed(&db, &Default::default()).await;
            let sealed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM checkpoint_files WHERE path LIKE 'mzenc:v1:%' AND led_to LIKE 'mzenc:v1:%'").fetch_one(&db).await.unwrap();
            assert_eq!(sealed, 2);
            sqlx::query("UPDATE checkpoint_files SET path = 'mzenc:v1:AAAA' WHERE after_hash IS NULL").execute(&db).await.unwrap();
            let kept = key(&dir.join("cplost-kept.txt"));
            sqlx::query("INSERT INTO checkpoint_files (checkpoint_id, path, display_path, existed) VALUES (?1, ?2, 'again', 0)").bind(&id).bind(&kept).execute(&db).await.unwrap();
            assert!(unlock_as(&db, &me, "cplost", "pw").await.unwrap());
            let open: bool = sqlx::query_scalar("SELECT title = 't' FROM chats WHERE id = 'cplost'").fetch_one(&db).await.unwrap();
            assert!(open, "the rest of the chat is");
            sqlx::query("DELETE FROM checkpoint_files WHERE display_path = 'again'").execute(&db).await.unwrap();
            close_everywhere("cplost");
            seal_closed(&db, &Default::default()).await;
            assert!(unlock_as(&db, &me, "cplost", "pw").await.unwrap());
            let list = list_for_chat(&db, "cplost").await.unwrap();
            assert!(list[0].files.iter().any(|f| f.path == kept) && list[0].files.iter().any(|f| f.display_path == NO_NAME && f.unstorable.is_some()), "{list:?}");
            let done = rewind_to_message(&db, "cplost", "cplost-m0", true).await.unwrap();
            let outcomes: std::collections::BTreeSet<_> = done.reports[0].files.iter().map(|f| f.outcome.as_str()).collect();
            assert_eq!(outcomes, ["restored", "skipped"].into());
            assert_eq!(std::fs::read_to_string(dir.join("cplost-cut.txt")).unwrap(), "after", "left as it is");
            assert_eq!(std::fs::read_to_string(dir.join("cplost-kept.txt")).unwrap(), "before");
            assert!(!Path::new("mzenc:v1:AAAA").exists());
            close_everywhere("cplost");
        })
        .await;
    }

    /// As the app writes them, in a chat with an ordinary clock and in one whose messages run an hour ahead of it.
    #[tokio::test]
    async fn a_change_belongs_to_its_own_turn_whatever_the_messages_times() {
        use crate::commands::{message_time, now_ts};
        for ahead in [0, 3_600_000] {
            let data = tempfile::tempdir().unwrap();
            let db = crate::db::init(data.path()).await.unwrap();
            let wait = || tokio::time::sleep(std::time::Duration::from_millis(3));
            let answer = |id: &'static str| {
                let db = db.clone();
                async move {
                    let at = message_time(&db, "c", now_ts()).await.unwrap();
                    sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'c', 'assistant', '[]', ?2)").bind(id).bind(at).execute(&db).await.unwrap();
                }
            };
            let start = |turn: &'static str| {
                let db = db.clone();
                async move { crate::events::record(&db, "c", Some(turn), None, "turn_start", "", None).await }
            };
            let change = |turn: &'static str| {
                let db = db.clone();
                async move {
                    sqlx::query("INSERT INTO checkpoints (id, chat_id, turn_id, created_at, label) VALUES (?1, 'c', ?1, ?2, 'write')").bind(turn).bind(now_ts()).execute(&db).await.unwrap();
                    sqlx::query("INSERT INTO checkpoint_files (checkpoint_id, path, display_path, existed, after_hash) VALUES (?1, '/no/such/file', 'file', 0, 'x')").bind(turn).execute(&db).await.unwrap()
                }
            };
            message(&db, "c", "q1", now_ts() + ahead).await;
            wait().await;
            start("t1").await;
            wait().await;
            answer("a1").await;
            wait().await;
            message(&db, "c", "q2", message_time(&db, "c", now_ts()).await.unwrap()).await;
            wait().await;
            start("t2").await;
            change("t2").await;
            wait().await;
            // Closed before it wrote anything: no message is its answer, and the change is after both questions.
            link_cut_off(&db, None).await;
            let linked = || sqlx::query_scalar::<_, Option<String>>("SELECT message_id FROM checkpoints WHERE id = 't2'").fetch_one(&db);
            assert_eq!(linked().await.unwrap(), None, "{ahead}");
            for q in ["q1", "q2"] {
                assert_eq!(since_message(&db, "c", q).await.unwrap().len(), 1, "{q} ({ahead})");
            }
            answer("a2").await;
            link_cut_off(&db, None).await;
            assert_eq!(linked().await.unwrap().as_deref(), Some("a2"), "{ahead}");
        }
    }
}
