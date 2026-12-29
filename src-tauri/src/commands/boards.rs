//! Boards (Workings phase 1, docs/WORKINGS.md): a drawing canvas that opens as
//! a tab (`board:<id>`). The strokes are one JSON array, saved whole.

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, value::RawValue, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, State};

/// The default limit of a board's items, for tests.
/// shortcut: a board's strokes are rewritten whole on every save; past ~5 MB
/// that gets slow, so split strokes into rows of their own when boards grow.
#[cfg(test)]
pub(crate) const MAX_STROKES_BYTES: usize = 24 << 20;

// Settings → Boards: `boardMaxMb` and `boardMaxPages` (0 is no limit), kept here so the save path needs no database read.
static LIMIT_MB: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(24);
static LIMIT_PAGES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(100);

/// The most a board's items may weigh, in bytes.
pub(crate) fn max_bytes() -> usize {
    match LIMIT_MB.load(std::sync::atomic::Ordering::Relaxed) { 0 => usize::MAX, m => m.saturating_mul(1 << 20) }
}
/// The most pages a board may have.
pub(crate) fn max_pages() -> usize {
    match LIMIT_PAGES.load(std::sync::atomic::Ordering::Relaxed) { 0 => usize::MAX, n => n }
}
/// The two limits as the settings give them: a whole number, 0 for none, anything else the default.
pub(crate) fn limits_from(app: &Value) -> (usize, usize) {
    let n = |k: &str, d: usize| app.get(k).and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok()).unwrap_or(d);
    (n("boardMaxMb", 24), n("boardMaxPages", 100))
}
/// Re-read the limits from `app_settings` (at launch, and on every write).
pub async fn sync_limits(db: &SqlitePool) {
    let app: Value = sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let (mb, pages) = limits_from(&app);
    LIMIT_MB.store(mb, std::sync::atomic::Ordering::Relaxed);
    LIMIT_PAGES.store(pages, std::sync::atomic::Ordering::Relaxed);
}
/// What the next step up from a full board's limit is, in MB (0: no limit).
fn raise_to(limit: usize, size: usize) -> u64 {
    [24u64, 48, 96, 200, 400, 800].into_iter().find(|mb| (*mb as usize) << 20 > limit.max(size)).unwrap_or(0)
}
/// Whether `len` bytes fit a board that may hold `limit`: one already bigger than that (a limit lowered since) may keep its size, not grow.
fn room(len: usize, limit: usize, was: usize) -> AppResult<()> {
    if len <= limit.max(was) { return Ok(()); }
    Err(AppError::BoardFull { limit: (limit >> 20) as u64, size: len as f64 / 1048576.0, raise_to: raise_to(limit, len) })
}
/// A shared board holds less: a friend's app from before 0.23.9 can't keep its copy of a bigger one, and would stop following it.
/// shortcut: for everyone on the share, whatever their version; raise it when apps that old are gone.
const SHARED_BYTES: usize = 8 << 20;

/// A save whose `baseRev` is no longer the board's `updatedAt` (HTTP 409); the window and guest page look for "stale:".
pub const STALE: &str = "stale: the board changed since you read it; read it again, merge, and save";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub id: String,
    pub title: String,
    pub project_id: Option<String>,
    pub created_at: i64,
    /// The board's revision too: any change moves it on, a rename as well.
    pub updated_at: i64,
    /// When it was last drawn or written on: what the lists sort by and show.
    pub drawn_at: i64,
    /// `plain`, `lined`, `grid` or `dots`.
    pub paper: String,
    /// A CSS colour, or empty for the theme's own.
    pub paper_color: String,
    /// `draw` (one finger draws) or `pan` (one finger pans).
    pub touch: String,
    /// How a pen's pressure maps to width: `light`, `normal` or `firm`.
    pub pressure: String,
    /// What a dimension reads in: `px`, `mm`, `cm` or `in`.
    pub unit: String,
    /// How many `unit`s one board unit is (a drawing scale); 1 for px.
    pub scale: f64,
    /// `[{id, name}]`; empty means one page. An item's `pg` names its page, none = the first.
    pub pages: Value,
    /// Length in ms of the sound recorded with the board, if any (`GET /api/boards/:id/audio` has it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_ms: Option<i64>,
    /// The meeting notebook on this board, if it has one (`GET /api/notebooks/:id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notebook_id: Option<String>,
    /// Left out of lists: only `get` and writes carry items and strokes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Value>,
    /// The stroke items without their `t`, for clients from before items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strokes: Option<Value>,
    /// A board joined from another app's share (live sharing phase 4): `{host, name, chatId, ended, tooBig}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined: Option<Value>,
    /// Asked for `since` a revision: in place of `items`, how the list went from that revision's to this one's, one
    /// `itemsDelta` (runs of the list before and new items) for each write in between, to be applied in turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items_since: Option<Vec<Box<serde_json::value::RawValue>>>,
    /// How much room the items take: `{bytes, limit}` (MB, 0 for none) on a save; a read of the whole board adds `pictures`, `ink` and `recordings` (bytes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<Value>,
    /// When it was pinned to the top of the sidebar's Recent list, if it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned_at: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct Row(String, String, Option<String>, i64, i64, String, String, String, String, String, String, f64, String, Option<i64>, Option<String>, Option<i64>, i64);

fn board(r: Row, with_items: bool) -> Board {
    let Row(id, title, project_id, created_at, updated_at, items, paper, paper_color, touch, pressure, unit, scale, pages, recording_ms, notebook_id, pinned_at, drawn_at) = r;
    let items: Value = serde_json::from_str(&items).or_else(|_| serde_json::from_str(&mend(&items))).unwrap_or_else(|_| json!([]));
    let strokes = items.as_array().map(|a| {
        a.iter()
            .filter(|i| i["t"] == "stroke")
            .map(|i| {
                let mut s = i.clone();
                s.as_object_mut().map(|o| o.remove("t"));
                s
            })
            .collect::<Vec<_>>()
    });
    Board {
        id,
        title,
        project_id,
        created_at,
        updated_at,
        drawn_at,
        paper,
        paper_color,
        touch,
        pressure,
        unit,
        scale,
        pages: serde_json::from_str(&pages).unwrap_or_else(|_| json!([])),
        recording_ms,
        notebook_id,
        strokes: if with_items { strokes.map(Value::Array) } else { None },
        items: with_items.then_some(items),
        joined: None,
        items_since: None,
        size: None,
        pinned_at,
    }
}

/// `{bytes, limit}` for a board whose items weigh `bytes`; `limit` is in MB, 0 when there is none.
fn size_now(bytes: usize) -> Value {
    json!({ "bytes": bytes, "limit": LIMIT_MB.load(std::sync::atomic::Ordering::Relaxed) })
}

/// `size_now` with what takes the room: pictures (`beside`: those kept beside the board, which don't count towards its
/// limit), everything else in the items (ink, shapes, notes), and the recording's.
fn size_split(items: &str, recordings: i64, beside: usize) -> Value {
    #[derive(serde::Deserialize)]
    struct T<'a> { #[serde(borrow)] t: &'a str }
    let list: Vec<&RawValue> = serde_json::from_str(items).unwrap_or_default();
    let pictures: usize = list.iter().filter(|i| serde_json::from_str::<T>(i.get()).is_ok_and(|t| t.t == "image")).map(|i| i.get().len() + 1).sum();
    let mut v = size_now(items.len());
    v["pictures"] = json!(pictures + beside);
    v["ink"] = json!(items.len().saturating_sub(pictures));
    v["recordings"] = json!(recordings);
    v
}

const COLS: &str = "id, title, project_id, created_at, updated_at, items, paper, paper_color, touch, pressure, unit, unit_scale, pages, (SELECT ms FROM board_audio WHERE board_id = boards.id), (SELECT id FROM notebooks WHERE board_id = boards.id ORDER BY created_at, id LIMIT 1), (SELECT pinned_at FROM pins WHERE kind = 'board' AND pins.id = boards.id), COALESCE(drawn_at, updated_at)";
/// When a board was last drawn on (`drawn_at` is NULL while that is its last change).
const DRAWN: &str = "COALESCE(drawn_at, updated_at)";

pub async fn list(db: &SqlitePool, project_id: Option<&str>) -> AppResult<Vec<Board>> {
    // Without the items: reading every board's ink and pictures to throw them away took half a second on a real library.
    let cols = COLS.replacen(" items,", " '[]',", 1);
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {cols} FROM boards WHERE ?1 IS NULL OR project_id = ?1 ORDER BY {DRAWN} DESC"
    ))
    .bind(project_id)
    .fetch_all(db)
    .await?;
    // Each board's weight, for Settings → Boards ("your biggest board is …") and the lists that sort by it.
    let bytes: std::collections::HashMap<String, i64> = sqlx::query_as::<_, (String, i64)>("SELECT id, length(CAST(items AS BLOB)) FROM boards").fetch_all(db).await?.into_iter().collect();
    Ok(rows.into_iter().map(|r| { let n = bytes.get(&r.0).copied().unwrap_or(0).max(0) as usize; let mut b = board(r, false); b.size = Some(size_now(n)); b }).collect())
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Board> {
    let mut joined = crate::remote::joined::get(db, id).await;
    if let Some(j) = joined.as_ref().filter(|j| !j.ended) {
        // A joined board is the host's: read it there. If the host can't be reached, the copy as it was.
        if crate::remote::joined::fetch(db, j).await.is_err() {
            joined = crate::remote::joined::get(db, id).await; // a 401 ended it
        }
    }
    local(db, id, joined.as_ref()).await
}

/// A board to show: `get`'s fields, with its items passed on as the text that is stored, never parsed and written out again.
/// A 10,000-stroke board is 13 MB of text that turned into ~100 MB of values, twice over (items and the old `strokes` copy),
/// on every open, and the allocator kept that memory for good. `strokes` (for clients from before items) is made one item at
/// a time, only when asked for.
#[derive(Serialize)]
pub struct BoardView {
    #[serde(flatten)]
    board: Board,
    items: Box<RawValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    strokes: Option<Box<RawValue>>,
}

/// `refs`: the items' pictures as `blob:<hash>` (`picture` has each), for a client that takes them so; else inline.
pub async fn view(db: &SqlitePool, id: &str, strokes: bool, refs: bool) -> AppResult<BoardView> {
    let mut joined = crate::remote::joined::get(db, id).await;
    if let Some(j) = joined.as_ref().filter(|j| !j.ended) {
        if crate::remote::joined::fetch(db, j).await.is_err() {
            joined = crate::remote::joined::get(db, id).await;
        }
    }
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM boards WHERE id = ?")).bind(id).fetch_optional(db).await?;
    let mut row = row.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    let mut raw = std::mem::replace(&mut row.5, "[]".into());
    if joined.is_none() { raw = move_over(db, id, raw).await; } // a joined board is the host's, kept as it sends it
    let mut board = board(row, false);
    board.joined = joined.as_ref().map(crate::remote::joined::view);
    let audio: Option<i64> = sqlx::query_scalar("SELECT length(src) FROM board_audio WHERE board_id = ?").bind(id).fetch_optional(db).await?;
    board.size = Some(size_split(&raw, audio.unwrap_or(0), pictures_beside(db, id, &raw).await?));
    if !refs { raw = inflate(db, id, raw).await?; }
    let items = RawValue::from_string(raw).unwrap_or_else(|_| empty_list()); // unreadable reads as empty, as `get` has it
    let strokes = strokes.then(|| strokes_of(items.get()));
    Ok(BoardView { board, items, strokes })
}

fn empty_list() -> Box<RawValue> {
    RawValue::from_string("[]".into()).expect("valid JSON")
}

/// The stroke items without their `t`, as `get` gives them, one item in memory at a time.
fn strokes_of(items: &str) -> Box<RawValue> {
    let list: Vec<&RawValue> = serde_json::from_str(items).unwrap_or_default();
    let mut out = String::from("[");
    for it in list {
        let Ok(mut m) = serde_json::from_str::<serde_json::Map<String, Value>>(it.get()) else { continue };
        if m.get("t").and_then(Value::as_str) != Some("stroke") {
            continue;
        }
        m.remove("t");
        if out.len() > 1 {
            out.push(',');
        }
        out.push_str(&serde_json::to_string(&m).unwrap_or_else(|_| "{}".into()));
    }
    out.push(']');
    RawValue::from_string(out).unwrap_or_else(|_| empty_list())
}

/// Only what changed since `since` (when the tab's list was `of` items long), as `itemsSince`, when every write in
/// between is still known; `None` when it isn't, or for a joined board, which is always read whole.
/// `refs` as `view` has it.
pub async fn changes_since(db: &SqlitePool, id: &str, since: i64, of: usize, refs: bool) -> AppResult<Option<Board>> {
    if crate::remote::joined::get(db, id).await.is_some() { return Ok(None); }
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM boards WHERE id = ?")).bind(id).fetch_optional(db).await?;
    let mut r = row.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    let Some(steps) = steps_since(id, since, of, r.4, &r.5) else { return Ok(None) };
    let bytes = r.5.len();
    r.5 = "[]".into();
    let mut b = board(r, false);
    b.size = Some(size_now(bytes));
    let mut since = Vec::with_capacity(steps.len());
    for d in steps {
        let d = if refs { d.to_string() } else { inflate(db, id, d.to_string()).await? };
        since.push(serde_json::value::RawValue::from_string(d).ok());
    }
    b.items_since = since.into_iter().collect();
    Ok(b.items_since.is_some().then_some(b))
}

/// `get`, or only what changed since `since` (`of` items long) when that is known (`changes_since`).
#[cfg(test)]
pub async fn get_since(db: &SqlitePool, id: &str, since: Option<i64>, of: Option<u64>) -> AppResult<Board> {
    if let (Some(since), Some(of)) = (since, of.and_then(|n| usize::try_from(n).ok())) {
        if let Some(b) = changes_since(db, id, since, of, false).await? { return Ok(b); }
    }
    get(db, id).await
}

/// What a tab or a client reads: only what changed when that is known, else the whole board as stored text (`view`).
#[derive(Serialize)]
#[serde(untagged)]
pub enum BoardRead {
    Changes(Board),
    Whole(BoardView),
}

pub async fn read(db: &SqlitePool, id: &str, since: Option<i64>, of: Option<u64>, strokes: bool, refs: bool) -> AppResult<BoardRead> {
    if let (Some(since), Some(of)) = (since, of.and_then(|n| usize::try_from(n).ok())) {
        if let Some(b) = changes_since(db, id, since, of, refs).await? { return Ok(BoardRead::Changes(b)); }
    }
    Ok(BoardRead::Whole(view(db, id, strokes, refs).await?))
}

/// The board as this app holds it (for a joined board, the copy, at the host's revision).
async fn local(db: &SqlitePool, id: &str, joined: Option<&crate::remote::joined::Joined>) -> AppResult<Board> {
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM boards WHERE id = ?"))
        .bind(id)
        .fetch_optional(db)
        .await?;
    let mut r = row.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    if joined.is_none() { r.5 = move_over(db, id, r.5).await; }
    r.5 = inflate(db, id, r.5).await?; // every reader in the app takes pictures inline
    let mut b = board(r, true);
    b.joined = joined.map(crate::remote::joined::view);
    Ok(b)
}

fn clean_title(title: &str) -> AppResult<String> {
    let t = crate::util::names::shown(title);
    if t.is_empty() {
        return Err(AppError::Invalid("a board needs a title".into()));
    }
    Ok(crate::util::names::cut(&t, 200).to_string())
}

#[cfg(test)]
pub(crate) fn items_text(items: &Value) -> AppResult<String> {
    items_text_over(items, 0)
}
/// `was`: what the board weighs now, which it may keep even over its limit.
pub(crate) fn items_text_over(items: &Value, was: usize) -> AppResult<String> {
    if !items.as_array().is_some_and(|a| a.iter().all(|i| i.get("t").is_some_and(Value::is_string))) {
        return Err(AppError::Invalid("items must be an array of {t: stroke|shape|text|note|image, ...}".into()));
    }
    full(items.to_string(), was)
}
/// The items' text, unless it is more than a board holds (or than it held already). Its pictures don't count: they are kept beside it.
fn full(text: String, was: usize) -> AppResult<String> {
    room(stored_len(&text), max_bytes(), was)?;
    Ok(text)
}

/// Refuses items a shared board has no room for.
pub(crate) fn fits_shared(len: usize) -> AppResult<()> {
    if len > SHARED_BYTES {
        return Err(AppError::Invalid(format!("this board is {:.1} MB and a shared board holds {} MB, so that friends with an older app can open it too; move some to another board, or take out a picture", len as f64 / 1048576.0, SHARED_BYTES >> 20)));
    }
    Ok(())
}

/// Half an emoji (`\ud83d` without its other half, as a cut or pasted text can hold) as the "unknown letter" sign. The window
/// writes and reads one, and nothing here can: a single one made the whole board read as empty, and the next writer saved that.
fn mend(text: &str) -> std::borrow::Cow<'_, str> {
    let b = text.as_bytes();
    let unit = |i: usize| text.get(i..i + 6).and_then(|e| e.strip_prefix("\\u")).and_then(|h| u16::from_str_radix(h, 16).ok());
    let (mut out, mut done, mut i) = (String::new(), 0, 0);
    while let Some(at) = b.get(i..).and_then(|rest| rest.iter().position(|c| *c == b'\\')) {
        i += at;
        i += match unit(i) {
            Some(0xD800..=0xDBFF) if unit(i + 6).is_some_and(|low| (0xDC00..=0xDFFF).contains(&low)) => 12,
            Some(0xD800..=0xDFFF) => { out.push_str(&text[done..i]); out.push_str("\\ufffd"); done = i + 6; 6 }
            Some(_) => 6,
            None => 2, // another escape, `\\` among them
        };
    }
    if done == 0 { return text.into(); }
    out.push_str(&text[done..]);
    out.into()
}

/// `itemsDelta`: the new list in order, `[start, count]` for a run of the items as they are and an object for one as it is
/// now (or a text: several of them as JSON, with commas between, written out beforehand). A full board is many MB and a pen stroke one item, so this is what an open tab sends; only with the `baseRev` it counts from.
/// `of`: how many items the sender thinks there are, so a list that isn't the one it counts from is refused and all of it sent.
/// With the list it makes, the delta as text, ready to be handed on (`steps_since`), and how many items it counts from.
fn spliced(current: &str, delta: &Value, of: Option<u64>) -> AppResult<(String, String, usize)> {
    use serde_json::value::RawValue;
    let bad = || AppError::Invalid("itemsDelta must be an array of [start, count] (a run of the board's items at baseRev) and {t, ...} items".into());
    let had: Vec<&RawValue> = serde_json::from_str(current).map_err(|_| bad())?; // each as it was written: nothing is read and written again
    if of.is_some_and(|n| n != had.len() as u64) {
        return Err(AppError::Invalid("itemsDelta counts from a list of another length: send items".into()));
    }
    #[derive(serde::Deserialize)]
    struct Typed { #[allow(dead_code)] t: String }
    let mut out: Vec<std::borrow::Cow<str>> = Vec::with_capacity(had.len() + 1);
    let mut step: Vec<std::borrow::Cow<str>> = vec![];
    for d in delta.as_array().ok_or_else(bad)? {
        match d {
            Value::Array(run) => {
                let at = |i: usize| run.get(i).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).filter(|_| run.len() == 2).ok_or_else(bad);
                let (from, n) = (at(0)?, at(1)?);
                let run = had.get(from..from.checked_add(n).ok_or_else(bad)?).ok_or_else(bad)?;
                out.extend(run.iter().map(|i| i.get().into()));
                step.push(format!("[{from},{n}]").into());
            }
            Value::String(text) => {
                let text = mend(text);
                serde_json::from_str::<Vec<Typed>>(&format!("[{text}]")).map_err(|_| bad())?;
                if !text.trim().is_empty() { out.push(text.clone()); step.push(text); }
            }
            it if it.get("t").is_some_and(Value::is_string) => { let t: std::borrow::Cow<str> = it.to_string().into(); out.push(t.clone()); step.push(t); }
            _ => return Err(bad()),
        }
    }
    Ok((full(format!("[{}]", out.join(",")), current.len())?, format!("[{}]", step.join(",")), had.len()))
}

// ── Steps: what each recent write changed, so an open tab takes in an agent's change as that change ──
// A board of 10,000 strokes is 10 MB: read again whole, sent to the window and taken apart there, it held the page for 0.3 s.

/// One write: the list at `from` (of `of` items) became the one at `to` by `delta`, in the form of `itemsDelta`.
/// `len` and `mark` tell the list at `to` from another written with the same `updatedAt` by a path that keeps no steps.
struct Step { from: i64, to: i64, of: usize, len: usize, mark: u64, delta: std::sync::Arc<str> }
const STEPS_KEPT: usize = 12;
const STEPS_BYTES: usize = 2 << 20; // a step bigger than this is not kept: the whole board is as quick to send
// Every test's boards share the list, and a full one drops any of them: under test there is room for all.
const STEP_BOARDS: usize = if cfg!(test) { usize::MAX } else { 24 };
static STEPS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::collections::VecDeque<Step>>>> = std::sync::LazyLock::new(Default::default);

/// A list's text told apart cheaply: its length, its two ends and every 61st byte (a full hash of 10 MB takes longer than the
/// rest of a save). Only ever compared with lists of the same board and the same `updatedAt`, so this is plenty.
fn mark(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let b = text.as_bytes();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.len().hash(&mut h);
    b[..b.len().min(4096)].hash(&mut h);
    b[b.len().saturating_sub(4096)..].hash(&mut h);
    b.iter().step_by(61).for_each(|x| x.hash(&mut h));
    h.finish()
}

fn keep_step(id: &str, from: i64, to: i64, of: usize, after: &str, delta: String) {
    let Ok(mut all) = STEPS.lock() else { return };
    if delta.len() > STEPS_BYTES {
        all.remove(id); // a gap: a tab behind it reads the board whole
        return;
    }
    if !all.contains_key(id) && all.len() >= STEP_BOARDS {
        if let Some(k) = all.keys().next().cloned() { all.remove(&k); }
    }
    let q = all.entry(id.to_string()).or_default();
    q.push_back(Step { from, to, of, len: after.len(), mark: mark(after), delta: delta.into() });
    while q.len() > STEPS_KEPT || q.iter().map(|s| s.delta.len()).sum::<usize>() > STEPS_BYTES { q.pop_front(); }
}

/// The deltas from the list at `since` (of `of` items) to `now`, the list as it is at `rev`; none when they are not all kept.
fn steps_since(id: &str, since: i64, of: usize, rev: i64, now: &str) -> Option<Vec<std::sync::Arc<str>>> {
    let all = STEPS.lock().ok()?;
    let q = all.get(id)?;
    let start = q.iter().position(|s| s.from == since && s.of == of)?;
    let mut out = vec![];
    let mut at = since;
    for s in q.iter().skip(start) {
        if s.from != at { return None; }
        out.push(s.delta.clone());
        at = s.to;
        if at == rev { return (s.len == now.len() && s.mark == mark(now)).then_some(out); }
    }
    None
}

/// An item's contents for matching, whatever order its fields were written in and however a number was spelled (1 or 1.0).
fn item_hash(v: &Value, h: &mut std::collections::hash_map::DefaultHasher) {
    use std::hash::Hash;
    match v {
        Value::Null => 0u8.hash(h),
        Value::Bool(b) => b.hash(h),
        Value::Number(n) => n.as_f64().map(f64::to_bits).hash(h),
        Value::String(s) => s.hash(h),
        Value::Array(a) => { a.len().hash(h); a.iter().for_each(|x| item_hash(x, h)); }
        Value::Object(m) => {
            let mut kv: Vec<_> = m.iter().collect();
            kv.sort_unstable_by(|a, b| a.0.cmp(b.0));
            for (k, x) in kv { k.hash(h); item_hash(x, h); }
        }
    }
}
fn same_item(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_item(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, p)| y.get(k).is_some_and(|q| same_item(p, q))),
        _ => a == b,
    }
}

/// `itemsDelta` from the list `was` to `now`, matching item by item: what an agent's whole list (or any other write of the
/// whole list) changed. With how many items `was` has.
fn delta_between(was: &str, now: &str) -> Option<(String, usize)> {
    use serde_json::value::RawValue;
    use std::hash::Hasher;
    let hash = |v: &Value| { let mut h = std::collections::hash_map::DefaultHasher::new(); item_hash(v, &mut h); h.finish() };
    let old: Vec<Value> = serde_json::from_str(was).ok()?;
    let new: Vec<&RawValue> = serde_json::from_str(now).ok()?;
    let old_hash: Vec<u64> = old.iter().map(hash).collect();
    let mut by: std::collections::HashMap<u64, std::collections::VecDeque<usize>> = std::collections::HashMap::new();
    for (i, h) in old_hash.iter().enumerate() { by.entry(*h).or_default().push_back(i); }
    let mut used = vec![false; old.len()];
    let (mut out, mut run): (Vec<String>, Option<(usize, usize)>) = (vec![], None);
    let close = |out: &mut Vec<String>, run: &mut Option<(usize, usize)>| if let Some((s, n)) = run.take() { out.push(format!("[{s},{n}]")); };
    for raw in new {
        let v: Value = serde_json::from_str(raw.get()).ok()?;
        let h = hash(&v);
        let next = run.map(|(s, n)| s + n).filter(|&i| i < old.len() && !used[i] && old_hash[i] == h && same_item(&old[i], &v));
        let hit = next.or_else(|| {
            let q = by.get_mut(&h)?;
            while q.front().is_some_and(|&i| used[i]) { q.pop_front(); }
            q.iter().copied().find(|&i| !used[i] && same_item(&old[i], &v))
        });
        match hit {
            Some(i) => {
                used[i] = true;
                match &mut run { Some((s, n)) if *s + *n == i => *n += 1, _ => { close(&mut out, &mut run); run = Some((i, 1)); } }
            }
            None => { close(&mut out, &mut run); out.push(raw.get().to_string()); }
        }
    }
    close(&mut out, &mut run);
    Some((format!("[{}]", out.join(",")), old.len()))
}

/// The kinds of item every app has drawn since boards began. An app names any other kind it knows in a save's `knows`.
pub(crate) const FIRST_KINDS: &[&str] = &["stroke", "shape", "text", "note", "image", "dim", "ruler", "angle", "symbol", "graph", "math", "frame"];

/// A whole list from an app that doesn't know a kind (`knows` leaves it out, and none is in the list) keeps the board's items
/// of that kind, at the end: an older app drops what it can't draw, such as chat cards (0.23.10), and its save must not
/// delete them. An app that knows a kind deletes one by leaving it out.
pub(crate) fn keep_unknown(current: &str, items: String, knows: &Value) -> String {
    #[derive(serde::Deserialize)]
    struct Kind<'a> { #[serde(borrow, default)] t: Option<std::borrow::Cow<'a, str>> }
    let kind = |r: &RawValue| serde_json::from_str::<Kind>(r.get()).ok().and_then(|k| k.t).map(|t| t.into_owned());
    let named: Vec<&str> = knows.as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let Ok(had) = serde_json::from_str::<Vec<&RawValue>>(current) else { return items };
    let unknown: Vec<(&RawValue, String)> = had.into_iter().filter_map(|r| Some((r, kind(r)?))).filter(|(_, t)| !FIRST_KINDS.contains(&t.as_str()) && !named.contains(&t.as_str())).collect();
    if unknown.is_empty() { return items; }
    let joined = {
        let Ok(sent) = serde_json::from_str::<Vec<&RawValue>>(&items) else { return items };
        let sent_kinds: std::collections::HashSet<String> = sent.iter().filter_map(|r| kind(r)).collect();
        let keep: Vec<&RawValue> = unknown.into_iter().filter(|(_, t)| !sent_kinds.contains(t)).map(|(r, _)| r).collect();
        if keep.is_empty() { None } else { serde_json::to_string(&sent.into_iter().chain(keep).collect::<Vec<_>>()).ok() }
    };
    joined.unwrap_or(items)
}

/// The kinds this app draws beside those (The Grid).
pub const GRID_KINDS: &[&str] = &["chat", "goal", "widget", "window", "auto", "notebook"];
/// No board goes further than this from its middle, nor holds anything bigger (a guest's cursor has the same limit).
const FAR: f64 = 1e7;

/// What is clearly wrong with an item, in words: a kind there isn't (`knows`: the kinds a newer app says it knows), or a
/// place, size or text the board could not draw it from. An id nothing has (a chat, a goal) is fine: it may not be here yet.
fn broken(it: &Value, knows: &Value) -> Option<String> {
    let Some(t) = it["t"].as_str() else { return Some("it has no `t`, the kind of item it is".into()) };
    let (texts, nums): (&[&str], &[&str]) = match t {
        "stroke" => (&["c"], &["w"]),
        "shape" => (&["k", "c"], &["w", "x1", "y1", "x2", "y2"]),
        "text" | "math" => (&["s", "c"], &["x", "y", "size"]),
        "note" => (&["s", "bg"], &["x", "y", "w", "h"]),
        "image" => (&["src"], &["x", "y", "w", "h"]),
        "dim" => (&["c"], &["w", "x1", "y1", "x2", "y2", "off"]),
        "ruler" => (&["c"], &["x1", "y1", "x2", "y2"]),
        "angle" => (&["c"], &["w", "x", "y", "x1", "y1", "x2", "y2"]),
        "symbol" => (&["kind", "c"], &["x", "y", "w", "h"]),
        "graph" => (&["c"], &["x", "y", "w", "h"]),
        "frame" => (&[], &["x", "y", "w", "h"]),
        "chat" => (&["chat"], &["x", "y", "w", "h"]),
        "goal" => (&["goal"], &["x", "y", "w", "h"]),
        "auto" => (&["trigger"], &["x", "y", "w", "h"]),
        "widget" => (&["kind"], &["x", "y", "w", "h"]),
        "window" => (&["tab"], &["x", "y", "w", "h"]),
        "notebook" => (&["notebook"], &["x", "y", "w", "h"]),
        _ if knows.as_array().is_some_and(|k| k.iter().any(|k| k == t)) => return None,
        _ => return Some(format!("there is no such kind of item; it is one of {}", [FIRST_KINDS, GRID_KINDS].concat().join(", "))),
    };
    let said = |k: &str| match &it[k] { Value::Null => "missing".to_string(), v => v.to_string().chars().take(40).collect() };
    if let Some(k) = texts.iter().find(|k| !it[**k].is_string()) { return Some(format!("`{k}` must be text, and is {}", said(k))); }
    for k in nums {
        let Some(n) = it[*k].as_f64() else { return Some(format!("`{k}` must be a number, and is {}", said(k))) };
        if n.abs() > FAR { return Some(format!("`{k}` is {}, and nothing on a board is past 10 million", said(k))); }
        if n <= 0.0 && matches!(*k, "w" | "h") && (t == "frame" || GRID_KINDS.contains(&t)) { return Some(format!("`{k}` must be more than 0, and is {}", said(k))); }
    }
    if t == "stroke" && !it["p"].as_array().is_some_and(|p| p.len() >= 3 && p.iter().all(|n| n.as_f64().is_some_and(|n| n.abs() <= FAR))) { return Some("`p` must be numbers: [x, y, pressure, x, y, pressure, …]".into()); }
    if t == "widget" && !WIDGETS.iter().any(|(k, _)| it["kind"] == *k) { return Some(format!("there is no {} widget; `kind` is one of {}", said("kind"), WIDGETS.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", "))); }
    None
}

/// Refuses a write over the API whose new or changed items are `broken`, before anything is written. What the board (`id`)
/// holds already is never looked at, however odd. An open board tab's own save (it says its `source`) is taken as it is: refused, all that
/// was drawn since would be stuck behind one odd item moved, pasted or undone. Sync, packs, guests' saves and the app's own
/// writers don't come this way.
pub async fn check_sent(db: &SqlitePool, id: Option<&str>, body: &Value) -> AppResult<()> {
    use std::hash::Hasher;
    if body["source"].is_string() { return Ok(()); }
    let list = |k: &str| body[k].as_array().cloned();
    let sent: Vec<Value> = if let Some(l) = list("items") { l }
        else if let Some(l) = list("itemsDelta") { l.into_iter().filter(|i| !i.is_array()).flat_map(|i| match &i { Value::String(s) => serde_json::from_str(&format!("[{s}]")).unwrap_or_default(), _ => vec![i] }).collect() }
        else if let Some(l) = list("strokes") { l.into_iter().map(|mut s| { if let Some(o) = s.as_object_mut() { o.insert("t".into(), json!("stroke")); } s }).collect() }
        else { return Ok(()) };
    let had: Option<String> = match id { Some(id) => sqlx::query_scalar("SELECT items FROM boards WHERE id = ?").bind(id).fetch_optional(db).await?, None => None };
    let had: Vec<Value> = had.and_then(|h| serde_json::from_str(&h).ok()).unwrap_or_default();
    let hash = |v: &Value| { let mut h = std::collections::hash_map::DefaultHasher::new(); item_hash(v, &mut h); h.finish() };
    let mut by: std::collections::HashMap<u64, Vec<&Value>> = std::collections::HashMap::new();
    for i in &had { by.entry(hash(i)).or_default().push(i); }
    let held = |i: &Value| by.get(&hash(i)).is_some_and(|l| l.iter().any(|h| same_item(h, i)));
    for (n, it) in sent.iter().enumerate() {
        let Some(why) = broken(it, &body["knows"]) else { continue };
        // A picture comes inline and is kept as a reference beside the board.
        if held(it) || serde_json::from_str(&shelve_text(it.to_string()).0).is_ok_and(|i: Value| held(&i)) { continue; }
        return Err(AppError::Invalid(format!("item #{n} ({}): {why}. Nothing was saved", it["t"].as_str().map_or("no kind", |t| t.get(..40).unwrap_or(t)))));
    }
    Ok(())
}

/// What an agent sends to make (`id`: none) or change a board, as the board may take it: an arrow it connects to a chat's card
/// is a line until the owner connects it (`handover::gate`), whichever way the items are said.
pub async fn from_agent(db: &SqlitePool, id: Option<&str>, body: &mut Value) -> AppResult<()> {
    let had: Option<(String, i64)> = match id { Some(id) => sqlx::query_as("SELECT items, updated_at FROM boards WHERE id = ?").bind(id).fetch_optional(db).await?, None => None };
    let (had, rev) = had.unwrap_or_else(|| ("[]".into(), 0));
    let now: Value = serde_json::from_str(&had).unwrap_or_default();
    if let Some(d) = body.get("itemsDelta").filter(|d| !d.is_null()) {
        let Some(base) = body["baseRev"].as_i64() else { return Ok(()) }; // refused where it is written
        if base != rev { return Err(AppError::Conflict(STALE.into())); }
        let (text, ..) = spliced(&had, d, body["itemsOf"].as_u64())?;
        // Said whole from here; what it left out it meant to, so every kind there is one it knows.
        let kinds: Vec<Value> = now.as_array().into_iter().flatten().map(|i| i["t"].clone()).collect();
        let items: Value = serde_json::from_str(&text).map_err(|e| AppError::Invalid(format!("itemsDelta: {e}")))?;
        let o = body.as_object_mut().ok_or_else(|| AppError::Invalid("send a JSON object".into()))?;
        for k in ["itemsDelta", "itemsOf"] { o.remove(k); }
        o.insert("items".into(), items);
        o.insert("knows".into(), kinds.into());
    }
    if let Some(items) = body.get_mut("items").and_then(Value::as_array_mut) { crate::handover::gate(&now, items); }
    Ok(())
}

/// What a write means for the item list: `items` replaces it; an old client's
/// `strokes` replaces only the stroke items and keeps the rest.
fn merged_items(current: &str, body: &Value) -> AppResult<Option<String>> {
    if let Some(items) = body.get("items") {
        return items_text_on(items, current).map(Some);
    }
    let Some(strokes) = body.get("strokes") else { return Ok(None) };
    let Some(strokes) = strokes.as_array() else {
        return Err(AppError::Invalid("strokes must be an array of {c, w, p}".into()));
    };
    let mut all: Vec<Value> = serde_json::from_str::<Vec<Value>>(current).unwrap_or_default();
    all.retain(|i| i["t"] != "stroke");
    all.extend(strokes.iter().cloned().map(|mut s| {
        if let Some(o) = s.as_object_mut() {
            o.insert("t".into(), json!("stroke"));
        }
        s
    }));
    items_text_on(&Value::Array(all), current).map(Some)
}

/// `items` as the text of a board that holds `current`. One without a kind is refused, unless the board holds it already: a
/// whole list says it again.
fn items_text_on(items: &Value, current: &str) -> AppResult<String> {
    let kindless: Vec<&Value> = items.as_array().into_iter().flatten().filter(|i| !i["t"].is_string()).collect();
    if !kindless.is_empty() {
        let had: Vec<Value> = serde_json::from_str(current).unwrap_or_default();
        if kindless.iter().all(|i| had.iter().any(|h| same_item(h, i))) { return full(items.to_string(), current.len()); }
    }
    items_text_over(items, current.len())
}

fn one_of(body: &Value, key: &str, allowed: &[&str]) -> AppResult<Option<String>> {
    match body.get(key).and_then(Value::as_str) {
        None => Ok(None),
        Some(v) if allowed.contains(&v) => Ok(Some(v.to_string())),
        Some(v) => Err(AppError::Invalid(format!("{key} must be one of {}, not {v}", allowed.join(", ")))),
    }
}

const PAPERS: &[&str] = &["plain", "lined", "grid", "dots"];
const TOUCH: &[&str] = &["draw", "pan"];
const PRESSURE: &[&str] = &["light", "normal", "firm"];
const UNITS: &[&str] = &["px", "mm", "cm", "in"];

fn scale_of(body: &Value) -> AppResult<Option<f64>> {
    match body.get("scale") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|s| s.is_finite() && *s > 0.0 && *s < 1e9).map(Some).ok_or_else(|| AppError::Invalid("scale must be a positive number: how many units one board unit is".into())),
    }
}

/// `pages`: `[{id, name}]`, at most Settings → Boards allows (`was`: or as many as the board has), ids unique. `[]` is one unnamed page.
pub(crate) fn pages_text(body: &Value, was: usize) -> AppResult<Option<String>> {
    let Some(p) = body.get("pages").filter(|p| !p.is_null()) else { return Ok(None) };
    let most = max_pages().max(was);
    let bad = || AppError::Invalid(format!("pages must be an array of {{id, name}}: at most {}, each id 1 to 40 characters and unique", if most == usize::MAX { "any number".into() } else { most.to_string() }));
    let a = p.as_array().filter(|a| a.len() <= most).ok_or_else(bad)?;
    let mut ids = std::collections::HashSet::new();
    let clean: Vec<Value> = a
        .iter()
        .map(|x| {
            let id = x["id"].as_str().filter(|i| !i.is_empty() && i.chars().count() <= 40).ok_or_else(bad)?;
            if !ids.insert(id) { return Err(bad()); }
            Ok(json!({ "id": id, "name": x["name"].as_str().unwrap_or("").trim().chars().take(100).collect::<String>() }))
        })
        .collect::<AppResult<_>>()?;
    Ok(Some(Value::Array(clean).to_string()))
}

/// `{title, projectId?, items?, strokes?, paper?, paperColor?, touch?}`.
pub async fn create(db: &SqlitePool, body: &Value) -> AppResult<Board> {
    let title = clean_title(body.get("title").and_then(Value::as_str).unwrap_or(""))?;
    let items = merged_items("[]", body)?.unwrap_or_else(|| "[]".into());
    // A new board starts as Settings → Boards says (boardPaper, boardPaperColor). What one finger does is read live from there.
    let app = crate::limit_resume::app_setting(db, "boardPaper").await;
    let pick = |v: Value, ok: &[&str], d: &str| v.as_str().filter(|s| ok.contains(s)).unwrap_or(d).to_string();
    let paper = one_of(body, "paper", PAPERS)?.unwrap_or_else(|| pick(app, PAPERS, "dots"));
    let touch = one_of(body, "touch", TOUCH)?.unwrap_or_else(|| "draw".into());
    let pressure = one_of(body, "pressure", PRESSURE)?.unwrap_or_else(|| "normal".into());
    let colour_default = crate::limit_resume::app_setting(db, "boardPaperColor").await;
    let colour = body.get("paperColor").and_then(Value::as_str).or(colour_default.as_str()).unwrap_or("").chars().take(64).collect::<String>();
    let unit = one_of(body, "unit", UNITS)?.unwrap_or_else(|| "px".into());
    let scale = scale_of(body)?.unwrap_or(1.0);
    let pages = pages_text(body, 0)?.unwrap_or_else(|| "[]".into());
    let (items, found) = shelve_text(items);
    let id = super::new_id();
    let now = super::now_ts();
    // One write: a crash in between must not leave a board without its pictures.
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query("INSERT INTO boards (id, title, project_id, items, paper, paper_color, touch, pressure, unit, unit_scale, pages, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&title)
        .bind(body.get("projectId").and_then(Value::as_str).filter(|p| !p.is_empty()))
        .bind(&items)
        .bind(&paper)
        .bind(&colour)
        .bind(&touch)
        .bind(&pressure)
        .bind(&unit)
        .bind(scale)
        .bind(&pages)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    keep_pictures(&mut *tx, &id, &items, &found).await?;
    tx.commit().await?;
    get(db, &id).await
}

/// Any of `{title, items, strokes, paper, paperColor, touch, pressure, unit, scale}`; what is left out stays.
pub async fn update(db: &SqlitePool, id: &str, body: &Value) -> AppResult<Board> {
    // Each write lands on the list it was worked out from, so what it changed can be handed on (`steps_since`); one that
    // gives no baseRev and meets another write in between is worked out again on top of that one, as it would have been.
    for _ in 0..8 {
        if let Some(b) = update_once(db, id, body).await? { return Ok(b); }
    }
    Err(AppError::Conflict(STALE.into()))
}

/// Changes a board's items from what it holds now: `change` gets the board and its items, and says whether there is anything
/// to write (else nothing is: `None`). Drawn on in between, it is asked again on what is there then, so nothing is written over.
pub async fn edit(db: &SqlitePool, id: &str, mut change: impl FnMut(&Board, &mut Vec<Value>) -> AppResult<bool>) -> AppResult<Option<Board>> {
    for _ in 0..12 {
        let mut b = get(db, id).await?;
        let mut items: Vec<Value> = b.items.take().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        if !change(&b, &mut items)? { return Ok(None); }
        match update(db, id, &json!({ "items": items, "baseRev": b.updated_at, "knows": GRID_KINDS })).await {
            Err(AppError::Conflict(_)) => continue,
            r => return r.map(Some),
        }
    }
    Err(AppError::Conflict(STALE.into()))
}

async fn update_once(db: &SqlitePool, id: &str, body: &Value) -> AppResult<Option<Board>> {
    let delta = body.get("itemsDelta").filter(|d| !d.is_null());
    if let Some(j) = crate::remote::joined::get(db, id).await {
        if delta.is_some() {
            return Err(AppError::Invalid("a joined board's items are saved whole: send items, not itemsDelta".into()));
        }
        // Saved on the host (409 when stale, as here); read-only once the share has ended.
        // What was saved, at the revision the host gave it: a fresh read here could hand back others' edits as if they were the base.
        crate::remote::joined::save(db, &j, body).await?;
        return local(db, id, Some(&j)).await.map(Some);
    }
    let title = body.get("title").and_then(Value::as_str).map(clean_title).transpose()?;
    let paper = one_of(body, "paper", PAPERS)?;
    let touch = one_of(body, "touch", TOUCH)?;
    let pressure = one_of(body, "pressure", PRESSURE)?;
    let colour = body.get("paperColor").and_then(Value::as_str).map(|c| c.chars().take(64).collect::<String>());
    let unit = one_of(body, "unit", UNITS)?;
    let scale = scale_of(body)?;
    let current: Option<(String, String, i64)> = sqlx::query_as("SELECT items, pages, updated_at FROM boards WHERE id = ?").bind(id).fetch_optional(db).await?;
    let (current, current_pages, rev) = current.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    let pages = pages_text(body, serde_json::from_str::<Vec<Value>>(&current_pages).map_or(0, |p| p.len()))?;
    // `baseRev`: the `updatedAt` this save was made from. A live shared board's
    // clients merge (src/lib/boardLive.ts), so a save from a stale read is refused, not allowed to win.
    let base_rev = body.get("baseRev").and_then(Value::as_i64);
    if base_rev.is_some_and(|b| b != rev) {
        return Err(AppError::Conflict(STALE.into()));
    }
    let (mut items, mut sent) = match delta {
        Some(_) if base_rev.is_none() => return Err(AppError::Invalid("itemsDelta needs the baseRev it counts from".into())),
        Some(d) => { let (t, step, of) = spliced(&current, d, body.get("itemsOf").and_then(Value::as_u64))?; (Some(t), Some((step, of))) }
        None => (merged_items(&current, body)?.map(|t| if body.get("items").is_some() { keep_unknown(&current, t, &body["knows"]) } else { t }), None),
    };
    let shared = items.is_some() && crate::remote::share::board_shared(db, id).await;
    if shared {
        // Shared: every item keeps a `u` of its own, which the merge goes by.
        sent = None; // what was sent may have been given ids: worked out from the list as written
        items = items.map(|t| {
            let mut v: Vec<Value> = serde_json::from_str(&t).unwrap_or_default();
            if crate::remote::share::with_ids(&mut v) { Value::Array(v).to_string() } else { t }
        });
    }
    if let (Some(p), None) = (&pages, &items) {
        // Pages written without items: each item stays on the page that shows it, and goes with a page that is gone. With none of
        // the old pages left, what the first one shows stays on the first.
        use crate::tools::boards::{page_ids, page_of};
        let ids = |p: &str| page_ids(&serde_json::from_str(p).unwrap_or_default());
        let (was, now) = (ids(&current_pages), ids(p));
        let mut all: Vec<Value> = serde_json::from_str(&current).unwrap_or_default();
        if !was.is_empty() {
            let (anew, mut changed) = (!was.iter().any(|w| now.contains(w)), false);
            all.retain_mut(|i| {
                let on = page_of(i, &was);
                match now.iter().position(|n| *n == was[on]) {
                    Some(at) => { if page_of(i, &now) != at { i["pg"] = json!(was[on]); changed = true; } true }
                    None => { let stays = anew && on == 0; changed |= !stays; stays }
                }
            });
            if changed { items = Some(Value::Array(all).to_string()); }
        }
    }
    // Pictures out of the items and beside the board, in what is written and in what is handed on to open tabs.
    let mut found = vec![];
    if let Some(t) = items.take() { let (t, f) = shelve_text(t); items = Some(t); found = f; }
    if let Some((step, of)) = sent.take() { sent = Some((shelve_text(step).0, of)); }
    if let (true, Some(t)) = (shared, &items) {
        // A friend's older app holds the pictures inline: that is what has to fit.
        let now = whole_len(db, id, t, &found).await?;
        if now > whole_len(db, id, &current, &[]).await? { fits_shared(now)?; } // one that is over already may still be made smaller
    }
    if items.as_deref().is_some_and(|n| n != current) {
        snapshot(db, id, "", &current, &current_pages, false).await?;
    }
    if let Some(t) = &items { keep_pictures(&mut *db.acquire().await?, id, t, &found).await?; }
    let drew = items.as_deref().is_some_and(|n| n != current) || pages.as_deref().is_some_and(|n| n != current_pages);
    let done: Option<(i64,)> = sqlx::query_as(
        "UPDATE boards SET title = COALESCE(?, title), items = COALESCE(?, items), paper = COALESCE(?, paper), \
         paper_color = COALESCE(?, paper_color), touch = COALESCE(?, touch), pressure = COALESCE(?, pressure), \
         unit = COALESCE(?, unit), unit_scale = COALESCE(?, unit_scale), pages = COALESCE(?, pages), updated_at = MAX(?, updated_at + 1), \
         drawn_at = CASE WHEN ? THEN NULL ELSE COALESCE(drawn_at, updated_at) END \
         WHERE id = ? AND updated_at = ? RETURNING updated_at",
    )
    .bind(title)
    .bind(items.as_deref())
    .bind(paper)
    .bind(colour)
    .bind(touch)
    .bind(pressure)
    .bind(unit)
    .bind(scale)
    .bind(pages)
    .bind(super::now_ts())
    .bind(drew)
    .bind(id)
    .bind(rev)
    .fetch_optional(db)
    .await?;
    let Some((to,)) = done else {
        if base_rev.is_some() { return Err(AppError::Conflict(STALE.into())); }
        return Ok(None); // another write came between: again, on top of it
    };
    let after = items.as_deref().unwrap_or(&current);
    let step = match (&items, sent) {
        (None, _) => serde_json::from_str::<Vec<&serde_json::value::RawValue>>(&current).ok().map(|l| (format!("[[0,{}]]", l.len()), l.len())),
        (Some(_), Some(sent)) => Some(sent),
        (Some(t), _) => { let (w, n) = (current.clone(), t.clone()); tokio::task::spawn_blocking(move || delta_between(&w, &n)).await.ok().flatten() } // 0.1 s for 10,000 strokes: off the threads that answer requests
    };
    match step {
        Some((d, of)) => keep_step(id, rev, to, of, after, d),
        None => { if let Ok(mut all) = STEPS.lock() { all.remove(id); } }
    }
    if delta.is_some() {
        // Without the items: they are what the sender has. One that gets them was not understood (an app from before 0.23.8) and sends them whole.
        let cols = COLS.replacen(" items,", " '[]',", 1);
        let row: Option<Row> = sqlx::query_as(&format!("SELECT {cols} FROM boards WHERE id = ?")).bind(id).fetch_optional(db).await?;
        let mut b = row.map(|r| board(r, false)).ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
        b.size = Some(size_now(after.len()));
        return Ok(Some(b));
    }
    let mut b = get(db, id).await?;
    b.size = Some(size_now(after.len()));
    Ok(Some(b))
}

/// History: a version is kept before the first save that follows `HISTORY_GAP_MS` of quiet, so a long
/// session leaves one every few minutes; `force` (a named version, or before a restore) skips the wait.
const HISTORY_GAP_MS: i64 = 5 * 60 * 1000;
/// Versions are thinned by age as the original's are (`thin`); this caps what is left, and at most `HISTORY_BYTES` of
/// them (the newest two always stay). A picture is stored once in `board_blobs`, and a version holds `blob:<sha256>`
/// in its place, so a version costs its strokes, not its pictures.
const HISTORY_CAP: i64 = 60;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;

/// The versions to drop, as Workings thins its copies: every one from the last hour, the newest in each three hours for
/// a day, one a day for a fortnight, then one a week for eight weeks. A named version always stays. Rows are (id, at, named).
fn thin(rows: &[(String, i64, bool)], now: i64) -> Vec<String> {
    let mut rows: Vec<&(String, i64, bool)> = rows.iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1));
    let (mut seen, mut weeks, mut drop) = (std::collections::HashSet::new(), 0, Vec::new());
    for (id, at, named) in rows {
        let age = now - at;
        let key = if age < HOUR_MS { ('m', *at) } else if age < DAY_MS { ('h', at / (3 * HOUR_MS)) } else if age < 14 * DAY_MS { ('d', at / DAY_MS) } else { ('w', at / (7 * DAY_MS)) };
        let fresh = seen.insert(key);
        if fresh && key.0 == 'w' { weeks += 1; }
        if !*named && (!fresh || (key.0 == 'w' && weeks > 8)) { drop.push(id.clone()); }
    }
    drop
}
/// ...and at most this many characters of items in all (the newest is always kept).
const HISTORY_BYTES: i64 = 48_000_000;
const BLOB_MIN: usize = 2048;

// ── Pictures beside the board (R30 option B, docs/designs/r30-board-limits.md) ──
// A picture's data URL is kept once in `board_blobs` by its sha256, and the items hold `"src":"blob:<sha256>"` in its place,
// as versions always did: a board is its ink, so a save or an open moves kilobytes, not every picture again. The items stay
// text: a picture is found and swapped where it sits, nothing is parsed and written out again, so one read back is byte for
// byte the one saved. Whoever reads a board gets its pictures inline (`inflate`) unless it says it takes references (the window).

const REF: &str = "blob:";
const REF_LEN: usize = 5 + 64;
/// A picture neither the board nor a version refers to is dropped this long after that is first seen: an undo in a tab
/// still open may bring it back.
const BLOB_GRACE_MS: i64 = 7 * DAY_MS;

/// Whether `"src":` ends just before byte `q`, the opening quote of a value.
fn after_src_key(b: &[u8], q: usize) -> bool {
    let ws = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r');
    let mut k = q;
    while k > 0 && ws(b[k - 1]) { k -= 1; }
    if k == 0 || b[k - 1] != b':' { return false; }
    k -= 1;
    while k > 0 && ws(b[k - 1]) { k -= 1; }
    k >= 5 && &b[k - 5..k] == b"\"src\""
}

/// Each `"src"` value in the items' text that starts with `prefix`, as the byte range inside its quotes. One with an
/// escape in it is left alone: its text is not its value.
fn srcs<'a>(text: &'a str, prefix: &str) -> impl Iterator<Item = (usize, usize)> + 'a {
    let (b, pat) = (text.as_bytes(), format!("\"{prefix}"));
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some(i) = text[from..].find(&pat) {
            let start = from + i + 1;
            from = start;
            if !after_src_key(b, start - 1) { continue; }
            let n = text[start..].find('"')?; // memchr: a picture is megabytes
            if b[start..start + n].contains(&b'\\') { from = start + n + 1; continue; }
            from = start + n + 1;
            return Some((start, start + n));
        }
        None
    })
}

fn is_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit())
}

/// The fingerprints the items' pictures refer to, each once.
fn refs_in(text: &str) -> Vec<&str> {
    let mut seen = std::collections::HashSet::new();
    srcs(text, REF).map(|(a, z)| &text[a + REF.len()..z]).filter(|h| is_hash(h) && seen.insert(*h)).collect()
}

/// Every `blob:<hash>` anywhere in a text, keys or not: what may not be cleared away (looser than `refs_in` on purpose).
fn mentions(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices(REF).filter_map(|(i, _)| text.get(i + REF.len()..i + REF_LEN)).filter(|h| is_hash(h))
}

/// A picture inline in the items (a data URL of `BLOB_MIN` or more).
fn inline_pictures(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    srcs(text, "data:").filter(|(a, z)| z - a >= BLOB_MIN)
}

/// What the items weigh with their pictures beside them: what counts towards a board's limit.
pub(crate) fn stored_len(text: &str) -> usize {
    text.len() - inline_pictures(text).map(|(a, z)| z - a - REF_LEN).sum::<usize>()
}

/// The items with every inline picture out, `blob:<hash>` in its place, and each picture once.
pub(crate) fn shelve_text(text: String) -> (String, Vec<(String, String)>) {
    use sha2::{Digest, Sha256};
    let (mut out, mut last, mut found) = (String::new(), 0, Vec::<(String, String)>::new());
    for (a, z) in inline_pictures(&text) {
        let data = &text[a..z];
        let hash = format!("{:x}", Sha256::digest(data.as_bytes()));
        out.push_str(&text[last..a]);
        out.push_str(REF);
        out.push_str(&hash);
        last = z;
        if !found.iter().any(|(h, _)| *h == hash) { found.push((hash, data.to_string())); }
    }
    if last == 0 { return (text, found); }
    out.push_str(&text[last..]);
    (out, found)
}

/// The items with the pictures in `got` put back in place of their references.
fn inflate_with(text: &str, got: &std::collections::HashMap<String, String>) -> String {
    let (mut out, mut last) = (String::new(), 0);
    for (a, z) in srcs(text, REF) {
        let Some(d) = got.get(&text[a + REF.len()..z]) else { continue };
        out.push_str(&text[last..a]);
        if d.bytes().any(|c| c == b'"' || c == b'\\' || c < 0x20) {
            let q = serde_json::to_string(d).unwrap_or_default(); // only a version from before 0.23.9 could hold one
            out.push_str(&q[1..q.len().saturating_sub(1)]);
        } else {
            out.push_str(d);
        }
        last = z;
    }
    if last == 0 { return text.to_string(); }
    out.push_str(&text[last..]);
    out
}

/// The pictures `hashes` stand for: this board's, else any board's (the same fingerprint is the same picture).
async fn blobs_of(c: &mut sqlx::SqliteConnection, id: &str, hashes: &[&str]) -> AppResult<std::collections::HashMap<String, String>> {
    let mut got = std::collections::HashMap::new();
    for part in hashes.chunks(400) {
        let marks = vec!["?"; part.len()].join(",");
        let sql = format!("SELECT hash, data FROM board_blobs WHERE board_id = ? AND hash IN ({marks})");
        let mut q = sqlx::query_as::<_, (String, String)>(&sql).bind(id);
        for h in part { q = q.bind(*h); }
        got.extend(q.fetch_all(&mut *c).await?);
        let rest: Vec<&&str> = part.iter().filter(|h| !got.contains_key(**h)).collect();
        if rest.is_empty() { continue; }
        let marks = vec!["?"; rest.len()].join(",");
        let sql = format!("SELECT hash, data FROM board_blobs WHERE hash IN ({marks}) GROUP BY hash");
        let mut q = sqlx::query_as::<_, (String, String)>(&sql);
        for h in rest { q = q.bind(&**h); }
        got.extend(q.fetch_all(&mut *c).await?);
    }
    Ok(got)
}

/// The items with their pictures inline, as a client that knows nothing of references reads them.
pub(crate) async fn inflate_on(c: &mut sqlx::SqliteConnection, id: &str, text: String) -> AppResult<String> {
    let refs = refs_in(&text);
    if refs.is_empty() { return Ok(text); }
    let got = blobs_of(c, id, &refs).await?;
    Ok(inflate_with(&text, &got))
}
pub(crate) async fn inflate(db: &SqlitePool, id: &str, text: String) -> AppResult<String> {
    inflate_on(&mut *db.acquire().await?, id, text).await
}

/// Keep `found` beside board `id`, and every picture its items refer to: one pasted from another board is copied from
/// there. A reference no board has is refused, as the save would lose that picture.
pub(crate) async fn keep_pictures(c: &mut sqlx::SqliteConnection, id: &str, stored: &str, found: &[(String, String)]) -> AppResult<()> {
    for (h, d) in found {
        // One kept already is not written again (a client that sends pictures inline sends them on every save).
        sqlx::query("INSERT INTO board_blobs (board_id, hash, data) VALUES (?, ?, ?) ON CONFLICT(board_id, hash) DO UPDATE SET gone_at = NULL WHERE gone_at IS NOT NULL").bind(id).bind(h).bind(d).execute(&mut *c).await?;
    }
    let refs = refs_in(stored);
    for part in refs.chunks(400) {
        let marks = vec!["?"; part.len()].join(",");
        // Seen again first, so a clear-away that has not run yet no longer can (it only takes a row still marked).
        let sql = format!("UPDATE board_blobs SET gone_at = NULL WHERE board_id = ? AND gone_at IS NOT NULL AND hash IN ({marks})");
        let mut q = sqlx::query(&sql).bind(id);
        for h in part { q = q.bind(*h); }
        q.execute(&mut *c).await?;
        let sql = format!("SELECT hash FROM board_blobs WHERE board_id = ? AND hash IN ({marks})");
        let mut q = sqlx::query_scalar::<_, String>(&sql).bind(id);
        for h in part { q = q.bind(*h); }
        let have: std::collections::HashSet<String> = q.fetch_all(&mut *c).await?.into_iter().collect();
        for h in part.iter().filter(|h| !have.contains(**h)) {
            let n = sqlx::query("INSERT INTO board_blobs (board_id, hash, data) SELECT ?1, hash, data FROM board_blobs WHERE hash = ?2 LIMIT 1").bind(id).bind(*h).execute(&mut *c).await?.rows_affected();
            if n == 0 {
                return Err(AppError::Invalid(format!("a picture in this save (src blob:{h}) is not kept in this app any more: send it as a data URL")));
            }
        }
    }
    Ok(())
}

/// Whether the items refer to a picture board `id` itself doesn't keep.
pub(crate) async fn names_another_boards_picture(db: &SqlitePool, id: &str, items: &str) -> AppResult<bool> {
    let refs = refs_in(items);
    let here: std::collections::HashSet<String> = if refs.is_empty() { return Ok(false) } else {
        sqlx::query_scalar("SELECT hash FROM board_blobs WHERE board_id = ?1").bind(id).fetch_all(db).await?.into_iter().collect()
    };
    Ok(refs.iter().any(|h| !here.contains(*h)))
}

/// What the pictures beside the board weigh, each once.
pub(crate) async fn pictures_beside(db: &SqlitePool, id: &str, stored: &str) -> AppResult<usize> {
    let refs = refs_in(stored);
    let mut n = 0i64;
    for part in refs.chunks(400) {
        let marks = vec!["?"; part.len()].join(",");
        let sql = format!("SELECT COALESCE(SUM(length(data)), 0) FROM board_blobs WHERE board_id = ? AND hash IN ({marks})");
        let mut q = sqlx::query_scalar::<_, i64>(&sql).bind(id);
        for h in part { q = q.bind(*h); }
        n += q.fetch_one(db).await?;
    }
    Ok(n.max(0) as usize)
}

/// What the items weigh with every picture inline, as an app from before 0.23.9 holds them (a shared board's limit).
async fn whole_len(db: &SqlitePool, id: &str, stored: &str, found: &[(String, String)]) -> AppResult<usize> {
    let refs = refs_in(stored);
    if refs.is_empty() { return Ok(stored.len()); }
    let mut sizes: std::collections::HashMap<String, usize> = found.iter().map(|(h, d)| (h.clone(), d.len())).collect();
    for part in refs.chunks(400) {
        let marks = vec!["?"; part.len()].join(",");
        let sql = format!("SELECT hash, length(data) FROM board_blobs WHERE board_id = ? AND hash IN ({marks})");
        let mut q = sqlx::query_as::<_, (String, i64)>(&sql).bind(id);
        for h in part { q = q.bind(*h); }
        for (h, l) in q.fetch_all(db).await? { sizes.entry(h).or_insert(l.max(0) as usize); }
    }
    Ok(srcs(stored, REF).fold(stored.len(), |n, (a, z)| n + sizes.get(&stored[a + REF.len()..z]).map_or(0, |l| l.saturating_sub(z - a))))
}

/// A board from before pictures were kept beside it, moved over on its first read here: in one transaction, kept only
/// when the board reads back exactly as it was; otherwise it stays as it was (and is tried again on its next read).
async fn move_over(db: &SqlitePool, id: &str, items: String) -> String {
    if inline_pictures(&items).next().is_none() { return items; }
    match try_move_over(db, id, &items).await {
        Ok(Some(moved)) => moved,
        Ok(None) => items,
        Err(e) => { tracing::warn!("board {id}: pictures not moved beside it: {e}"); items }
    }
}
async fn try_move_over(db: &SqlitePool, id: &str, old: &str) -> AppResult<Option<String>> {
    let (new, found) = shelve_text(old.to_string());
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    keep_pictures(&mut tx, id, &new, &found).await?;
    // Its revision stays: what it holds is the same, so open tabs and the phone carry on as they were.
    if sqlx::query("UPDATE boards SET items = ?2 WHERE id = ?1 AND items = ?3").bind(id).bind(&new).bind(old).execute(&mut *tx).await?.rows_affected() == 0 {
        return Ok(None); // written meanwhile: that write moved them
    }
    let back: String = sqlx::query_scalar("SELECT items FROM boards WHERE id = ?").bind(id).fetch_one(&mut *tx).await?;
    if inflate_on(&mut tx, id, back).await? != old {
        tracing::warn!("board {id}: its pictures did not read back the same; left as it was");
        return Ok(None); // dropped: rolled back
    }
    tx.commit().await?;
    Ok(Some(new))
}

/// Clear away the pictures nothing refers to any more, `BLOB_GRACE_MS` after that is first seen; one referred to again stays.
async fn tidy_pictures(db: &SqlitePool, id: &str, now: i64) -> AppResult<()> {
    let texts: Vec<String> = sqlx::query_scalar("SELECT items FROM boards WHERE id = ?1 UNION ALL SELECT items FROM board_versions WHERE board_id = ?1").bind(id).fetch_all(db).await?;
    let used: std::collections::HashSet<&str> = texts.iter().flat_map(|t| mentions(t)).collect();
    let rows: Vec<(String, Option<i64>)> = sqlx::query_as("SELECT hash, gone_at FROM board_blobs WHERE board_id = ?").bind(id).fetch_all(db).await?;
    for (h, gone) in rows {
        let q = match (used.contains(h.as_str()), gone) {
            (true, Some(_)) => sqlx::query("UPDATE board_blobs SET gone_at = NULL WHERE board_id = ? AND hash = ?").bind(id).bind(&h),
            (false, None) => sqlx::query("UPDATE board_blobs SET gone_at = ? WHERE board_id = ? AND hash = ? AND gone_at IS NULL").bind(now).bind(id).bind(&h),
            // Only while still marked: a save that refers to it again unmarks it first (`keep_pictures`).
            (false, Some(t)) if now - t >= BLOB_GRACE_MS => sqlx::query("DELETE FROM board_blobs WHERE board_id = ? AND hash = ? AND gone_at <= ?").bind(id).bind(&h).bind(now - BLOB_GRACE_MS),
            _ => continue,
        };
        q.execute(db).await?;
    }
    Ok(())
}

/// The most one picture may weigh as a data URL.
const MAX_PICTURE: usize = 64 << 20;

/// A picture put beside board `id` before an item refers to it (the window does this as you paste, so a save of the board
/// never carries it): `{src: a data:image/… URL}` → `{hash, src: "blob:<hash>"}`, what the item's `src` is then.
pub async fn put_picture(db: &SqlitePool, id: &str, src: &str) -> AppResult<Value> {
    use sha2::{Digest, Sha256};
    if crate::remote::joined::get(db, id).await.is_some() {
        return Err(AppError::Invalid("a joined board's pictures go to its host with the save: put them in the items".into()));
    }
    sqlx::query_scalar::<_, i64>("SELECT 1 FROM boards WHERE id = ?").bind(id).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    if !src.starts_with("data:image/") || src.len() < BLOB_MIN || src.bytes().any(|c| c == b'"' || c == b'\\' || c < 0x20) {
        return Err(AppError::Invalid(format!("src must be a picture as a data URL (data:image/…;base64,…) of at least {BLOB_MIN} characters; a smaller one goes in the items")));
    }
    if src.len() > MAX_PICTURE {
        return Err(AppError::Invalid(format!("the picture is {} MB; one may be at most {} MB", src.len() >> 20, MAX_PICTURE >> 20)));
    }
    let hash = format!("{:x}", Sha256::digest(src.as_bytes()));
    keep_pictures(&mut *db.acquire().await?, id, "", &[(hash.clone(), src.to_string())]).await?;
    Ok(json!({ "hash": hash, "src": format!("{REF}{hash}") }))
}

/// A picture beside any board, by its fingerprint: `{hash, src}` (`GET /api/boards/pictures/:hash`).
pub async fn picture(db: &SqlitePool, hash: &str) -> AppResult<Value> {
    if !is_hash(hash) { return Err(AppError::Invalid("a picture's fingerprint is 64 hex characters (the part after blob:)".into())); }
    let d: Option<String> = sqlx::query_scalar("SELECT data FROM board_blobs WHERE hash = ? LIMIT 1").bind(hash).fetch_optional(db).await?;
    d.map(|src| json!({ "hash": hash, "src": src })).ok_or_else(|| AppError::NotFound(format!("picture {hash}")))
}

async fn snapshot(db: &SqlitePool, id: &str, label: &str, items: &str, pages: &str, force: bool) -> AppResult<bool> {
    if items == "[]" && !force {
        return Ok(false);
    }
    // Only the time first: an autosave inside the quiet gap must not read the last version's items, nor these.
    let last: Option<(i64,)> = sqlx::query_as("SELECT created_at FROM board_versions WHERE board_id = ? ORDER BY created_at DESC, rowid DESC LIMIT 1").bind(id).fetch_optional(db).await?;
    let now = super::now_ts();
    if let Some((at,)) = last {
        if !force && now - at < HISTORY_GAP_MS {
            return Ok(false);
        }
    }
    let (shelved, found) = shelve_text(items.to_string());
    keep_pictures(&mut *db.acquire().await?, id, "", &found).await?; // a board not yet moved over: its pictures, for the version
    let items = &shelved;
    if last.is_some() {
        let same: (bool,) = sqlx::query_as("SELECT items = ?2 AND pages = ?3 FROM board_versions WHERE board_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1").bind(id).bind(items).bind(pages).fetch_one(db).await?;
        if same.0 {
            // Named, it is one that isn't thinned out later.
            sqlx::query("UPDATE board_versions SET label = ?2 WHERE ?2 != '' AND label = '' AND id = (SELECT id FROM board_versions WHERE board_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1)").bind(id).bind(label).execute(db).await?;
            return Ok(false);
        }
    }
    sqlx::query("INSERT INTO board_versions (id, board_id, created_at, label, items, pages) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(super::new_id()).bind(id).bind(now).bind(label).bind(items).bind(pages).execute(db).await?;
    let rows: Vec<(String, i64, bool)> = sqlx::query_as("SELECT id, created_at, label != '' FROM board_versions WHERE board_id = ?").bind(id).fetch_all(db).await?;
    for gone in thin(&rows, now) {
        sqlx::query("DELETE FROM board_versions WHERE id = ?").bind(gone).execute(db).await?;
    }
    // Both caps are for the versions the app keeps by itself: one the user named stays, as in `thin`.
    sqlx::query("DELETE FROM board_versions WHERE board_id = ?1 AND label IN ('', 'Before a restore') AND id NOT IN (SELECT id FROM board_versions WHERE board_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2)")
        .bind(id).bind(HISTORY_CAP).execute(db).await?;
    // Over the byte cap: drop the oldest until it fits, keeping the newest two.
    sqlx::query("DELETE FROM board_versions WHERE board_id = ?1 AND label IN ('', 'Before a restore') AND id IN (SELECT id FROM (SELECT id, SUM(length(items)) OVER (ORDER BY created_at DESC, rowid DESC) AS run, ROW_NUMBER() OVER (ORDER BY created_at DESC, rowid DESC) AS n FROM board_versions WHERE board_id = ?1) WHERE run > ?2 AND n > 2)")
        .bind(id).bind(HISTORY_BYTES).execute(db).await?;
    tidy_pictures(db, id, now).await?;
    Ok(true)
}

/// Keep the board as it is now under a name (nothing new when it matches the last version): `{versions}`.
pub async fn save_version(db: &SqlitePool, id: &str, label: &str) -> AppResult<Value> {
    let cur: Option<(String, String)> = sqlx::query_as("SELECT items, pages FROM boards WHERE id = ?").bind(id).fetch_optional(db).await?;
    let (items, pages) = cur.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    let label: String = label.trim().chars().take(100).collect();
    snapshot(db, id, &label, &items, &pages, true).await?;
    Ok(json!({ "versions": list_versions(db, id).await? }))
}

/// Versions, newest first, without their items: `[{id, createdAt, label, items}]` (`items` is how many).
pub async fn list_versions(db: &SqlitePool, id: &str) -> AppResult<Vec<Value>> {
    get(db, id).await?;
    let rows: Vec<(String, i64, String, i64)> = sqlx::query_as("SELECT id, created_at, label, json_array_length(items) FROM board_versions WHERE board_id = ? ORDER BY created_at DESC, rowid DESC").bind(id).fetch_all(db).await?;
    Ok(rows.into_iter().map(|(id, at, label, n)| json!({ "id": id, "createdAt": at, "label": label, "items": n })).collect())
}

/// Put a version back. The board as it is now is kept first, so a restore is itself one step back.
pub async fn restore_version(db: &SqlitePool, id: &str, version_id: &str) -> AppResult<Board> {
    if crate::remote::joined::get(db, id).await.is_some() {
        return Err(AppError::Invalid("This board is a friend's, so an earlier version can't be put back on it. Open the version as a new board instead.".into()));
    }
    let v: Option<(String, String)> = sqlx::query_as("SELECT items, pages FROM board_versions WHERE id = ? AND board_id = ?").bind(version_id).bind(id).fetch_optional(db).await?;
    let (mut items, pages) = v.ok_or_else(|| AppError::NotFound(format!("version {version_id} of board {id}")))?;
    // The version's pictures are beside the board already: it goes back as it is kept, references and all.
    if crate::remote::share::board_shared(db, id).await {
        // From before it was shared, its items have no `u`: each guest's app would make up its own, and show everything twice.
        let mut all: Vec<Value> = serde_json::from_str(&items).unwrap_or_default();
        if crate::remote::share::with_ids(&mut all) { items = Value::Array(all).to_string(); }
        fits_shared(whole_len(db, id, &items, &[]).await?)?;
    }
    for _ in 0..12 {
        let cur: (String, String, i64) = sqlx::query_as("SELECT items, pages, updated_at FROM boards WHERE id = ?").bind(id).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
        snapshot(db, id, "Before a restore", &cur.0, &cur.1, true).await?;
        keep_pictures(&mut *db.acquire().await?, id, &items, &[]).await?;
        let done = sqlx::query("UPDATE boards SET items = ?, pages = ?, updated_at = MAX(?, updated_at + 1), drawn_at = NULL WHERE id = ? AND updated_at = ?")
            .bind(&items).bind(&pages).bind(super::now_ts()).bind(id).bind(cur.2).execute(db).await?;
        if done.rows_affected() > 0 { return get(db, id).await; } // else drawn on since the copy was kept: keep that too
    }
    Err(AppError::Conflict(STALE.into()))
}

/// A version as a new board beside this one (the original's "Open as a new board"): the version's items and pages, with
/// this board's project, paper, colour, touch, pressure, unit and scale. The board itself is left as it is.
pub async fn copy_version(db: &SqlitePool, id: &str, version_id: &str, title: Option<&str>) -> AppResult<Board> {
    let v: Option<(String, String)> = sqlx::query_as("SELECT items, pages FROM board_versions WHERE id = ? AND board_id = ?").bind(version_id).bind(id).fetch_optional(db).await?;
    let (items, pages) = v.ok_or_else(|| AppError::NotFound(format!("version {version_id} of board {id}")))?;
    let b = get(db, id).await?; // the new board takes the version's pictures from this one, by fingerprint (`keep_pictures`)
    let title = title.map(str::trim).filter(|t| !t.is_empty()).map(str::to_string).unwrap_or_else(|| format!("{} (an earlier version)", b.title));
    let parse = |s: &str| serde_json::from_str::<Value>(s).unwrap_or_else(|_| json!([]));
    create(db, &json!({ "title": title, "projectId": b.project_id, "items": parse(&items), "pages": parse(&pages), "paper": b.paper, "paperColor": b.paper_color, "touch": b.touch, "pressure": b.pressure, "unit": b.unit, "scale": b.scale })).await
}

/// "Make an editable copy" of a joined board whose share has ended: a plain local board (no join row, no token,
/// no host), with the copy's items and pages and no file paths. The joined copy is left as it is.
pub async fn copy_joined(db: &SqlitePool, id: &str) -> AppResult<Board> {
    let j = crate::remote::joined::get(db, id).await.ok_or_else(|| AppError::Invalid("Only a joined board can be copied this way.".into()))?;
    if !j.ended {
        return Err(AppError::Invalid("The share is still live: the copy is the host's board. Copy it once the share has ended.".into()));
    }
    let b = get(db, id).await?;
    let items = crate::remote::joined::clean_items(&b.items.clone().unwrap_or_else(|| json!([])));
    create(db, &json!({ "title": format!("{} (copy)", crate::util::names::cut(&b.title, 190)), "items": items, "pages": b.pages, "paper": b.paper, "paperColor": b.paper_color, "touch": b.touch, "pressure": b.pressure, "unit": b.unit, "scale": b.scale })).await
}

const MAX_AUDIO_BYTES: usize = 24 * 1024 * 1024;

/// The sound recorded with a board: `{mime, ms, src (a data URL)}`.
pub async fn get_audio(db: &SqlitePool, id: &str) -> AppResult<Value> {
    let r: Option<(String, i64, String, String)> = sqlx::query_as("SELECT mime, ms, src, events FROM board_audio WHERE board_id = ?").bind(id).fetch_optional(db).await?;
    r.map(|(mime, ms, src, ev)| json!({ "mime": mime, "ms": ms, "src": src, "events": serde_json::from_str::<Value>(&ev).unwrap_or_else(|_| json!([])) })).ok_or_else(|| AppError::NotFound(format!("a recording on board {id}")))
}

/// `{src: a data URL (audio/…), ms, events?}` replaces the board's recording. `events` are what happened besides drawing,
/// for the replay: `{at, k: "page", id}` (the page in front from `at` ms) and `{at, k: "erase", page, item}` (the item was erased then).
pub async fn set_audio(db: &SqlitePool, id: &str, body: &Value) -> AppResult<Board> {
    get(db, id).await?;
    let src = body["src"].as_str().unwrap_or("");
    let mime = src.strip_prefix("data:").and_then(|r| r.split(&[';', ','][..]).next()).filter(|m| m.starts_with("audio/") || m.starts_with("video/webm")).ok_or_else(|| AppError::Invalid("src must be an audio data URL (data:audio/webm;base64,…)".into()))?;
    let ms = body["ms"].as_i64().filter(|m| *m > 0).ok_or_else(|| AppError::Invalid("ms must be the recording's length in milliseconds".into()))?;
    if src.len() > MAX_AUDIO_BYTES {
        return Err(AppError::Invalid(format!("the recording is {} MB; a board keeps at most {}", src.len() >> 20, MAX_AUDIO_BYTES >> 20)));
    }
    let events = body["events"].as_array().map(|a| Value::Array(a.clone()).to_string()).unwrap_or_else(|| "[]".into());
    sqlx::query("INSERT INTO board_audio (board_id, mime, ms, src, events, created_at) VALUES (?1, ?2, ?3, ?4, ?6, ?5) ON CONFLICT(board_id) DO UPDATE SET mime = ?2, ms = ?3, src = ?4, events = ?6, created_at = ?5")
        .bind(id).bind(mime).bind(ms).bind(src).bind(super::now_ts()).bind(events).execute(db).await?;
    get(db, id).await
}

/// Drop the recording, and the `at` times the strokes carry: nothing is left to replay.
pub async fn delete_audio(db: &SqlitePool, id: &str) -> AppResult<Board> {
    let b = get(db, id).await?;
    sqlx::query("DELETE FROM board_audio WHERE board_id = ?").bind(id).execute(db).await?;
    let now = edit(db, id, |_, items| {
        for o in items.iter_mut().filter_map(Value::as_object_mut) { o.remove("at"); }
        Ok(true)
    }).await?;
    Ok(now.unwrap_or(b))
}

pub async fn delete(db: &SqlitePool, id: &str) -> AppResult<()> {
    // The room chat of a shared board goes with it (its shares and guests cascade); the share rows cascade from the board, so read them first.
    let rooms: Vec<String> = sqlx::query_scalar("SELECT DISTINCT chat_id FROM chat_shares WHERE board_id = ?1").bind(id).fetch_all(db).await?;
    let joined = crate::remote::joined::get(db, id).await.is_some();
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let done = sqlx::query("DELETE FROM boards WHERE id = ?").bind(id).execute(&mut *tx).await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("board {id}")));
    }
    // Its notebooks go with it (cascade); their to-dos would still fire and open a board that is gone.
    sqlx::query("DELETE FROM reminders_fired WHERE reminder_id IN (SELECT id FROM reminders WHERE board_id = ?1)").bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM reminders WHERE board_id = ?1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    // Leaving a joined board: its token is forgotten here; the host is not told or touched (it lists the guest until it removes it).
    if joined {
        crate::remote::joined::forget(db, id).await;
    }
    for chat in rooms {
        crate::commands::chats::delete_row(db, &chat).await?;
        crate::commands::chats::after_delete(db, &chat).await;
    }
    Ok(())
}

/// Tell every window and paired device; `source` says which window saved it, so
/// that one does not reload the strokes it just drew.
pub fn announce(app: &AppHandle, id: &str, deleted: bool, source: Option<&str>) {
    let _ = app.emit("boards-changed", json!({ "id": id, "deleted": deleted, "source": source }));
    if deleted {
        let _ = app.emit("reminders-changed", json!({ "boardId": id }));
    }
}

#[tauri::command(root = "crate")]
pub async fn list_boards(state: State<'_, AppState>, project_id: Option<String>) -> AppResult<Vec<Board>> {
    list(&state.db, project_id.as_deref()).await
}

#[tauri::command(root = "crate")]
pub async fn get_board(state: State<'_, AppState>, board_id: String, since: Option<i64>, of: Option<u64>, pictures: Option<String>) -> AppResult<BoardRead> {
    read(&state.db, &board_id, since, of, false, pictures.as_deref() == Some("refs")).await // the window reads items, never strokes
}

#[tauri::command(root = "crate")]
pub async fn create_board(
    app: AppHandle,
    state: State<'_, AppState>,
    title: String,
    project_id: Option<String>,
) -> AppResult<Board> {
    let b = create(&state.db, &json!({ "title": title, "projectId": project_id })).await?;
    announce(&app, &b.id, false, None);
    Ok(b)
}

#[tauri::command(root = "crate")]
pub async fn update_board(
    app: AppHandle,
    state: State<'_, AppState>,
    board_id: String,
    title: Option<String>,
    items: Option<Value>,
    items_delta: Option<Value>,
    items_of: Option<u64>,
    paper: Option<String>,
    paper_color: Option<String>,
    touch: Option<String>,
    pressure: Option<String>,
    unit: Option<String>,
    scale: Option<f64>,
    pages: Option<Value>,
    base_rev: Option<i64>,
    knows: Option<Value>,
    source: Option<String>,
) -> AppResult<Board> {
    // The same keys the HTTP route takes, so the browser mapping sends one body for both.
    let patch = json!({ "title": title, "items": items, "itemsDelta": items_delta, "itemsOf": items_of, "paper": paper, "paperColor": paper_color, "touch": touch, "pressure": pressure, "unit": unit, "scale": scale, "pages": pages, "baseRev": base_rev, "knows": knows });
    let patch = Value::Object(patch.as_object().unwrap().iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect());
    let b = update(&state.db, &board_id, &patch).await?;
    announce(&app, &b.id, false, source.as_deref());
    Ok(b)
}

/// `update_board` with its arguments as one JSON body, written out by the window beforehand (src/lib/tauri.ts
/// updateBoardWritten): a save of many changed items, which the window would otherwise write out again in one go.
#[tauri::command(root = "crate")]
pub async fn update_board_json(app: AppHandle, state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> AppResult<Board> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err(AppError::Invalid("send the save as JSON bytes".into())) };
    let mut body: Value = serde_json::from_slice(bytes).or_else(|e| std::str::from_utf8(bytes).map_err(|_| e).and_then(|t| serde_json::from_str(&mend(t)))).map_err(|e| AppError::Invalid(format!("the save is not JSON: {e}")))?;
    let o = body.as_object_mut().ok_or_else(|| AppError::Invalid("the save is a JSON object".into()))?;
    let id = o.remove("boardId").and_then(|v| v.as_str().map(str::to_string)).ok_or_else(|| AppError::Invalid("the save names its boardId".into()))?;
    let source = o.remove("source").and_then(|v| v.as_str().map(str::to_string));
    let b = update(&state.db, &id, &body).await?;
    announce(&app, &b.id, false, source.as_deref());
    Ok(b)
}

/// A picture beside a board, by its fingerprint (an item's `src` is `blob:<hash>` when the board is read with `pictures=refs`).
#[tauri::command(root = "crate")]
pub async fn get_board_picture(state: State<'_, AppState>, hash: String) -> AppResult<Value> {
    picture(&state.db, &hash).await
}

/// Put a picture beside a board before an item refers to it: `{hash, src: "blob:<hash>"}`.
#[tauri::command(root = "crate")]
pub async fn put_board_picture(state: State<'_, AppState>, board_id: String, src: String) -> AppResult<Value> {
    put_picture(&state.db, &board_id, &src).await
}

#[tauri::command(root = "crate")]
pub async fn list_board_versions(state: State<'_, AppState>, board_id: String) -> AppResult<Vec<Value>> {
    list_versions(&state.db, &board_id).await
}

#[tauri::command(root = "crate")]
pub async fn save_board_version(state: State<'_, AppState>, board_id: String, label: Option<String>) -> AppResult<Value> {
    save_version(&state.db, &board_id, label.as_deref().unwrap_or("")).await
}

#[tauri::command(root = "crate")]
pub async fn restore_board_version(app: AppHandle, state: State<'_, AppState>, board_id: String, version_id: String) -> AppResult<Board> {
    let b = restore_version(&state.db, &board_id, &version_id).await?;
    announce(&app, &board_id, false, None);
    Ok(b)
}

#[tauri::command(root = "crate")]
pub async fn copy_joined_board(app: AppHandle, state: State<'_, AppState>, board_id: String) -> AppResult<Board> {
    let b = copy_joined(&state.db, &board_id).await?;
    announce(&app, &b.id, false, None);
    Ok(b)
}

#[tauri::command(root = "crate")]
pub async fn copy_board_version(app: AppHandle, state: State<'_, AppState>, board_id: String, version_id: String, title: Option<String>) -> AppResult<Board> {
    let b = copy_version(&state.db, &board_id, &version_id, title.as_deref()).await?;
    announce(&app, &b.id, false, None);
    Ok(b)
}

#[tauri::command(root = "crate")]
pub async fn get_board_audio(state: State<'_, AppState>, board_id: String) -> AppResult<Value> {
    get_audio(&state.db, &board_id).await
}

#[tauri::command(root = "crate")]
pub async fn set_board_audio(app: AppHandle, state: State<'_, AppState>, board_id: String, src: String, ms: i64, events: Option<Value>, source: Option<String>) -> AppResult<Board> {
    let b = set_audio(&state.db, &board_id, &json!({ "src": src, "ms": ms, "events": events })).await?;
    announce(&app, &board_id, false, source.as_deref());
    Ok(b)
}

#[tauri::command(root = "crate")]
pub async fn delete_board_audio(app: AppHandle, state: State<'_, AppState>, board_id: String) -> AppResult<Board> {
    let b = delete_audio(&state.db, &board_id).await?;
    announce(&app, &board_id, false, None);
    Ok(b)
}

/// `page` is 1-based (0 or none: the first); it has to exist.
async fn page_in(db: &SqlitePool, id: &str, page: usize) -> AppResult<usize> {
    let n = crate::tools::boards::page_ids(&get(db, id).await?.pages).len().max(1);
    if page > n {
        return Err(AppError::Invalid(format!("page {page}: the board has {n}")));
    }
    Ok(page.saturating_sub(1))
}

/// Drop a Mermaid flowchart onto a board as boxes and arrows: `{board, added, notCarriedOver}`.
pub async fn flowchart(db: &SqlitePool, id: &str, mermaid: &str, page: usize) -> AppResult<Value> {
    let g = crate::tools::boards::parse_mermaid(mermaid).map_err(AppError::Invalid)?;
    if g.nodes.is_empty() {
        return Err(AppError::Invalid("the flowchart has no nodes".into()));
    }
    let (b, added) = crate::tools::boards::add_graph(db, id, &g, &[], page_in(db, id, page).await?).await?;
    Ok(json!({ "board": b, "added": added, "notCarriedOver": g.dropped }))
}

/// Lay out what hangs off item `root` (an id, or an item's number) as a tree: `{board, moved}`.
/// `direction` is `down` (default) or `right`. An item with no id yet is given one.
pub async fn layout_tree(db: &SqlitePool, id: &str, root: &str, direction: &str) -> AppResult<Value> {
    use crate::tools::boards::{new_id, tree_layout};
    if !["down", "right"].contains(&direction) { return Err(AppError::Invalid("direction is down or right".into())); }
    let mut moved = 0;
    let b = edit(db, id, |_, items| {
        let at = items.iter().position(|i| i["id"].as_str() == Some(root))
            .or_else(|| root.trim_start_matches('#').parse::<usize>().ok().filter(|n| *n < items.len()))
            .ok_or_else(|| AppError::Invalid(format!("no item {root} on this board; give an item's id or its number from board_read")))?;
        if items[at]["id"].as_str().is_none() {
            items[at]["id"] = json!(new_id());
        }
        moved = tree_layout(items, at, direction == "right");
        Ok(true)
    }).await?;
    Ok(json!({ "board": b, "moved": moved }))
}

const PAGE_W: f64 = 800.0;
const PAGE_GAP: f64 = 40.0;
const PER_ROW: usize = 3;
const MAX_PDF_BYTES: u64 = 80 * 1024 * 1024;

/// Page pictures `(data URL, width, height)` as image items, `PAGE_W` wide, three to a row, below what is on the board.
pub fn page_items(existing: &[Value], pages: &[(String, f64, f64)]) -> Vec<Value> {
    let (ox, oy) = crate::tools::boards::extent(existing).map_or((40.0, 40.0), |e| (e[0], e[3] + 80.0));
    let (mut x, mut y, mut row_h) = (ox, oy, 0.0f64);
    let mut out = vec![];
    for (i, (src, w, h)) in pages.iter().enumerate() {
        if i > 0 && i % PER_ROW == 0 {
            x = ox;
            y += row_h + PAGE_GAP;
            row_h = 0.0;
        }
        let ph = (PAGE_W * if *w > 0.0 { h / w } else { 1.4 }).round();
        out.push(json!({ "t": "image", "x": x, "y": y, "w": PAGE_W, "h": ph, "src": src }));
        row_h = row_h.max(ph);
        x += PAGE_W + PAGE_GAP;
    }
    out
}

fn pdf_path(path: &str) -> AppResult<()> {
    if !std::path::Path::new(path).is_absolute() || !path.to_lowercase().ends_with(".pdf") {
        return Err(AppError::Invalid(format!("path must be a PDF's absolute path, not `{path}`")));
    }
    Ok(())
}

/// The pages of the PDF at `path` (number, picture, size) below what the board holds by now: drawing them took a while,
/// so `page` is the page's id (none: the first), wherever it is by now.
async fn put_pages(db: &SqlitePool, id: &str, path: &str, page: Option<&str>, got: &[(u32, (String, f64, f64))]) -> AppResult<Option<Board>> {
    edit(db, id, |board, all| {
        let ids = crate::tools::boards::page_ids(&board.pages);
        let page = page.map_or(Some(0), |p| ids.iter().position(|i| i == p)).ok_or_else(|| AppError::Invalid("The page was taken off the board before the PDF was ready. Add it again on another page.".into()))?;
        let here: Vec<Value> = all.iter().filter(|i| crate::tools::boards::page_of(i, &ids) == page).cloned().collect();
        let mut placed = page_items(&here, &got.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());
        for (it, (n, _)) in placed.iter_mut().zip(got) {
            it["pdf"] = json!(path); // so the window can draw the page sharper when zoomed
            it["pn"] = json!(n);
        }
        crate::tools::boards::tag_page(&mut placed, &ids, page);
        all.extend(placed);
        Ok(true)
    }).await
}

/// Put pages of a PDF on a board as pictures to write over. `pages` is a spec like "3" or "1-4,9" (default "1").
/// `{board, placed, pageCount, truncated}`. The window rasterizes them (see `pdf_bridge`), so one has to be open.
pub async fn place_pdf(app: &AppHandle, db: &SqlitePool, id: &str, path: &str, pages: &str, page: usize) -> AppResult<Value> {
    pdf_path(path)?;
    let page = page_in(db, id, page).await?;
    let page = crate::tools::boards::page_ids(&get(db, id).await?.pages).get(page).cloned();
    let p = std::path::Path::new(path);
    let len = tokio::fs::metadata(p).await.map_err(|e| AppError::Invalid(format!("cannot read {path}: {e}")))?.len();
    if len > MAX_PDF_BYTES {
        return Err(AppError::Invalid(format!("{path} is {} MB; at most {} MB", len >> 20, MAX_PDF_BYTES >> 20)));
    }
    super::layout::window_takes_it(app)?;
    let bytes = tokio::fs::read(p).await.map_err(|e| AppError::Invalid(format!("cannot read {path}: {e}")))?;
    let spec = if pages.trim().is_empty() { "1" } else { pages };
    let r = crate::pdf_bridge::read_pdf(app, path, spec, crate::pdf_bridge::PdfReadMode::Images, &bytes)
        .await
        .map_err(AppError::Invalid)?;
    let got: Vec<(u32, (String, f64, f64))> = r.pages.iter().filter_map(|pg| Some((pg.page, (pg.image.clone()?, pg.width.unwrap_or(0.0), pg.height.unwrap_or(0.0))))).collect();
    if got.is_empty() {
        return Err(AppError::Invalid(format!("no pages matched `{spec}`; the document has {} pages", r.page_count)));
    }
    let b = put_pages(db, id, path, page.as_deref(), &got).await?;
    Ok(json!({ "board": b, "placed": got.iter().map(|(n, _)| n).collect::<Vec<_>>(), "pageCount": r.page_count, "truncated": r.truncated }))
}

/// A Workings `.dpo` (or `.board`) file as a new board: `{board, imported, dropped: {type: count}}`.
pub async fn import_dpo(db: &SqlitePool, path: &str, project_id: Option<&str>) -> AppResult<Value> {
    if !std::path::Path::new(path).is_absolute() {
        return Err(AppError::Invalid(format!("path must be a file's absolute path, not `{path}`")));
    }
    let mut r = super::dpo_import::read_file(std::path::Path::new(path))?;
    let imported = r.items.len();
    // The board says what was left out, in a note above the drawing, so nobody has to remember it.
    if !r.dropped.is_empty() {
        let list = r.dropped.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ");
        let (x, y) = crate::tools::boards::extent(&r.items).map_or((40.0, 40.0), |e| (e[0], e[1] - 150.0));
        r.items.push(json!({ "t": "note", "x": x, "y": y, "w": 320, "h": 120, "s": format!("Imported from Workings. Left out: {list}."), "bg": "#fecaca" }));
    }
    let (unit, scale) = r.units.clone().map_or((None, None), |(u, k)| (Some(u), Some(k)));
    let b = create(db, &json!({ "title": r.title, "projectId": project_id, "items": r.items, "paper": r.paper, "unit": unit, "scale": scale })).await?;
    Ok(json!({ "board": b, "imported": imported, "dropped": r.dropped }))
}

#[tauri::command(root = "crate")]
pub async fn import_dpo_board(app: AppHandle, state: State<'_, AppState>, path: String, project_id: Option<String>) -> AppResult<Value> {
    let out = import_dpo(&state.db, &path, project_id.as_deref()).await?;
    announce(&app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok(out)
}

#[tauri::command(root = "crate")]
pub async fn add_pdf_pages(app: AppHandle, state: State<'_, AppState>, board_id: String, path: String, pages: Option<String>, page: Option<usize>) -> AppResult<Value> {
    let out = place_pdf(&app, &state.db, &board_id, &path, pages.as_deref().unwrap_or("1"), page.unwrap_or(0)).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

#[tauri::command(root = "crate")]
pub async fn add_flowchart(app: AppHandle, state: State<'_, AppState>, board_id: String, mermaid: String, page: Option<usize>) -> AppResult<Value> {
    let out = flowchart(&state.db, &board_id, &mermaid, page.unwrap_or(0)).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

/// The units calculator: `text` is a worksheet, a sum a line; answers `{lines: [{src, out, err?}]}`.
#[tauri::command(root = "crate")]
pub async fn calc_text(text: String) -> AppResult<Value> {
    Ok(json!({ "lines": crate::calc::lines(&text) }))
}

#[tauri::command(root = "crate")]
pub async fn layout_board_tree(app: AppHandle, state: State<'_, AppState>, board_id: String, root: String, direction: Option<String>) -> AppResult<Value> {
    let out = layout_tree(&state.db, &board_id, &root, direction.as_deref().unwrap_or("down")).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

/// A chat card's size when none is given: wide enough on screen at 100% to show the end of the conversation.
const CARD: (f64, f64) = (440.0, 320.0);

/// Puts chat `chat` on the board as a card (`{t: "chat", chat, x, y, w, h}`, the chat's words never stored): at `x`, `y` when
/// given, else in the next free place of a grid of cards (four across) beside what is on the page. Answers {board, item}.
pub async fn add_card(db: &SqlitePool, id: &str, chat: &str, at: &Value) -> AppResult<Value> {
    if sqlx::query_scalar::<_, i64>("SELECT 1 FROM chats WHERE id = ?1").bind(chat).fetch_optional(db).await?.is_none() {
        return Err(AppError::NotFound(format!("chat {chat}")));
    }
    add_box(db, id, json!({ "t": "chat", "chat": chat }), at, CARD).await
}

/// The kinds of widget the window draws (The Grid, step 7), and each one's size when none is given (src/lib/gridCards.ts):
/// one width and two heights, two low ones and the gap between them as high as a list, so they line up however they are put.
pub const WIDGETS: &[(&str, (f64, f64))] = &[("chats", (380.0, 460.0)), ("needs", (380.0, 460.0)), ("spend", (380.0, 218.0)), ("goal", (380.0, 218.0)), ("goals-week", (380.0, 218.0))];

/// A widget's filter as stored: only the keys the window reads, each a short string; `state` one of needs, working, done.
/// Err says what is wrong. `goal` is the goal a "goal" widget shows (it must exist).
pub fn widget_filter(kind: &str, f: &Value) -> Result<Value, String> {
    if !WIDGETS.iter().any(|(k, _)| *k == kind) { return Err(format!("a widget's kind is one of {}", WIDGETS.iter().map(|(k, _)| *k).collect::<Vec<_>>().join(", "))); }
    if !f.is_null() && !f.is_object() { return Err("a widget's filter is an object".into()); }
    let mut out = serde_json::Map::new();
    for k in ["zone", "project", "state", "q", "goal"] {
        match &f[k] {
            Value::Null => {}
            Value::String(v) if v.is_empty() => {}
            Value::String(v) if v.chars().count() <= 200 => { out.insert(k.into(), json!(v)); }
            _ => return Err(format!("filter.{k} is a short text")),
        }
    }
    if let Some(st) = out.get("state").and_then(Value::as_str) { if !matches!(st, "needs" | "working" | "done") { return Err("filter.state is needs, working or done".into()); } }
    if kind == "goal" && !out.contains_key("goal") { return Err("a goal widget needs filter.goal, the goal's id".into()); }
    Ok(Value::Object(out))
}

/// Puts a widget on the board (`{t: "widget", kind, filter?, x, y, w, h}`): where `at` says, else in the next free place
/// among the cards, as a chat card goes. Only its kind and filter are stored; the window fills it in. Answers {board, item}.
pub async fn add_widget(db: &SqlitePool, id: &str, kind: &str, filter: &Value, at: &Value) -> AppResult<Value> {
    let f = widget_filter(kind, filter).map_err(AppError::Invalid)?;
    if let Some(g) = f["goal"].as_str() {
        if sqlx::query_scalar::<_, i64>("SELECT 1 FROM goals WHERE id = ?1").bind(g).fetch_optional(db).await?.is_none() { return Err(AppError::NotFound(format!("goal {g}"))); }
    }
    let size = WIDGETS.iter().find(|(k, _)| *k == kind).map_or(CARD, |(_, s)| *s);
    let mut item = json!({ "t": "widget", "kind": kind });
    if f.as_object().is_some_and(|o| !o.is_empty()) { item["filter"] = f; }
    add_box(db, id, item, at, size).await
}

/// The workspace sections a window card can show (src/lib/tabLayout.ts `Section`): each is about one chat, named in `chat`.
pub const WINDOW_SECTIONS: &[&str] = &["browser", "terminals", "files", "plan", "context", "research", "review", "study", "chat"];
/// A window card's size when none is given (src/lib/gridCards.ts WINDOW_SIZE).
const WINDOW: (f64, f64) = (560.0, 420.0);

/// Whether tab `tab` (a tab id, as GET /api/layout names them) can sit on a board as a window, and the chat it needs: a
/// workspace section (`@ws:terminals`, `@ws:browser`, `@ws:files`, …) is about the chat in `chat`; a goal (`goal:<id>`), the
/// goals list (`goal:all`), the Automations list (`@settings:automations`), Everything, a chat's plan, a study tab or a file
/// (its absolute path) stand alone. A board (no board in a board), the new-chat screen, the sidebar and Settings can't.
/// Err says why. A chat's tab is a chat card, not a window: add_window makes one.
pub fn window_tab(tab: &str, chat: &str) -> Result<(), String> {
    if tab.is_empty() || tab.chars().count() > 1000 { return Err("a window's tab is a tab id, as GET /api/layout names them".into()); }
    if let Some(s) = tab.strip_prefix("@ws:") {
        if !WINDOW_SECTIONS.contains(&s) { return Err(format!("a workspace window is one of {}", WINDOW_SECTIONS.iter().map(|s| format!("@ws:{s}")).collect::<Vec<_>>().join(", "))); }
        return if chat.is_empty() { Err(format!("{tab} shows one chat's {s}: give the chat's id in `chat`")) } else { Ok(()) };
    }
    if tab.starts_with("board:") { return Err("a board can't sit on a board as a window".into()); }
    if tab == "@settings:automations" || tab == "@everything" || (tab.starts_with("goal:") && tab.len() > 5) || (tab.starts_with("plan:") && tab.len() > 5) || tab.starts_with("study:") { return Ok(()); }
    if tab.starts_with('@') || tab.starts_with("chat:") { return Err(format!("{tab} can't sit on a board as a window")); }
    let b = tab.as_bytes();
    let absolute = tab.starts_with('/') || tab.starts_with("\\\\") || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'));
    if absolute { Ok(()) } else { Err(format!("{tab} is not a tab: a file's tab is its absolute path")) }
}

/// Refuses a window whose tab, or what it is about, isn't there.
pub async fn window_there(db: &SqlitePool, tab: &str, chat: &str) -> AppResult<()> {
    let of = match tab.strip_prefix("chat:") {
        Some(c) => c,
        None => { window_tab(tab, chat).map_err(AppError::Invalid)?; if tab.starts_with("@ws:") { chat } else { tab.strip_prefix("plan:").unwrap_or("") } }
    };
    if !of.is_empty() && sqlx::query_scalar::<_, i64>("SELECT 1 FROM chats WHERE id = ?1").bind(of).fetch_optional(db).await?.is_none() { return Err(AppError::NotFound(format!("chat {of}"))); }
    if let Some(g) = tab.strip_prefix("goal:").filter(|g| *g != "all") {
        if sqlx::query_scalar::<_, i64>("SELECT 1 FROM goals WHERE id = ?1").bind(g).fetch_optional(db).await?.is_none() { return Err(AppError::NotFound(format!("goal {g}"))); }
    }
    Ok(())
}

/// Puts tab `tab` on the board as a window card (`{t: "window", tab, chat?, x, y, w, h}`, The Grid step 7): where `at` says,
/// else in the next free place among the cards. Only the tab (and the chat a workspace section is about) is stored; the
/// window shows it. A chat's tab (`chat:<id>`) goes on as a chat card. Answers {board, item}.
pub async fn add_window(db: &SqlitePool, id: &str, tab: &str, chat: &str, at: &Value) -> AppResult<Value> {
    if let Some(c) = tab.strip_prefix("chat:") { return add_card(db, id, c, at).await; }
    window_there(db, tab, chat).await?;
    let mut item = json!({ "t": "window", "tab": tab });
    if tab.starts_with("@ws:") { item["chat"] = json!(chat); }
    add_box(db, id, item, at, WINDOW).await
}

/// Puts `item` (a chat card, a widget, a window or a notebook, without its place) on the board at `at`'s x, y, w, h, else in the next free place
/// of a grid of cards (four across) beside what is on the page.
pub async fn add_box(db: &SqlitePool, id: &str, item: Value, at: &Value, size_of: (f64, f64)) -> AppResult<Value> {
    let size = |k: &str, d: f64| at[k].as_f64().filter(|v| v.is_finite() && *v >= 40.0 && *v <= 10_000.0).unwrap_or(d);
    let (w, h) = (size("w", size_of.0), size("h", size_of.1));
    let boxed = |i: &Value| ["chat", "widget", "window", "notebook"].iter().any(|t| i["t"] == *t);
    for _ in 0..6 {
        let b = get(db, id).await?;
        let ids = crate::tools::boards::page_ids(&b.pages);
        let page = at["page"].as_u64().map_or(0, |p| p.saturating_sub(1) as usize).min(ids.len().saturating_sub(1));
        let mut all: Vec<Value> = b.items.clone().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let here: Vec<&Value> = all.iter().filter(|i| crate::tools::boards::page_of(i, &ids) == page).collect();
        let (x, y) = match (at["x"].as_f64().filter(|v| v.is_finite()), at["y"].as_f64().filter(|v| v.is_finite())) {
            (Some(x), Some(y)) => (x, y),
            _ => {
                let cards: Vec<[f64; 4]> = here.iter().filter(|i| boxed(i)).map(|i| { let n = |k: &str| i[k].as_f64().unwrap_or(0.0); [n("x"), n("y"), n("x") + n("w"), n("y") + n("h")] }).collect();
                let rest: Vec<Value> = here.iter().filter(|i| !boxed(i)).map(|i| (*i).clone()).collect();
                // The grid starts at the first card, else below the drawing.
                let (x0, y0) = cards.first().map(|c| (c[0], c[1])).or_else(|| crate::tools::boards::extent(&rest).map(|e| (e[0], e[3] + 60.0))).unwrap_or((40.0, 40.0));
                let free = |x: f64, y: f64| !cards.iter().any(|c| x < c[2] && x + w > c[0] && y < c[3] && y + h > c[1]);
                (0..400).map(|n| (x0 + (n % 4) as f64 * (w + 40.0), y0 + (n / 4) as f64 * (h + 40.0))).find(|(x, y)| free(*x, *y)).unwrap_or((x0, y0))
            }
        };
        let mut item = item.clone();
        for (k, v) in [("x", x), ("y", y), ("w", w), ("h", h)] { item[k] = json!(v); }
        crate::tools::boards::tag_page(std::slice::from_mut(&mut item), &ids, page);
        all.push(item.clone());
        match update(db, id, &json!({ "items": all, "baseRev": b.updated_at, "knows": GRID_KINDS })).await {
            Err(AppError::Conflict(_)) => continue,
            r => return Ok(json!({ "board": r?, "item": item })),
        }
    }
    Err(AppError::Conflict(STALE.into()))
}


/// How big a picture an agent made goes on a board, beside its chat's card (board units, the long side).
const AGENT_PICTURE_W: f64 = 420.0;

/// Where a `w` x `h` picture goes beside chat card `card` (`[x0, y0, x1, y1]`): the first free place in rows under the card,
/// three across from its left edge, clear of every other item on its page (`taken`), so nothing is covered or moved.
pub fn picture_spot(card: [f64; 4], w: f64, h: f64, taken: &[[f64; 4]]) -> (f64, f64) {
    const GAP: f64 = 24.0;
    let free = |x: f64, y: f64| !taken.iter().any(|r| x < r[2] + GAP / 2.0 && x + w > r[0] - GAP / 2.0 && y < r[3] + GAP / 2.0 && y + h > r[1] - GAP / 2.0);
    let (x0, y0) = (card[0], card[3] + GAP);
    // Rows a tenth of the picture apart, so one that fits between others is found; 400 rows down at most.
    (0..400 * 3).map(|n| (x0 + (n % 3) as f64 * (w + GAP), y0 + (n / 3) as f64 * (h / 10.0).max(20.0))).find(|(x, y)| free(*x, *y)).unwrap_or((x0, y0))
}

/// A picture an agent made in chat `chat` (a data URL: a browser look, a screenshot it took or read) goes on each of the
/// owner's boards that shows that chat as a card, beside the card (The Grid, step 5). It is an ordinary picture there, to
/// draw on, move or delete, marked `from` the chat: guests, public links, joined apps and pictures of the board get a
/// private box in its place (remote/share.rs `is_card`). The same picture twice beside one card goes once. Answers the boards it went on.
pub async fn agent_picture(db: &SqlitePool, chat: &str, data_url: &str) -> AppResult<Vec<String>> {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let Some((_, b64)) = data_url.split_once(',').filter(|(h, _)| h.starts_with("data:image/") && h.ends_with(";base64")) else { return Ok(vec![]) };
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| AppError::Invalid(format!("picture: {e}")))?;
    let (iw, ih) = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok()).unwrap_or((4, 3));
    let (w, h) = (AGENT_PICTURE_W, (AGENT_PICTURE_W * ih.max(1) as f64 / iw.max(1) as f64).clamp(60.0, 1200.0));
    let blob = format!("{REF}{:x}", Sha256::digest(data_url.as_bytes()));
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM boards WHERE instr(items, ?1) > 0 AND id NOT IN (SELECT board_id FROM joined_boards)")
        .bind(format!("\"{chat}\"")).fetch_all(db).await?;
    let mut went = vec![];
    'boards: for id in ids {
        for _ in 0..6 {
            let b = get(db, &id).await?;
            let pages = crate::tools::boards::page_ids(&b.pages);
            let mut all: Vec<Value> = b.items.clone().and_then(|v| v.as_array().cloned()).unwrap_or_default();
            let cards: Vec<Value> = all.iter().filter(|i| i["t"] == "chat" && i["chat"] == chat).cloned().collect();
            if cards.is_empty() { continue 'boards; }
            let mut added = 0;
            for c in &cards {
                let Some(r) = crate::tools::boards::rect_of(c) else { continue };
                let page = crate::tools::boards::page_of(c, &pages);
                let here = |i: &Value| crate::tools::boards::page_of(i, &pages) == page;
                // Already beside this card (an agent that looks twice at the same page): not again.
                if all.iter().any(|i| here(i) && i["t"] == "image" && i["from"] == chat && (i["src"] == data_url || i["src"] == blob.as_str())) { continue; }
                let taken: Vec<[f64; 4]> = all.iter().filter(|i| here(i) && i["t"] != "stroke").filter_map(crate::tools::boards::rect_of).collect();
                let (x, y) = picture_spot(r, w, h, &taken);
                let mut item = json!({ "t": "image", "src": data_url, "x": x, "y": y, "w": w, "h": h, "from": chat });
                crate::tools::boards::tag_page(std::slice::from_mut(&mut item), &pages, page);
                all.push(item);
                added += 1;
            }
            if added == 0 { continue 'boards; }
            match update(db, &id, &json!({ "items": all, "baseRev": b.updated_at, "knows": ["chat", "goal"] })).await {
                Err(AppError::Conflict(_)) => continue,
                Err(e) => { tracing::warn!("agent picture on board {id}: {e}"); continue 'boards; }
                Ok(_) => { went.push(id); continue 'boards; }
            }
        }
    }
    Ok(went)
}

/// What waits for the owner's yes on board `id` (The Grid, step 5: review cards), by the chat or goal it belongs to: each
/// chat card's tool approvals (`approvals`, the gate's live list), its agent's questions and its changes staged for review;
/// each goal frame's open review cards, and the same for its lead's and sub-agents' chats. A locked chat says only that it
/// is locked. Each entry names the route that answers it; those routes are the user's, refused to agents (app_control).
pub async fn reviews(db: &SqlitePool, id: &str, approvals: &[crate::commands::messages::PendingApprovalView]) -> AppResult<Value> {
    let b = get(db, id).await?;
    let items: Vec<Value> = b.items.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let mut chats: Vec<(String, Option<String>)> = vec![]; // (chat, the goal frame it is in)
    let mut goals = vec![];
    for it in &items {
        if it["t"] == "chat" { if let Some(c) = it["chat"].as_str().filter(|c| !c.is_empty()) { chats.push((c.into(), None)); } }
        if it["t"] == "goal" {
            let Some(g) = it["goal"].as_str() else { continue };
            let lead: Option<String> = sqlx::query_scalar("SELECT lead_chat_id FROM goals WHERE id = ?1").bind(g).fetch_optional(db).await?.flatten();
            let subs: Vec<String> = sqlx::query_scalar("SELECT chat_id FROM goal_items WHERE goal_id = ?1 AND chat_id IS NOT NULL ORDER BY position").bind(g).fetch_all(db).await?;
            chats.extend(lead.into_iter().chain(subs).map(|c| (c, Some(g.to_string()))));
            let shut = crate::chat_lock::results::ensure_goal_open(db, g).await.is_err(); // or gone
            let open: Vec<Value> = if shut { vec![] } else { crate::goals::cards(db, g).await? }.into_iter().filter(|c| c.answered_at.is_none() && (c.kind == "item" || c.kind == "question"))
                .map(|c| json!({ "id": c.id, "kind": c.kind, "item": c.item_id, "title": c.title, "body": c.body, "question": c.question, "answer": format!("POST /api/goal-cards/{} {{rating?, ticked?, comment?}}", c.id) })).collect();
            if !open.is_empty() { goals.push(json!({ "goal": g, "cards": open })); }
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for (chat, goal) in chats {
        if !seen.insert(chat.clone()) { continue; }
        let asks: Vec<Value> = crate::questions::pending(Some(&chat)).into_iter().map(|q| json!({ "id": q.id, "questions": q.questions, "answer": format!("POST /api/questions/{}/answer {{answers}}", q.id) })).collect();
        let tools: Vec<&crate::commands::messages::PendingApprovalView> = approvals.iter().filter(|a| a.chat_id == chat).collect();
        let staged = crate::review::list(db, &chat).await.unwrap_or_default();
        if asks.is_empty() && tools.is_empty() && staged.is_empty() { continue; }
        if crate::chat_lock::ensure_open(db, &chat).await.is_err() { out.push(json!({ "chat": chat, "goal": goal, "locked": true })); continue; }
        out.push(json!({
            "chat": chat, "goal": goal,
            "approvals": tools.iter().map(|a| json!({ "zoneId": a.zone_id, "tool": a.tool, "arguments": a.arguments, "answer": format!("POST /api/chats/{chat}/approval {{approved, zoneId?}}") })).collect::<Vec<_>>(),
            "questions": asks,
            "changes": staged.iter().map(|e| json!({ "id": e.id, "path": e.display_path, "answer": format!("POST /api/staged-edits/{}/apply or DELETE /api/staged-edits/{}", e.id, e.id) })).collect::<Vec<_>>(),
        }));
    }
    Ok(json!({ "chats": out, "goals": goals }))
}

/// A goal frame's size when none is given, for `n` sub-agents: the lead on the left, then two cards (one above the goal's
/// line, one below) for each column. Mirrors src/lib/gridCards.ts goalSize (which takes at least 4).
pub fn goal_size(n: usize) -> (f64, f64) {
    let cols = n.div_ceil(2).max(1) as f64;
    ((420.0 + cols * 340.0 + 120.0).min(6000.0), 900.0)
}

/// Puts goal `goal` on the board as a frame of its lead and sub-agents (`{t: "goal", goal, x, y, w, h}`; the window lays
/// out the cards inside it from the goal, nothing of it is stored on the board): at `x`, `y` when given, else below what is
/// on the page. Answers {board, item}.
pub async fn add_goal(db: &SqlitePool, id: &str, goal: &str, at: &Value) -> AppResult<Value> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM goal_items WHERE goal_id = ?1").bind(goal).fetch_one(db).await?;
    if sqlx::query_scalar::<_, i64>("SELECT 1 FROM goals WHERE id = ?1").bind(goal).fetch_optional(db).await?.is_none() {
        return Err(AppError::NotFound(format!("goal {goal}")));
    }
    add_frame(db, id, json!({ "t": "goal", "goal": goal }), goal_size(n.max(4) as usize), at).await
}

/// An automation frame's size when none is given: as many steps across as its longest path, as many down as run side by side.
/// Mirrors src/components/Board/flow/model.ts (NODE, HEAD, needs), which fits the frame again once it is shown.
pub fn auto_size(own_run: bool, steps: &[Value]) -> (f64, f64) {
    let mut depth = vec![0, usize::from(own_run)]; // what sets it off, step 1, …
    for i in 0..steps.len() {
        depth.push(1 + crate::triggers::flow::after(steps, i + 2).iter().filter_map(|l| depth.get(l.step)).max().copied().unwrap_or(0));
    }
    let deepest = *depth.iter().max().unwrap_or(&0);
    let across = (deepest + 1) as f64;
    let down = (1..=deepest).map(|d| depth.iter().filter(|x| **x == d).count()).max().unwrap_or(1) as f64;
    ((24.0 + across * 260.0 + (across - 1.0) * 62.0).max(560.0) + 40.0, 128.0 + down * 112.0 + (down - 1.0) * 30.0)
}

/// Puts automation `trigger` on the board as a frame of its nodes (`{t: "auto", trigger, x, y, w, h}`, The Grid step 8): the
/// window lays the nodes out from the automation, which stays the one source of what it does; the frame keeps only the
/// trigger's id and, once a node is moved, its place (`np`). Answers {board, item}.
pub async fn add_auto(db: &SqlitePool, id: &str, trigger: &str, at: &Value) -> AppResult<Value> {
    let Some(t) = crate::triggers::get_row(db, trigger).await? else { return Err(AppError::NotFound(format!("automation {trigger}"))) };
    let own_run = !t.prompt.trim().is_empty();
    add_frame(db, id, json!({ "t": "auto", "trigger": trigger }), auto_size(own_run, &t.steps()), at).await
}

/// "Show on a board" from the Automations list: automation `trigger` onto board `board`, or ("new" or none) a new board
/// named after it. Answers {board, item}, and whether a board was made.
pub async fn show_auto(db: &SqlitePool, trigger: &str, board: Option<&str>, at: &Value) -> AppResult<(Value, bool)> {
    let Some(t) = crate::triggers::get_row(db, trigger).await? else { return Err(AppError::NotFound(format!("automation {trigger}"))) };
    let (id, made) = match board.filter(|b| !b.is_empty() && *b != "new") {
        Some(b) => (b.to_string(), false),
        None => (create(db, &json!({ "title": t.name })).await?.id, true),
    };
    Ok((add_auto(db, &id, trigger, at).await?, made))
}

#[tauri::command(root = "crate")]
pub async fn add_board_auto(app: AppHandle, state: State<'_, AppState>, trigger_id: String, board_id: Option<String>, x: Option<f64>, y: Option<f64>, page: Option<u64>) -> AppResult<Value> {
    let (out, _) = show_auto(&state.db, &trigger_id, board_id.as_deref(), &json!({ "x": x, "y": y, "page": page })).await?;
    announce(&app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok(out)
}

/// Puts frame `item` (a goal or an automation, without its place) on the board: at `at`'s x, y when given, else below what
/// is on the page; `at`'s w, h, else `size`.
async fn add_frame(db: &SqlitePool, id: &str, item: Value, (dw, dh): (f64, f64), at: &Value) -> AppResult<Value> {
    let size = |k: &str, d: f64| at[k].as_f64().filter(|v| v.is_finite() && *v >= 200.0 && *v <= 20_000.0).unwrap_or(d);
    let (w, h) = (size("w", dw), size("h", dh));
    for _ in 0..6 {
        let b = get(db, id).await?;
        let ids = crate::tools::boards::page_ids(&b.pages);
        let page = at["page"].as_u64().map_or(0, |p| p.saturating_sub(1) as usize).min(ids.len().saturating_sub(1));
        let mut all: Vec<Value> = b.items.clone().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let here: Vec<Value> = all.iter().filter(|i| crate::tools::boards::page_of(i, &ids) == page).cloned().collect();
        let (x, y) = match (at["x"].as_f64().filter(|v| v.is_finite()), at["y"].as_f64().filter(|v| v.is_finite())) {
            (Some(x), Some(y)) => (x, y),
            _ => crate::tools::boards::extent(&here).map_or((40.0, 40.0), |e| (e[0], e[3] + 80.0)),
        };
        let mut item = item.clone();
        for (k, v) in [("x", x), ("y", y), ("w", w), ("h", h)] { item[k] = json!(v); }
        crate::tools::boards::tag_page(std::slice::from_mut(&mut item), &ids, page);
        all.push(item.clone());
        match update(db, id, &json!({ "items": all, "baseRev": b.updated_at, "knows": ["chat", "goal", "auto"] })).await {
            Err(AppError::Conflict(_)) => continue,
            r => return Ok(json!({ "board": r?, "item": item })),
        }
    }
    Err(AppError::Conflict(STALE.into()))
}

/// "Show on a board": goal `goal` onto board `board` ("new": a new board named after it), or with none onto the goal's own
/// results board, else a new board. Answers {board, item}, and whether a board was made.
pub async fn show_goal(db: &SqlitePool, goal: &str, board: Option<&str>, at: &Value) -> AppResult<(Value, bool)> {
    crate::chat_lock::results::ensure_goal_open(db, goal).await?;
    let mut g = crate::goals::get(db, goal).await?;
    if crate::chat_lock::results::under_lock(db, g.lead_chat_id.as_deref()).await {
        g.title = "Goal".into(); // a board's name shows to anyone, also once the chat is closed again
    }
    let (id, made) = match board.filter(|b| !b.is_empty()) {
        Some("new") => (create(db, &json!({ "title": g.title })).await?.id, true),
        Some(b) => (b.to_string(), false),
        None => match g.board_id.clone() {
            Some(b) if get(db, &b).await.is_ok() => (b, false),
            _ => (create(db, &json!({ "title": g.title })).await?.id, true),
        },
    };
    Ok((add_goal(db, &id, goal, at).await?, made))
}

#[tauri::command(root = "crate")]
pub async fn add_board_goal(app: AppHandle, state: State<'_, AppState>, goal_id: String, board_id: Option<String>, x: Option<f64>, y: Option<f64>, w: Option<f64>, h: Option<f64>, page: Option<u64>) -> AppResult<Value> {
    let (out, _) = show_goal(&state.db, &goal_id, board_id.as_deref(), &json!({ "x": x, "y": y, "w": w, "h": h, "page": page })).await?;
    announce(&app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok(out)
}

/// A frame on the board that fills itself by a rule (The Grid, step 6): `rule` "project" | "running" | "goal", `id` the
/// project or goal (its id or name). See crate::grid::fill.
#[tauri::command(root = "crate")]
pub async fn fill_board_frame(app: AppHandle, state: State<'_, AppState>, board_id: String, rule: String, id: Option<String>, x: Option<f64>, y: Option<f64>, page: Option<u64>) -> AppResult<Value> {
    let running = crate::grid::running(&app).await;
    let out = crate::grid::fill(&state.db, &running, &board_id, &json!({ "rule": rule, "id": id, "x": x, "y": y, "page": page })).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

/// The Grid: one board with a frame for what is running, each goal under way and each project (crate::grid::make).
#[tauri::command(root = "crate")]
pub async fn make_the_grid(app: AppHandle, state: State<'_, AppState>) -> AppResult<Value> {
    let running = crate::grid::running(&app).await;
    let out = crate::grid::make(&state.db, &running).await?;
    announce(&app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok(out)
}

/// The end of a chat for its cards: its last words, newest last, cut to about `chars` (most 4000), for a card to show
/// without reading the whole chat. `{locked: true}` and nothing else for a locked chat; `{gone: true}` for one deleted.
pub async fn chat_tail(db: &SqlitePool, chat: &str, chars: usize) -> AppResult<Value> {
    let found: Option<(String, i64)> = sqlx::query_as("SELECT title, updated_at FROM chats WHERE id = ?1").bind(chat).fetch_optional(db).await?;
    let Some((title, updated)) = found else { return Ok(json!({ "gone": true })) };
    if crate::chat_lock::ensure_open(db, chat).await.is_err() { return Ok(json!({ "locked": true, "title": title })) }
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT role, content FROM messages WHERE chat_id = ?1 AND role IN ('user', 'assistant') AND content <> '' ORDER BY created_at DESC LIMIT 6")
        .bind(chat).fetch_all(db).await?;
    let (mut left, mut out) = (chars.clamp(200, 4000), vec![]);
    for (role, content) in rows {
        if left == 0 { break; }
        let text = if content.starts_with('[') { crate::brain::visible_text(&content) } else { content }; // its words, not its hidden parts
        if text.trim().is_empty() { continue; }
        let n = text.chars().count();
        let kept: String = if n > left { text.chars().skip(n - left).collect() } else { text };
        left = left.saturating_sub(n);
        out.push(json!({ "role": role, "text": kept, "cut": n > kept.chars().count() }));
    }
    out.reverse();
    Ok(json!({ "title": title, "updatedAt": updated, "messages": out }))
}

#[tauri::command(root = "crate")]
pub async fn add_board_card(app: AppHandle, state: State<'_, AppState>, board_id: String, chat_id: String, tab: Option<String>, x: Option<f64>, y: Option<f64>, w: Option<f64>, h: Option<f64>, page: Option<u64>) -> AppResult<Value> {
    let at = json!({ "x": x, "y": y, "w": w, "h": h, "page": page });
    // With `tab`, a window card of that tab (`chat_id` the chat a workspace section is about, else "").
    let out = match tab.as_deref() { Some(t) => add_window(&state.db, &board_id, t, &chat_id, &at).await?, None => add_card(&state.db, &board_id, &chat_id, &at).await? };
    announce(&app, &board_id, false, None);
    Ok(out)
}

#[tauri::command(root = "crate")]
pub async fn get_chat_tail(state: State<'_, AppState>, chat_id: String, chars: Option<usize>) -> AppResult<Value> {
    chat_tail(&state.db, &chat_id, chars.unwrap_or(2000)).await
}

/// What arrows into this chat's cards hand it with its next message (src-tauri/src/handover.rs).
#[tauri::command(root = "crate")]
pub async fn get_chat_handover(state: State<'_, AppState>, chat_id: String) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    crate::handover::list(&state.db, &chat_id).await
}

/// What went with a message the window sent: each `{key, hash}` as the list gave it, so it goes again only once it changed.
#[tauri::command(root = "crate")]
pub async fn mark_chat_handover_sent(state: State<'_, AppState>, chat_id: String, items: Vec<Value>) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    crate::handover::mark(&state.db, &chat_id, &items, "sent").await
}

/// Takes one off the next message, as it is now (it comes back when it changes); answers the list.
#[tauri::command(root = "crate")]
pub async fn take_off_chat_handover(state: State<'_, AppState>, chat_id: String, key: String) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    crate::handover::take_off(&state.db, &chat_id, &key).await
}

/// The owner's Connect on an arrow into a chat card (or `on: false` to make it a line again).
#[tauri::command(root = "crate")]
pub async fn connect_board_arrow(app: AppHandle, state: State<'_, AppState>, board_id: String, item: String, on: Option<bool>) -> AppResult<Value> {
    let out = crate::handover::connect(&state.db, &board_id, &item, on.unwrap_or(true)).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

#[tauri::command(root = "crate")]
pub async fn delete_board(app: AppHandle, state: State<'_, AppState>, board_id: String) -> AppResult<()> {
    delete(&state.db, &board_id).await?;
    announce(&app, &board_id, true, None);
    Ok(())
}

/// A line is drawn every moment while `work` changes the board: what is still there when it is done, and what `work` said.
#[cfg(test)]
pub(crate) async fn drawn_during<T>(pool: &SqlitePool, id: &str, work: impl std::future::Future<Output = T>) -> (Vec<String>, T) {
    let drawing = async {
        for n in 0..40 {
            edit(pool, id, |_, items| { items.push(json!({ "t": "note", "x": 0, "y": 0, "w": 9, "h": 9, "s": format!("line {n}"), "bg": "x", "at": n })); Ok(true) }).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    };
    let (_, out) = tokio::join!(drawing, work);
    let items = get(pool, id).await.unwrap().items.unwrap();
    (items.as_array().unwrap().iter().filter_map(|i| i["s"].as_str()).filter(|s| s.starts_with("line")).map(str::to_string).collect(), out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_window_names_a_tab_that_can_sit_on_a_board() {
        let ok = |t: &str, c: &str| super::window_tab(t, c).is_ok();
        assert!(ok("@ws:terminals", "c1") && ok("@ws:browser", "c1") && ok("@ws:files", "c1"));
        assert!(!ok("@ws:terminals", ""), "a section is about one chat");
        assert!(!ok("@ws:sidebar", "c1"));
        assert!(ok("goal:g1", "") && ok("goal:all", "") && ok("@settings:automations", "") && ok("plan:c1", "") && ok("/Users/me/notes.md", "") && ok("C:\\notes.md", ""));
        for bad in ["", "board:b1", "@home", "@sidebar", "@settings", "@settings:secrets", "chat:c1", "goal:", "notes.md", "../x"] { assert!(!ok(bad, ""), "{bad}"); }
        assert!(!ok(&"/x".repeat(600), ""), "a short text");
        let had = r#"[{"t":"window","tab":"@ws:terminals","chat":"c1","x":0,"y":0,"w":560,"h":420}]"#;
        assert!(super::keep_unknown(had, "[]".into(), &serde_json::json!(["chat", "goal", "widget"])).contains("window"), "an app from before windows keeps them");
    }

    #[test]
    fn a_save_from_an_app_before_widgets_keeps_them_and_a_widget_filter_is_checked() {
        use serde_json::{json, Value};
        let had = r##"[{"t":"note","x":0,"y":0,"w":1,"h":1,"s":"a","bg":"#fff"},{"t":"chat","chat":"c1","x":0,"y":0,"w":440,"h":320},{"t":"widget","kind":"needs","x":0,"y":0,"w":380,"h":320}]"##;
        let kinds = |s: &str| serde_json::from_str::<Vec<Value>>(s).unwrap().iter().map(|i| i["t"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let sent = r#"[{"t":"chat","chat":"c1","x":0,"y":0,"w":440,"h":320}]"#.to_string();
        assert_eq!(kinds(&super::keep_unknown(had, sent.clone(), &json!(["chat", "goal"]))), ["chat", "widget"], "an app from before widgets keeps them");
        assert_eq!(kinds(&super::keep_unknown(had, sent, &json!(["chat", "goal", "widget"]))), ["chat"], "this app deletes one by leaving it out");
        let f = |k: &str, v: Value| super::widget_filter(k, &v);
        assert_eq!(f("chats", json!({ "zone": "z", "q": "", "extra": 1 })).unwrap(), json!({ "zone": "z" }), "only the keys the window reads");
        assert!(f("chats", json!({ "state": "asleep" })).is_err());
        assert!(f("chats", json!({ "q": "x".repeat(201) })).is_err());
        assert!(f("chats", json!({ "zone": 3 })).is_err());
        assert!(f("calendar", Value::Null).is_err());
        assert!(f("goal", Value::Null).is_err(), "a goal widget names its goal");
        assert_eq!(f("spend", Value::Null).unwrap(), json!({}));
    }

    /// `check_sent` then `update`, as `PATCH /api/boards/:id` does.
    async fn patch(db: &SqlitePool, id: &str, body: Value) -> AppResult<Board> {
        check_sent(db, Some(id), &body).await?;
        update(db, id, &body).await
    }
    const ODD: &str = r##"[{"t":"note","x":"a","y":0,"w":9,"h":9,"s":"","bg":"#fff"},{"t":"widget","kind":"zz","x":0,"y":0,"w":380,"h":320},{"t":"hologram","beam":[1,2]},{"t":"chat","chat":"gone","x":0,"y":0,"w":440,"h":1e12},null,{"x":1}]"##;
    async fn odd_board(db: &SqlitePool) -> (String, Vec<Value>) {
        let id = create(db, &json!({ "title": "Odd" })).await.unwrap().id;
        sqlx::query("UPDATE boards SET items = ? WHERE id = ?").bind(ODD).bind(&id).execute(db).await.unwrap();
        (id, serde_json::from_str(ODD).unwrap())
    }
    async fn held_now(db: &SqlitePool, id: &str) -> Vec<Value> {
        serde_json::from_str(&sqlx::query_scalar::<_, String>("SELECT items FROM boards WHERE id = ?").bind(id).fetch_one(db).await.unwrap()).unwrap()
    }
    fn line() -> Value { json!({ "t": "stroke", "c": "ink", "w": 2, "p": [0, 0, 0.5, 9.5, 9, 0.5] }) }

    #[tokio::test]
    async fn an_old_odd_item_on_the_board_never_stops_a_save() {
        let db = pool().await;
        let (id, odd) = odd_board(&db).await;
        let with = |more: Value| { let mut l = odd.clone(); l.push(more); l };
        patch(&db, &id, json!({ "items": with(line()) })).await.unwrap();
        assert_eq!(held_now(&db, &id).await, with(line()), "a new line saved, nothing dropped or mended");
        let rev = get(&db, &id).await.unwrap().updated_at;
        patch(&db, &id, json!({ "itemsDelta": [[0, 7], line()], "baseRev": rev })).await.unwrap();
        patch(&db, &id, json!({ "strokes": [{ "c": "ink", "w": 2, "p": [0, 0, 0.5, 9.5, 9, 0.5] }] })).await.unwrap();
        // The same item, its fields in another order and its numbers spelled another way.
        let turned: Value = serde_json::from_str(r##"{"h":1000000000000,"w":440.0,"y":0,"x":0.0,"chat":"gone","t":"chat"}"##).unwrap();
        let mut l = held_now(&db, &id).await; l[3] = turned;
        patch(&db, &id, json!({ "items": l })).await.unwrap();
        assert_eq!(held_now(&db, &id).await.len(), 7);
    }

    #[tokio::test]
    async fn an_odd_picture_is_the_same_item_inline_or_as_a_reference() {
        let db = pool().await;
        let src = format!("data:image/png;base64,{}", "A".repeat(BLOB_MIN * 2));
        let id = create(&db, &json!({ "title": "P", "items": [{ "t": "image", "x": 0, "y": 0, "w": 5, "h": 1e9, "src": src }] })).await.unwrap().id;
        assert!(held_now(&db, &id).await[0]["src"].as_str().unwrap().starts_with(REF));
        let mut items = get(&db, &id).await.unwrap().items.unwrap();
        items.as_array_mut().unwrap().push(line());
        patch(&db, &id, json!({ "items": items })).await.unwrap();
        assert_eq!(held_now(&db, &id).await.len(), 2);
    }

    #[tokio::test]
    async fn a_new_or_changed_item_that_makes_no_sense_is_refused_and_nothing_is_written() {
        let db = pool().await;
        let (id, odd) = odd_board(&db).await;
        let widget = |k: &str, v: Value| { let mut i = json!({ "t": "widget", "kind": "chats", "x": 0, "y": 0, "w": 380, "h": 320 }); i[k] = v; i };
        for (item, says) in [
            (widget("x", json!("a")), "item #6 (widget): `x` must be a number, and is \"a\""), (widget("h", json!(1e12)), "`h` is 1000000000000.0"), (widget("w", json!(0)), "more than 0"), (widget("y", Value::Null), "`y` must be a number, and is missing"),
            (widget("kind", json!("tides")), "there is no \"tides\" widget; `kind` is one of chats, needs"), (json!({ "t": "hologram", "x": 0 }), "(hologram): there is no such kind of item"), (json!({ "x": 1, "y": 2 }), "no `t`"),
            (json!({ "t": "chat", "x": 0, "y": 0, "w": 440, "h": 320 }), "`chat` must be text"), (json!({ "t": "stroke", "c": "ink", "w": 2, "p": [0, "a", 1] }), "`p` must be numbers"), (json!({ "t": "note", "x": -1e300, "y": 0, "w": 9, "h": 9, "s": "", "bg": "#fff" }), "`x` is -1e+300"),
        ] {
            let mut l = odd.clone(); l.push(item.clone());
            let e = patch(&db, &id, json!({ "items": l })).await.unwrap_err();
            assert!(matches!(&e, AppError::Invalid(m) if m.contains(says)), "{e} should say {says}");
            let rev = get(&db, &id).await.unwrap().updated_at;
            assert!(patch(&db, &id, json!({ "itemsDelta": [[0, 6], item], "baseRev": rev })).await.is_err());
            assert!(patch(&db, &id, json!({ "itemsDelta": [[0, 6], item.to_string()], "baseRev": rev })).await.is_err(), "nor written out as text");
            assert!(check_sent(&db, None, &json!({ "title": "New", "items": [item] })).await.is_err(), "nor on a new board");
        }
        let mut l = odd.clone(); l[1]["x"] = json!(40); // changed, and still odd
        assert!(patch(&db, &id, json!({ "items": l })).await.unwrap_err().to_string().contains("item #1 (widget)"));
        assert_eq!(held_now(&db, &id).await, odd, "refused: the board is as it was");
        l[1]["kind"] = json!("needs"); // mended by hand
        patch(&db, &id, json!({ "items": l })).await.unwrap();
        patch(&db, &id, json!({ "items": [] , "knows": ["chat", "widget", "hologram"] })).await.unwrap();
        assert!(held_now(&db, &id).await.is_empty(), "an odd item can be taken off");
    }

    #[tokio::test]
    async fn what_may_be_newer_deleted_or_not_here_yet_is_accepted() {
        let db = pool().await;
        let id = create(&db, &json!({ "title": "B" })).await.unwrap().id;
        let b = |t: &str, k: &str| json!({ "t": t, k: "nobody-has-this", "x": -3.5, "y": 0, "w": 440, "h": 320 });
        patch(&db, &id, json!({ "items": [b("chat", "chat"), b("goal", "goal"), b("auto", "trigger"), b("window", "tab"), { "t": "widget", "kind": "goal", "filter": { "goal": "gone" }, "x": 0, "y": 0, "w": 9, "h": 9 }] })).await.unwrap();
        // A kind only a newer app draws: from one that names it, from an open board tab, and by the ways sync, packs, guests and the app itself write.
        let new = json!([{ "t": "hologram", "beam": 1 }]);
        patch(&db, &id, json!({ "items": new, "knows": ["hologram"] })).await.unwrap();
        patch(&db, &id, json!({ "items": [{ "t": "widget", "kind": "tides", "x": 0, "y": 0, "w": 9, "h": 1e12 }], "source": "w1" })).await.unwrap();
        update(&db, &id, &json!({ "items": new })).await.unwrap();
        create(&db, &json!({ "title": "From a pack", "items": new })).await.unwrap();
        check_sent(&db, Some(&id), &json!({ "title": "Only a name" })).await.unwrap();
    }

    #[test]
    fn a_save_from_an_app_before_chat_cards_keeps_them() {
        use serde_json::{json, Value};
        let had = r##"[{"t":"note","x":0,"y":0,"w":1,"h":1,"s":"a","bg":"#fff"},{"t":"chat","chat":"c1","x":0,"y":0,"w":440,"h":320},{"t":"future","q":1}]"##;
        let note = r##"[{"t":"note","x":5,"y":0,"w":1,"h":1,"s":"a","bg":"#fff"}]"##.to_string();
        let kinds = |s: &str| serde_json::from_str::<Vec<Value>>(s).unwrap().iter().map(|i| i["t"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(kinds(&super::keep_unknown(had, note.clone(), &Value::Null)), ["note", "chat", "future"], "what it couldn't draw stays, at the end");
        assert_eq!(kinds(&super::keep_unknown(had, note.clone(), &json!(["chat"]))), ["note", "future"], "an app that knows cards deletes one by leaving it out");
        let with_card = r#"[{"t":"chat","chat":"c2","x":0,"y":0,"w":1,"h":1}]"#.to_string();
        assert_eq!(kinds(&super::keep_unknown(had, with_card, &Value::Null)), ["chat", "future"], "a list with cards in knows them");
        assert_eq!(super::keep_unknown("[]", note.clone(), &Value::Null), note, "nothing to keep: the list as sent");
    }

    #[test]
    fn history_thins_by_age_as_workings_does() {
        let now = 100 * super::DAY_MS;
        let v = |id: &str, ago: i64, named: bool| (id.to_string(), now - ago, named);
        let m = 60_000;
        let rows = vec![
            v("a", 5 * m, false), v("b", 20 * m, false), // the last hour: both stay
            v("c", 2 * super::HOUR_MS + 10 * m, false), v("d", 2 * super::HOUR_MS + 40 * m, false), // one three-hour stretch: the newer stays
            v("e", 3 * super::DAY_MS + m, false), v("f", 3 * super::DAY_MS + 2 * m, true), // the same day, but f is named
        ];
        let mut gone = super::thin(&rows, now);
        gone.sort();
        assert_eq!(gone, vec!["d".to_string()]);
        let weekly: Vec<_> = (0..12).map(|w| v(&format!("w{w}"), 15 * super::DAY_MS + w * 7 * super::DAY_MS, false)).collect();
        assert_eq!(super::thin(&weekly, now).len(), 4, "eight weeks kept past the fortnight");
    }
    use super::*;

    #[test]
    fn items_are_objects_with_a_type() {
        assert!(items_text(&json!([{ "t": "note", "s": "a" }])).is_ok());
        assert!(items_text(&json!([])).is_ok());
        for bad in [json!("x"), json!([1, null, "a"]), json!([{ "s": "no type" }]), json!([{ "t": 5 }])] {
            assert!(items_text(&bad).is_err(), "{bad}");
        }
        let words = |n: usize| items_text(&json!([{ "t": "note", "s": "a".repeat(n) }]));
        assert!(words(20 << 20).is_ok());
        assert!(words(MAX_STROKES_BYTES).unwrap_err().to_string().contains("this board is full"));
        assert!(MAX_STROKES_BYTES < crate::api::BOARD_BODY, "a full board still fits in a request");
    }

    #[test]
    fn a_board_saves_under_at_and_over_its_limit_and_one_over_already_keeps_its_size() {
        let mb = 1usize << 20;
        assert!(room(23 * mb, 24 * mb, 0).is_ok(), "under");
        assert!(room(24 * mb, 24 * mb, 0).is_ok(), "at");
        let e = room(24 * mb + 1, 24 * mb, 0).unwrap_err();
        assert!(matches!(e, AppError::BoardFull { limit: 24, raise_to: 48, .. }), "over: {e:?}");
        assert!(room(30 * mb, 24 * mb, 30 * mb).is_ok(), "a board over a lowered limit saves at its size");
        assert!(room(30 * mb + 1, 24 * mb, 30 * mb).is_err(), "and does not grow");
        assert!(room(usize::MAX, usize::MAX, 0).is_ok(), "no limit");
        assert!(matches!(room(50 * mb, 48 * mb, 0).unwrap_err(), AppError::BoardFull { raise_to: 96, .. }));
        assert_eq!(raise_to(800 * mb, 801 * mb), 0, "past the last step: none");
        assert_eq!(limits_from(&json!({ "boardMaxMb": 0, "boardMaxPages": 500 })), (0, 500));
        assert_eq!(limits_from(&json!({ "boardMaxMb": "x" })), (24, 100));
    }

    #[test]
    fn pages_stop_at_their_limit_but_a_board_over_it_keeps_its_pages() {
        let pages = |n: usize| json!({ "pages": (0..n).map(|i| json!({ "id": format!("p{i}"), "name": "" })).collect::<Vec<_>>() });
        assert!(pages_text(&pages(100), 0).is_ok(), "at");
        assert!(pages_text(&pages(99), 0).is_ok(), "under");
        assert!(pages_text(&pages(101), 0).is_err(), "over");
        assert!(pages_text(&pages(120), 120).is_ok(), "a board that has more keeps them");
        assert!(pages_text(&pages(121), 120).is_err());
    }

    #[tokio::test]
    async fn a_view_says_what_takes_the_room() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "B", "items": [{ "t": "note", "s": "a" }, { "t": "image", "src": "data:image/png;base64,AAAA", "x": 0, "y": 0, "w": 1, "h": 1 }] })).await.unwrap();
        sqlx::query("INSERT INTO board_audio (board_id, mime, ms, src, created_at) VALUES (?, 'audio/webm', 1, 'abcd', 1)").bind(&b.id).execute(&pool).await.unwrap();
        let size = serde_json::to_value(view(&pool, &b.id, false, false).await.unwrap()).unwrap()["size"].clone();
        let (bytes, pictures, ink) = (size["bytes"].as_u64().unwrap(), size["pictures"].as_u64().unwrap(), size["ink"].as_u64().unwrap());
        assert!(pictures > 40 && ink > 5 && pictures + ink == bytes, "{size}");
        assert_eq!(size["recordings"], 4);
        assert!(size["limit"].is_u64());
    }

    #[tokio::test]
    async fn a_view_reads_as_get_does_without_parsing() {
        let pool = pool().await;
        let items = json!([{ "t": "note", "s": "a" }, { "t": "stroke", "c": "ink", "w": 2.2, "p": [0.1, 1e21, 0.30000000000000004] }]);
        let b = create(&pool, &json!({ "title": "B", "items": items })).await.unwrap();
        let full = serde_json::to_value(get(&pool, &b.id).await.unwrap()).unwrap();
        let mut whole = serde_json::to_value(view(&pool, &b.id, true, false).await.unwrap()).unwrap();
        let size = whole.as_object_mut().unwrap().remove("size").unwrap();
        assert_eq!((size["bytes"].as_u64(), size["pictures"].as_u64(), size["recordings"].as_u64()), (Some(items.to_string().len() as u64), Some(0), Some(0)));
        assert_eq!(size["ink"], size["bytes"], "no pictures: all of it is ink");
        assert_eq!(whole, full, "the same, strokes and all");
        let lean = serde_json::to_value(view(&pool, &b.id, false, false).await.unwrap()).unwrap();
        assert!(lean.get("strokes").is_none());
        assert_eq!(lean["items"], full["items"]);
        sqlx::query("UPDATE boards SET items = 'not json'").execute(&pool).await.unwrap();
        assert_eq!(serde_json::to_value(view(&pool, &b.id, true, false).await.unwrap()).unwrap()["items"], json!([]), "unreadable reads as empty");
    }

    #[tokio::test]
    async fn a_save_can_say_only_what_changed() {
        let pool = pool().await;
        let n = |s: &str| json!({ "t": "note", "s": s });
        let b = create(&pool, &json!({ "title": "B", "items": [n("a"), { "t": "stroke", "w": 2.2, "p": [0.1, 1e21, 0.30000000000000004] }, n("c")] })).await.unwrap();
        let before: (String,) = sqlx::query_as("SELECT items FROM boards").fetch_one(&pool).await.unwrap();
        // the last first, one new, the stroke, as they were
        let r = update(&pool, &b.id, &json!({ "itemsDelta": [[2, 1], n("new"), [0, 2]], "baseRev": b.updated_at })).await.unwrap();
        assert!(r.items.is_none() && r.strokes.is_none() && r.updated_at > b.updated_at, "the list is not sent back");
        let got = get(&pool, &b.id).await.unwrap();
        assert_eq!(got.updated_at, r.updated_at);
        assert_eq!(got.items.unwrap(), json!([n("c"), n("new"), n("a"), b.items.as_ref().unwrap()[1]]));
        let after: (String,) = sqlx::query_as("SELECT items FROM boards").fetch_one(&pool).await.unwrap();
        let stroke = |t: &str| t[t.find("{\"c\"").or(t.find("{\"p\"")).unwrap()..].split('}').next().unwrap().to_string();
        assert_eq!(stroke(&after.0), stroke(&before.0), "byte for byte");
        // Anything that doesn't fit is refused and changes nothing.
        let rev = r.updated_at;
        assert!(matches!(update(&pool, &b.id, &json!({ "itemsDelta": [[0, 1]], "baseRev": b.updated_at })).await, Err(AppError::Conflict(_))), "counted from a board that has moved on");
        for bad in [json!([[0, 5]]), json!([[4, 1]]), json!([[0]]), json!([[0, 1, 2]]), json!([[-1, 1]]), json!([[u64::MAX, 2]]), json!(["a"]), json!(["{\"t\":\"note\"}],[1"]), json!(["{\"s\":1}"]), json!(["{\"t\":\"note\"},"]), json!([{ "s": "no type" }]), json!("x"), json!({})] {
            assert!(matches!(update(&pool, &b.id, &json!({ "itemsDelta": bad, "baseRev": rev })).await, Err(AppError::Invalid(_))), "{bad}");
        }
        assert!(update(&pool, &b.id, &json!({ "itemsDelta": [] })).await.is_err(), "from no revision");
        assert!(matches!(update(&pool, &b.id, &json!({ "itemsDelta": [[0, 3]], "itemsOf": 3, "baseRev": rev })).await, Err(AppError::Invalid(_))), "another list than the board's four");
        assert_eq!(get(&pool, &b.id).await.unwrap().items.unwrap().as_array().unwrap().len(), 4);
        // Many at once come as text.
        let rev = update(&pool, &b.id, &json!({ "itemsDelta": ["", [0, 1], "{\"t\":\"note\",\"s\":\"x, ]\"},{\"t\":\"note\",\"s\":\"y\"}", [3, 1]], "baseRev": rev })).await.unwrap().updated_at;
        assert_eq!(get(&pool, &b.id).await.unwrap().items.unwrap(), json!([n("c"), n("x, ]"), n("y"), b.items.as_ref().unwrap()[1]]));
        update(&pool, &b.id, &json!({ "itemsDelta": [], "itemsOf": 4, "baseRev": rev })).await.unwrap();
        assert_eq!(get(&pool, &b.id).await.unwrap().items.unwrap(), json!([]));
    }

    /// A tab's side of `itemsSince`: each delta applied to the list it counts from.
    fn apply(mut list: Vec<Value>, b: &Board) -> Vec<Value> {
        for d in b.items_since.as_ref().expect("only what changed") {
            let d: Vec<Value> = serde_json::from_str(d.get()).unwrap();
            list = d.iter().flat_map(|x| match x.as_array() { Some(r) => list[r[0].as_u64().unwrap() as usize..][..r[1].as_u64().unwrap() as usize].to_vec(), None => vec![x.clone()] }).collect();
        }
        list
    }

    #[tokio::test]
    async fn a_tab_reads_only_what_changed_since_its_revision() {
        let pool = pool().await;
        let n = |s: &str| json!({ "t": "note", "x": 1, "s": s });
        let b = create(&pool, &json!({ "title": "B", "items": [n("a"), n("b"), n("c")] })).await.unwrap();
        let at0 = b.items.clone().unwrap().as_array().unwrap().clone();
        assert!(get_since(&pool, &b.id, Some(b.updated_at), Some(3)).await.unwrap().items.is_some(), "nothing kept yet: the whole list");
        // An agent writes the whole list, its fields in another order: only the new note goes.
        let r1 = update(&pool, &b.id, &json!({ "items": [{ "s": "a", "x": 1, "t": "note" }, n("b"), n("c"), n("d")] })).await.unwrap();
        let got = get_since(&pool, &b.id, Some(b.updated_at), Some(3)).await.unwrap();
        assert!(got.items.is_none() && got.strokes.is_none());
        assert_eq!(got.items_since.as_ref().unwrap()[0].get(), r#"[[0,3],{"s":"d","t":"note","x":1}]"#);
        let at1 = apply(at0.clone(), &got);
        assert_eq!(Value::Array(at1.clone()), r1.items.clone().unwrap());
        // A tab's own save, then a change of title: each a step, applied in turn.
        let r2 = update(&pool, &b.id, &json!({ "itemsDelta": [[1, 3], "{\"t\":\"note\",\"s\":\"e\"},{\"t\":\"note\",\"s\":\"f\"}"], "itemsOf": 4, "baseRev": r1.updated_at })).await.unwrap();
        let r3 = update(&pool, &b.id, &json!({ "title": "C" })).await.unwrap();
        let now = r3.items.clone().unwrap();
        assert_eq!(Value::Array(apply(at0.clone(), &get_since(&pool, &b.id, Some(b.updated_at), Some(3)).await.unwrap())), now);
        assert_eq!(Value::Array(apply(at1.clone(), &get_since(&pool, &b.id, Some(r1.updated_at), Some(4)).await.unwrap())), now);
        assert_eq!(get_since(&pool, &b.id, Some(r2.updated_at), Some(5)).await.unwrap().items_since.unwrap()[0].get(), "[[0,5]]");
        assert_eq!(get_since(&pool, &b.id, Some(r3.updated_at), Some(5)).await.unwrap().items, Some(now.clone()), "none since: the whole list, not an empty answer");
        // Whatever doesn't add up is read whole: another count, a revision never seen, a list written another way at the same revision.
        assert_eq!(get_since(&pool, &b.id, Some(r1.updated_at), Some(3)).await.unwrap().items, Some(now.clone()));
        assert_eq!(get_since(&pool, &b.id, Some(12345), Some(4)).await.unwrap().items, Some(now.clone()));
        sqlx::query("UPDATE boards SET items = '[{\"t\":\"note\",\"s\":\"z\"}]'").execute(&pool).await.unwrap();
        assert_eq!(get_since(&pool, &b.id, Some(r1.updated_at), Some(4)).await.unwrap().items, Some(json!([{ "t": "note", "s": "z" }])));
        // Pages dropped without items, a stroke list from an old client: steps all the same.
        let r4 = update(&pool, &b.id, &json!({ "items": [n("a"), { "t": "stroke", "c": "ink", "w": 2, "p": [0, 0, 0.5] }] })).await.unwrap();
        let r5 = update(&pool, &b.id, &json!({ "strokes": [{ "c": "ink", "w": 3, "p": [1, 1, 0.5] }] })).await.unwrap();
        let got = get_since(&pool, &b.id, Some(r4.updated_at), Some(2)).await.unwrap();
        assert_eq!(got.items_since.as_ref().unwrap()[0].get(), r#"[[0,1],{"c":"ink","p":[1,1,0.5],"t":"stroke","w":3}]"#);
        assert_eq!(Value::Array(apply(r4.items.unwrap().as_array().unwrap().clone(), &got)), r5.items.unwrap());
    }

    #[test]
    fn a_delta_between_two_lists_keeps_runs_and_twins() {
        let (d, of) = delta_between(r#"[{"t":"a"},{"t":"b"},{"t":"a"},{"t":"c"}]"#, r#"[{"t":"c"},{"t":"a"},{"t":"a"},{"t":"new"},{"t":"b"}]"#).unwrap();
        assert_eq!((d.as_str(), of), (r#"[[3,1],[0,1],[2,1],{"t":"new"},[1,1]]"#, 4));
        assert_eq!(delta_between("[]", "[]").unwrap().0, "[]");
        assert_eq!(delta_between(r#"[{"t":"a","x":1,"p":[2,0.5]}]"#, r#"[{"p":[2.0,0.5],"x":1.0,"t":"a"}]"#).unwrap().0, "[[0,1]]", "1 and 1.0, fields in another order");
        assert!(delta_between("x", "[]").is_none());
    }

    // T297: a crash between a new board's row and its pictures. The tidy-up never runs, which the second trigger stands for.
    #[tokio::test]
    async fn a_board_and_its_pictures_are_made_together() {
        let db = pool().await;
        for t in ["BEFORE INSERT ON board_blobs", "BEFORE DELETE ON boards"] {
            let n = if t.contains("INSERT") { "a" } else { "b" };
            sqlx::query(&format!("CREATE TRIGGER {n} {t} BEGIN SELECT RAISE(ABORT, 'crash'); END")).execute(&db).await.unwrap();
        }
        let item = json!({ "t": "image", "x": 0, "y": 0, "w": 10, "h": 10, "src": format!("data:image/png;base64,{}", "A".repeat(5000)) });
        assert!(create(&db, &json!({ "title": "B", "items": [item] })).await.is_err());
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM boards").fetch_one(&db).await.unwrap();
        assert_eq!(left, 0, "a board without its pictures");
    }

    /// One connection: two at once would each open a memory database of their own.
    async fn pool() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn a_board_is_made_renamed_drawn_on_listed_and_deleted() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "  Beam  " })).await.unwrap();
        assert_eq!(b.title, "Beam");
        assert_eq!((b.items, b.strokes), (Some(json!([])), Some(json!([]))));
        assert_eq!((b.paper.as_str(), b.touch.as_str()), ("dots", "draw"), "the original's dotted paper");
        let line = json!([{ "c": "#000", "w": 2, "p": [0, 0, 0.5, 10, 10, 0.5] }]);
        let b = update(&pool, &b.id, &json!({ "title": "Beam AB", "strokes": line })).await.unwrap();
        assert_eq!((b.title.as_str(), &b.strokes), ("Beam AB", &Some(line.clone())));
        assert_eq!(b.items.as_ref().unwrap()[0]["t"], "stroke", "an old client's strokes become stroke items");
        let all = list(&pool, None).await.unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].items.is_none() && all[0].strokes.is_none(), "a list leaves the items out");
        assert!(list(&pool, Some("nope")).await.unwrap().is_empty());
        assert!(matches!(update(&pool, &b.id, &json!({ "title": " " })).await, Err(AppError::Invalid(_))));
        assert!(matches!(update(&pool, &b.id, &json!({ "strokes": {} })).await, Err(AppError::Invalid(_))));
        assert!(matches!(update(&pool, &b.id, &json!({ "items": {} })).await, Err(AppError::Invalid(_))));
        assert!(matches!(update(&pool, &b.id, &json!({ "paper": "tartan" })).await, Err(AppError::Invalid(_))));
        sqlx::query("INSERT INTO reminders (id, title, due_at, board_id, created_at, updated_at) VALUES ('r', 'Send the quote', 1, ?1, 0, 0)").bind(&b.id).execute(&pool).await.unwrap();
        delete(&pool, &b.id).await.unwrap();
        assert!(matches!(get(&pool, &b.id).await, Err(AppError::NotFound(_))));
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM reminders").fetch_one(&pool).await.unwrap();
        assert_eq!(left, 0, "a deleted board's to-dos don't fire later");
        assert!(matches!(delete(&pool, &b.id).await, Err(AppError::NotFound(_))));
    }

    #[tokio::test]
    async fn items_paper_and_touch_save_and_strokes_writes_keep_the_other_items() {
        let pool = pool().await;
        let note = json!({ "t": "note", "x": 1, "y": 2, "w": 100, "h": 80, "s": "hi", "bg": "#fde68a" });
        let b = create(&pool, &json!({ "title": "T", "items": [note], "paper": "grid", "paperColor": "#fffbe6", "touch": "pan", "pressure": "firm" })).await.unwrap();
        assert_eq!((b.paper.as_str(), b.paper_color.as_str(), b.touch.as_str(), b.pressure.as_str()), ("grid", "#fffbe6", "pan", "firm"));
        let b = update(&pool, &b.id, &json!({ "strokes": [{ "c": "ink", "w": 2, "p": [0, 0, 0.5] }] })).await.unwrap();
        let items = b.items.unwrap();
        assert_eq!(items.as_array().unwrap().len(), 2);
        assert_eq!(items[0], note, "the note stays when an old client writes strokes");
        let b = update(&pool, &b.id, &json!({ "paper": "dots" })).await.unwrap();
        assert_eq!((b.paper.as_str(), b.items.unwrap().as_array().unwrap().len()), ("dots", 2));
    }

    #[tokio::test]
    async fn pages_keep_their_items_and_a_dropped_page_takes_its_items() {
        let pool = pool().await;
        let n = |pg: Option<&str>| { let mut i = json!({ "t": "text", "x": 0, "y": 0, "s": "a", "c": "ink", "size": 16 }); if let Some(p) = pg { i["pg"] = json!(p); } i };
        let b = create(&pool, &json!({ "title": "P", "items": [n(None), n(Some("p2"))], "pages": [{ "id": "p1", "name": " One " }, { "id": "p2", "name": "Two" }] })).await.unwrap();
        assert_eq!(b.pages, json!([{ "id": "p1", "name": "One" }, { "id": "p2", "name": "Two" }]));
        for bad in [json!({ "pages": {} }), json!({ "pages": [{ "id": "" }] }), json!({ "pages": [{ "id": "a" }, { "id": "a" }] })] {
            assert!(matches!(update(&pool, &b.id, &bad).await, Err(AppError::Invalid(_))), "{bad}");
        }
        let b = update(&pool, &b.id, &json!({ "pages": [{ "id": "p1", "name": "One" }] })).await.unwrap();
        assert_eq!(b.items.unwrap().as_array().unwrap().len(), 1, "page two's item went with it");
    }

    #[tokio::test]
    async fn pages_put_in_another_order_or_taken_away_keep_every_item_on_its_own_page() {
        use crate::tools::boards::{page_ids, page_of};
        let pool = pool().await;
        let n = |s: &str, pg: Option<&str>| { let mut i = json!({ "t": "text", "x": 0, "y": 0, "s": s, "c": "ink", "size": 16 }); if let Some(p) = pg { i["pg"] = json!(p); } i };
        let page = |id: &str| json!({ "id": id, "name": id });
        let made = |pages: Value| { let pool = pool.clone(); let items = json!([n("one", None), n("two", Some("p2")), n("lost", Some("gone"))]); async move { create(&pool, &json!({ "title": "P", "items": items, "pages": pages })).await.unwrap() } };
        // What each page shows, by the page's id ("" on a board with none).
        let shown = |b: Board| { let ids = page_ids(&b.pages); b.items.unwrap().as_array().unwrap().iter().map(|i| format!("{}:{}", ids.get(page_of(i, &ids)).cloned().unwrap_or_default(), i["s"].as_str().unwrap())).collect::<Vec<_>>() };
        let two = json!([page("p1"), page("p2")]);
        for (from, to, want) in [
            (two.clone(), json!([page("p2"), page("p1")]), vec!["p1:one", "p2:two", "p1:lost"]), // another order
            (two.clone(), json!([page("p1"), page("p2"), page("p3")]), vec!["p1:one", "p2:two", "p1:lost"]), // one more
            (two.clone(), json!([page("p2")]), vec!["p2:two"]), // the first taken away, and what it showed
            (two.clone(), json!([page("p1")]), vec!["p1:one", "p1:lost"]),
            (two.clone(), json!([]), vec![":one", ":lost"]),
            (two.clone(), json!([page("new")]), vec!["new:one", "new:lost"]), // none of the old ones: the first page's stay
            (json!([]), json!([page("p1"), page("p2")]), vec!["p1:one", "p2:two", "p1:lost"]),
        ] {
            let b = made(from).await;
            assert_eq!(shown(update(&pool, &b.id, &json!({ "pages": to })).await.unwrap()), want, "{to}");
        }
    }

    #[tokio::test]
    async fn pages_of_a_pdf_go_on_the_page_asked_for_however_the_pages_move_meanwhile() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "P", "pages": [{ "id": "a", "name": "A" }, { "id": "b", "name": "B" }] })).await.unwrap();
        let got = vec![(1, ("data:image/jpeg;base64,AA".to_string(), 600.0, 800.0))];
        // Asked for page B; while the PDF is drawn someone puts a page before it, then takes B away.
        update(&pool, &b.id, &json!({ "pages": [{ "id": "a", "name": "A" }, { "id": "new", "name": "" }, { "id": "b", "name": "B" }] })).await.unwrap();
        let on = put_pages(&pool, &b.id, "/tmp/a.pdf", Some("b"), &got).await.unwrap().unwrap();
        assert_eq!(on.items.unwrap()[0]["pg"], "b");
        update(&pool, &b.id, &json!({ "pages": [{ "id": "a", "name": "A" }] })).await.unwrap();
        assert!(put_pages(&pool, &b.id, "/tmp/a.pdf", Some("b"), &got).await.is_err());
    }

    #[tokio::test]
    async fn half_an_emoji_in_a_text_never_hides_the_board_from_what_writes_on_it_next() {
        let pool = pool().await;
        let note = |s: &str| json!({ "t": "text", "x": 0, "y": 0, "s": s, "c": "ink", "size": 16 });
        let half = r#"{"t":"text","x":0,"y":9,"s":"cut \ud83d here","c":"ink","size":16}"#;
        // As a window sends many changed items (`itemsDelta` holding a text), and as a board may hold it since an earlier version.
        let sent = create(&pool, &json!({ "title": "S", "items": [note("one")] })).await.unwrap();
        update(&pool, &sent.id, &json!({ "itemsDelta": [[0, 1], half], "baseRev": sent.updated_at })).await.unwrap();
        let held = create(&pool, &json!({ "title": "H", "items": [note("one")] })).await.unwrap();
        sqlx::query("UPDATE boards SET items = ? WHERE id = ?").bind(format!("[{},{half}]", note("one"))).bind(&held.id).execute(&pool).await.unwrap();
        for id in [&sent.id, &held.id] {
            let b = edit(&pool, id, |_, items| { items.push(note("the agent's")); Ok(true) }).await.unwrap().unwrap();
            let said: Vec<String> = b.items.unwrap().as_array().unwrap().iter().map(|i| i["s"].as_str().unwrap().to_string()).collect();
            assert_eq!(said, ["one", "cut \u{fffd} here", "the agent's"]);
        }
    }

    #[tokio::test]
    async fn a_version_from_before_a_board_was_shared_comes_back_with_an_id_on_every_item() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "S", "items": [{ "t": "text", "x": 0, "y": 0, "s": "one", "c": "ink", "size": 16 }] })).await.unwrap();
        let v = save_version(&pool, &b.id, "before").await.unwrap()["versions"][0]["id"].as_str().unwrap().to_string();
        crate::remote::share::start_board(&pool, &b.id, None, None).await.unwrap();
        let back = restore_version(&pool, &b.id, &v).await.unwrap().items.unwrap();
        assert!(back[0]["u"].is_string(), "guests go by it: {back}");
    }

    #[tokio::test]
    async fn a_version_is_not_put_back_on_a_board_that_is_a_friends() {
        let pool = pool().await;
        let note = |s: &str| json!([{ "t": "text", "x": 0, "y": 0, "s": s, "c": "ink", "size": 16 }]);
        let b = create(&pool, &json!({ "title": "J", "items": note("old") })).await.unwrap();
        let v = save_version(&pool, &b.id, "then").await.unwrap()["versions"][0]["id"].as_str().unwrap().to_string();
        update(&pool, &b.id, &json!({ "items": note("the host's") })).await.unwrap();
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, created_at, ended_at) VALUES (?, 'http://h', 'g', 'n', 1, 2)").bind(&b.id).execute(&pool).await.unwrap();
        let e = restore_version(&pool, &b.id, &v).await.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains("new board"), "{e}");
        assert_eq!(get(&pool, &b.id).await.unwrap().items.unwrap()[0]["s"], "the host's");
        assert_eq!(copy_version(&pool, &b.id, &v, None).await.unwrap().items.unwrap()[0]["s"], "old");
    }

    #[tokio::test]
    async fn an_agent_draws_a_line_to_a_chats_card_never_a_connected_arrow() {
        let pool = pool().await;
        let card = json!({ "t": "chat", "id": "c", "chat": "someone", "x": 0, "y": 0, "w": 90, "h": 90 });
        let note = json!({ "t": "note", "id": "n", "x": 200, "y": 0, "w": 90, "h": 90, "s": "do this", "bg": "x" });
        let arrow = |id: &str| json!({ "t": "shape", "k": "arrow", "id": id, "c": "ink", "w": 2, "x1": 0, "y1": 0, "x2": 5, "y2": 5, "a": "n", "b": "c", "cn": true });
        let had = json!([card, note, arrow("owner")]);
        let b = create(&pool, &json!({ "title": "G", "items": had })).await.unwrap();
        let new = arrow("agent");
        for mut body in [
            json!({ "items": [card, note, arrow("owner"), new] }),
            json!({ "itemsDelta": [[0, 3], new], "itemsOf": 3, "baseRev": b.updated_at }),
            json!({ "itemsDelta": [[0, 3], new.to_string()], "baseRev": b.updated_at }),
        ] {
            from_agent(&pool, Some(&b.id), &mut body).await.unwrap();
            let on: Vec<bool> = body["items"].as_array().unwrap().iter().map(|i| i["cn"] == true).collect();
            assert_eq!(on, [false, false, true, false], "the owner's stays: {body}");
        }
        let mut made = json!({ "title": "New", "items": [card, note, new] });
        from_agent(&pool, None, &mut made).await.unwrap();
        assert!(made["items"][2].get("cn").is_none());
        // A card left out of a delta is deleted, as without the check; a delta from an older board is refused as stale.
        let mut less = json!({ "itemsDelta": [[1, 1]], "baseRev": b.updated_at });
        from_agent(&pool, Some(&b.id), &mut less).await.unwrap();
        let now = update(&pool, &b.id, &less).await.unwrap();
        assert_eq!(now.items.unwrap(), json!([note]));
        assert!(matches!(from_agent(&pool, Some(&b.id), &mut json!({ "itemsDelta": [[0, 1]], "baseRev": b.updated_at })).await, Err(AppError::Conflict(_))));
    }

    #[test]
    fn only_half_an_emoji_is_mended() {
        for (t, want) in [(r#"a \n \\ud83d \u00e9 \ud83d\ude00 b"#, None), (r#"\ud83d"#, Some(r#"\ufffd"#)), (r#"x\ude00\ud83dé\"#, Some(r#"x\ufffd\ufffdé\"#)), (r#"\ud83d\ud83d\ude00"#, Some(r#"\ufffd\ud83d\ude00"#))] {
            assert_eq!(mend(t), want.unwrap_or(t));
        }
    }

    /// Each board as the lists have it, from the top, with its time there.
    async fn places(db: &SqlitePool) -> Vec<(String, i64)> { list(db, None).await.unwrap().into_iter().map(|b| (b.title, b.drawn_at)).collect() }

    #[tokio::test]
    async fn a_rename_or_a_setting_keeps_a_boards_place_and_drawing_moves_it_up() {
        let db = pool().await;
        sqlx::query("INSERT INTO boards (id, title, items, created_at, updated_at) VALUES ('a', 'A', '[]', 1, 10), ('b', 'B', '[]', 1, 20)").execute(&db).await.unwrap();
        let at = |t: &str, n: i64| (t.to_string(), n);
        let mut rev = 10;
        for body in [json!({ "title": "A2" }), json!({ "paper": "grid", "paperColor": "#fff", "touch": "pan", "pressure": "firm" }), json!({ "unit": "mm", "scale": 2 }), json!({ "items": [], "pages": [] })] {
            let b = update(&db, "a", &body).await.unwrap();
            assert!(b.updated_at > rev && b.drawn_at == 10, "still a new revision: {body}");
            rev = b.updated_at;
            assert_eq!(places(&db).await, [at("B", 20), at("A2", 10)], "{body}");
        }
        for body in [json!({ "items": [line()] }), json!({ "pages": [{ "id": "p1", "name": "One" }] }), json!({ "title": "A3", "items": [] })] {
            sqlx::query("UPDATE boards SET drawn_at = 10 WHERE id = 'a'").execute(&db).await.unwrap();
            let b = update(&db, "a", &body).await.unwrap();
            assert_eq!(b.drawn_at, b.updated_at, "{body}");
            assert_eq!(places(&db).await[1], at("B", 20), "{body}");
        }
        // An earlier version put back is new on the board; one opened as a board of its own is a new board.
        let v = list_versions(&db, "a").await.unwrap()[0]["id"].as_str().unwrap().to_string();
        update(&db, "a", &json!({ "title": "A4" })).await.unwrap();
        let b = restore_version(&db, "a", &v).await.unwrap();
        assert_eq!(b.drawn_at, b.updated_at);
        let copy = copy_version(&db, "a", &v, None).await.unwrap();
        assert_eq!(copy.drawn_at, copy.created_at);
    }

    #[tokio::test]
    async fn versions_are_kept_listed_restored_and_a_restore_can_be_restored() {
        let pool = pool().await;
        let note = |s: &str| json!({ "t": "text", "x": 0, "y": 0, "s": s, "c": "ink", "size": 16 });
        let b = create(&pool, &json!({ "title": "V", "items": [note("one")] })).await.unwrap();
        update(&pool, &b.id, &json!({ "items": [note("two")] })).await.unwrap(); // the first save keeps "one"
        update(&pool, &b.id, &json!({ "items": [note("three")] })).await.unwrap(); // within the quiet gap: nothing new
        let v = list_versions(&pool, &b.id).await.unwrap();
        assert_eq!(v.len(), 1, "{v:?}");
        let again = save_version(&pool, &b.id, " draft ").await.unwrap();
        assert_eq!(again["versions"][0]["label"], "draft");
        assert_eq!(save_version(&pool, &b.id, "same").await.unwrap()["versions"].as_array().unwrap().len(), 2, "an unchanged board adds nothing");
        let first = v[0]["id"].as_str().unwrap();
        let back = restore_version(&pool, &b.id, first).await.unwrap();
        assert_eq!(back.items.unwrap()[0]["s"], "one");
        let all = list_versions(&pool, &b.id).await.unwrap();
        assert_eq!(all.len(), 2, "the board before the restore is `draft`'s twin: already kept");
        let three = all.iter().find(|x| x["label"] == "draft").unwrap();
        assert_eq!(restore_version(&pool, &b.id, three["id"].as_str().unwrap()).await.unwrap().items.unwrap()[0]["s"], "three");
        assert!(matches!(restore_version(&pool, &b.id, "nope").await, Err(AppError::NotFound(_))));
        // Open as a new board: the version's items, this board's unit; this board untouched
        update(&pool, &b.id, &json!({ "unit": "mm", "scale": 0.5 })).await.unwrap();
        let copy = copy_version(&pool, &b.id, first, None).await.unwrap();
        assert_ne!(copy.id, b.id);
        assert_eq!((copy.title.as_str(), copy.items.unwrap()[0]["s"].as_str(), copy.unit.as_str(), copy.scale), ("V (an earlier version)", Some("one"), "mm", 0.5));
        assert_eq!(get(&pool, &b.id).await.unwrap().items.unwrap()[0]["s"], "three");
        assert_eq!(copy_version(&pool, &b.id, first, Some("Old")).await.unwrap().title, "Old");
        assert!(matches!(copy_version(&pool, &b.id, "nope", None).await, Err(AppError::NotFound(_))));
        delete(&pool, &b.id).await.unwrap();
        let left: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM board_versions").fetch_one(&pool).await.unwrap();
        assert_eq!(left.0, 0, "versions go with the board");
    }

    #[tokio::test]
    async fn a_version_with_a_name_stays_however_many_come_after_it() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "N", "items": [{ "t": "text", "x": 0, "y": 0, "s": "now", "c": "ink", "size": 16 }] })).await.unwrap();
        let row = |id: String, at: i64, label: &'static str| sqlx::query("INSERT INTO board_versions (id, board_id, created_at, label, items) VALUES (?, ?, ?, ?, '[' || char(34) || replace(hex(zeroblob(500000)), '0', 'a') || char(34) || ']')").bind(id).bind(b.id.clone()).bind(at).bind(label).execute(&pool);
        row("mine".into(), 1, "Sent to the client").await.unwrap();
        for n in 0..70 { row(format!("r{n}"), 2 + n, "Before a restore").await.unwrap(); } // over both caps: 60 of them, 48 MB in all
        let v = save_version(&pool, &b.id, "new").await.unwrap();
        let labels: Vec<&str> = v["versions"].as_array().unwrap().iter().map(|v| v["label"].as_str().unwrap()).collect();
        assert!(labels.contains(&"Sent to the client") && labels[0] == "new" && labels.len() < 60, "{labels:?}");
    }

    #[tokio::test]
    async fn history_stops_at_a_total_size_and_keeps_the_newest() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "Big", "items": [{ "t": "text", "x": 0, "y": 0, "s": "now", "c": "ink", "size": 16 }] })).await.unwrap();
        for t in 1..=3 {
            // labelled, so thinning by age keeps them and only the size cap is tried
            sqlx::query("INSERT INTO board_versions (id, board_id, created_at, label, items) VALUES (?, ?, ?, 'Before a restore', '[' || char(34) || replace(hex(zeroblob(8000000)), '0', 'a') || char(34) || ']')").bind(format!("v{t}")).bind(&b.id).bind(t).execute(&pool).await.unwrap();
        }
        let v = save_version(&pool, &b.id, "new").await.unwrap();
        assert_eq!(v["versions"].as_array().unwrap().len(), 3, "the oldest went: {v}");
        assert_eq!(v["versions"][0]["label"], "new");
    }

    #[tokio::test]
    async fn a_picture_is_kept_once_across_versions_and_comes_back_on_restore() {
        let pool = pool().await;
        let img = format!("data:image/png;base64,{}", "A".repeat(5000));
        let items = |s: &str| json!([{ "t": "image", "x": 0, "y": 0, "w": 10, "h": 10, "src": img }, { "t": "text", "x": 0, "y": 0, "s": s, "size": 20, "c": "ink" }]);
        let b = create(&pool, &json!({ "title": "P", "items": items("one") })).await.unwrap();
        save_version(&pool, &b.id, "a").await.unwrap();
        update(&pool, &b.id, &json!({ "items": items("two") })).await.unwrap();
        let v = save_version(&pool, &b.id, "b").await.unwrap();
        assert_eq!(v["versions"].as_array().unwrap().len(), 2);
        let (n, bytes): (i64, i64) = sqlx::query_as("SELECT COUNT(*), COALESCE(SUM(length(items)), 0) FROM board_versions").fetch_one(&pool).await.unwrap();
        let blobs: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM board_blobs").fetch_one(&pool).await.unwrap();
        assert_eq!((n, blobs.0), (2, 1), "one copy of the picture");
        assert!(bytes < 2000, "versions hold references, not pictures: {bytes}");
        let a = v["versions"].as_array().unwrap().iter().find(|x| x["label"] == "a").unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(restore_version(&pool, &b.id, &a).await.unwrap().items.unwrap()[0]["src"], json!(img));
    }

    #[tokio::test]
    async fn nothing_drawn_is_lost_to_what_else_writes_on_the_board() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "R", "items": [{ "t": "shape", "id": "root", "k": "rect", "c": "ink", "w": 1, "x1": 0, "y1": 0, "x2": 9, "y2": 9 }] })).await.unwrap();
        set_audio(&pool, &b.id, &json!({ "src": "data:audio/webm;base64,AAAA", "ms": 4000 })).await.unwrap();
        let got = vec![(1, ("data:image/jpeg;base64,AA".to_string(), 600.0, 800.0)), (2, ("data:image/jpeg;base64,AB".to_string(), 600.0, 800.0))];
        let (lines, ()) = drawn_during(&pool, &b.id, async {
            for _ in 0..6 {
                put_pages(&pool, &b.id, "/tmp/a.pdf", None, &got).await.unwrap();
                layout_tree(&pool, &b.id, "root", "down").await.unwrap();
                delete_audio(&pool, &b.id).await.unwrap();
            }
        }).await;
        assert_eq!(lines.len(), 40, "{lines:?}");
        let items = get(&pool, &b.id).await.unwrap().items.unwrap();
        assert_eq!(items.as_array().unwrap().iter().filter(|i| i["pdf"] == "/tmp/a.pdf").count(), 12);
        // Put back to an earlier version meanwhile: what was drawn is on the board, or in the copy kept before.
        save_version(&pool, &b.id, "then").await.unwrap();
        let v = list_versions(&pool, &b.id).await.unwrap()[0]["id"].as_str().unwrap().to_string();
        edit(&pool, &b.id, |_, items| { items.retain(|i| i["t"] != "note"); Ok(true) }).await.unwrap();
        save_version(&pool, &b.id, "empty").await.unwrap();
        let v = [list_versions(&pool, &b.id).await.unwrap()[0]["id"].as_str().unwrap().to_string(), v];
        let (lines, ()) = drawn_during(&pool, &b.id, async { for _ in 0..5 { restore_version(&pool, &b.id, &v[0]).await.unwrap(); tokio::time::sleep(std::time::Duration::from_millis(3)).await; } }).await;
        let kept: Vec<String> = sqlx::query_scalar("SELECT items FROM board_versions WHERE label = 'Before a restore'").fetch_all(&pool).await.unwrap();
        for n in 0..40 {
            let s = format!("line {n}");
            assert!(lines.contains(&s) || kept.iter().any(|k| k.contains(&format!("\"{s}\""))), "{s} is nowhere");
        }
    }

    #[tokio::test]
    async fn a_recording_is_kept_with_the_board_and_dropping_it_clears_the_strokes_times() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "R", "items": [{ "t": "stroke", "c": "ink", "w": 2, "p": [0, 0, 0.5], "at": 1200 }] })).await.unwrap();
        assert!(matches!(set_audio(&pool, &b.id, &json!({ "src": "data:text/plain;base64,AA", "ms": 5 })).await, Err(AppError::Invalid(_))));
        let b = set_audio(&pool, &b.id, &json!({ "src": "data:audio/webm;codecs=opus;base64,AAAA", "ms": 4000 })).await.unwrap();
        assert_eq!(b.recording_ms, Some(4000));
        assert_eq!(get_audio(&pool, &b.id).await.unwrap()["mime"], "audio/webm");
        let b = delete_audio(&pool, &b.id).await.unwrap();
        assert_eq!(b.recording_ms, None);
        assert!(b.items.unwrap()[0].get("at").is_none());
    }

    #[test]
    fn pdf_pages_are_placed_three_to_a_row_below_what_is_there() {
        let old = vec![json!({ "t": "note", "x": 10, "y": 0, "w": 100, "h": 100, "s": "", "bg": "#fff" })];
        let pages: Vec<(String, f64, f64)> = (0..4).map(|_| ("data:image/jpeg;base64,AA".to_string(), 600.0, 800.0)).collect();
        let items = page_items(&old, &pages);
        assert_eq!(items.len(), 4);
        assert_eq!((items[0]["x"].as_f64(), items[0]["y"].as_f64(), items[0]["h"].as_f64()), (Some(10.0), Some(180.0), Some(1067.0)));
        assert_eq!(items[1]["x"], 850.0);
        assert_eq!((items[3]["x"].as_f64(), items[3]["y"].as_f64()), (Some(10.0), Some(180.0 + 1067.0 + 40.0)), "the fourth starts a row");
    }

    async fn b_unit(pool: &SqlitePool, out: &Value) -> String {
        get(pool, out["board"]["id"].as_str().unwrap()).await.unwrap().unit
    }

    #[tokio::test]
    async fn a_dpo_file_becomes_a_board_with_a_note_of_what_was_left_out() {
        let pool = pool().await;
        let f = std::env::temp_dir().join(format!("w3-{}.dpo", std::process::id()));
        std::fs::write(&f, include_str!("../../tests/fixtures/dpo-every-item.json")).unwrap();
        let out = import_dpo(&pool, f.to_str().unwrap(), None).await.unwrap();
        std::fs::remove_file(&f).ok();
        assert_eq!(out["dropped"]["pdfpage"], 1);
        assert!(out["dropped"].get("graph").is_none(), "graphs, dimensions and symbols now come across");
        assert_eq!((b_unit(&pool, &out).await, ), ("mm".to_string(), ));
        let b = get(&pool, out["board"]["id"].as_str().unwrap()).await.unwrap();
        assert_eq!(b.paper, "grid");
        let items = b.items.unwrap();
        let last = items.as_array().unwrap().last().unwrap();
        assert!(last["s"].as_str().unwrap().starts_with("Imported from Workings. Left out:") && last["s"].as_str().unwrap().contains("1 pdfpage"), "{last}");
        assert!(import_dpo(&pool, "rel.dpo", None).await.is_err());
    }

    #[test]
    fn a_pdf_path_must_be_a_pdf_and_absolute() {
        assert!(pdf_path(std::env::temp_dir().join("Notes.PDF").to_str().unwrap()).is_ok());
        for bad in ["notes.pdf", std::env::temp_dir().join("x.txt").to_str().unwrap(), ""] {
            assert!(matches!(pdf_path(bad), Err(AppError::Invalid(_))), "{bad}");
        }
    }

    #[tokio::test]
    async fn migration_090_turns_old_strokes_into_stroke_items() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        let m = sqlx::migrate!("./migrations");
        let before = sqlx::migrate::Migrator { migrations: m.migrations.iter().filter(|x| x.version < 90).cloned().collect::<Vec<_>>().into(), ..sqlx::migrate::Migrator::DEFAULT };
        before.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, strokes, created_at, updated_at) VALUES ('a','A','[{\"c\":\"ink\",\"w\":2,\"p\":[0,0,0.5]}]',1,1), ('b','B','not json',1,1)")
            .execute(&pool).await.unwrap();
        m.run(&pool).await.unwrap();
        let a = get(&pool, "a").await.unwrap();
        assert_eq!(a.items, Some(json!([{ "c": "ink", "w": 2, "p": [0, 0, 0.5], "t": "stroke" }])));
        assert_eq!(get(&pool, "b").await.unwrap().items, Some(json!([])));
    }

    // ── Pictures beside the board (R30 option B) ──

    fn pic(n: usize, c: char) -> String { format!("data:image/png;base64,{}", c.to_string().repeat(n)) }
    async fn stored(pool: &SqlitePool, id: &str) -> String { sqlx::query_scalar("SELECT items FROM boards WHERE id = ?").bind(id).fetch_one(pool).await.unwrap() }
    async fn blob_rows(pool: &SqlitePool, id: &str) -> i64 { sqlx::query_scalar("SELECT COUNT(*) FROM board_blobs WHERE board_id = ?").bind(id).fetch_one(pool).await.unwrap() }

    #[test]
    fn a_picture_is_found_where_it_sits_and_put_back_byte_for_byte() {
        let (a, b) = (pic(5000, 'A'), pic(3000, 'B'));
        let text = format!(r#"[{{"t":"image","src":"{a}","x":1}},{{"t":"image", "src" : "{b}"}},{{"t":"note","s":"{a}"}},{{"t":"image","src":"{a}"}},{{"t":"image","src":"data:,tiny"}}]"#);
        let (st, found) = shelve_text(text.clone());
        assert_eq!(found.len(), 2, "each picture once");
        assert_eq!(st.matches("\"blob:").count(), 3, "both copies of A and B; a note's words and a tiny picture stay");
        assert!(st.contains(&format!(r#""s":"{a}""#)) && st.contains("data:,tiny"));
        assert_eq!(stored_len(&text), st.len());
        assert_eq!(refs_in(&st).len(), 2);
        let got: std::collections::HashMap<String, String> = found.into_iter().collect();
        assert_eq!(inflate_with(&st, &got), text, "the same bytes back");
        // An escaped value is not a plain data URL: left alone.
        let esc = format!(r#"[{{"t":"image","src":"{}\"x"}}]"#, pic(3000, 'C'));
        assert_eq!(shelve_text(esc.clone()).0, esc);
    }

    #[tokio::test]
    async fn pictures_are_kept_beside_the_board_and_every_reader_gets_them_inline() {
        let pool = pool().await;
        let (a, b) = (pic(300_000, 'A'), pic(200_000, 'B'));
        let items = json!([{ "t": "image", "x": 0, "y": 0, "w": 10, "h": 10, "src": a }, { "t": "image", "x": 20, "y": 0, "w": 10, "h": 10, "src": a }, { "t": "image", "x": 40, "y": 0, "w": 10, "h": 10, "src": b }, { "t": "text", "x": 0, "y": 0, "s": "hi", "size": 20, "c": "ink" }]);
        let made = create(&pool, &json!({ "title": "P", "items": items })).await.unwrap();
        assert_eq!(made.items.as_ref(), Some(&items), "the answer has them inline");
        let st = stored(&pool, &made.id).await;
        assert!(st.len() < 2000, "the board holds references: {}", st.len());
        assert_eq!(blob_rows(&pool, &made.id).await, 2);
        assert_eq!(get(&pool, &made.id).await.unwrap().items, Some(items.clone()));
        let inline = serde_json::to_value(view(&pool, &made.id, false, false).await.unwrap()).unwrap();
        assert_eq!(inline["items"], items);
        let refs = serde_json::to_value(view(&pool, &made.id, false, true).await.unwrap()).unwrap();
        let src = refs["items"][0]["src"].as_str().unwrap().to_string();
        assert!(src.starts_with("blob:") && refs["items"][1]["src"] == src);
        assert_eq!(picture(&pool, &src[5..]).await.unwrap()["src"], json!(a));
        assert!(matches!(picture(&pool, "nope").await, Err(AppError::Invalid(_))));
        assert!(matches!(picture(&pool, &"0".repeat(64)).await, Err(AppError::NotFound(_))));
        // The room: pictures are counted beside, not in the bytes the limit is about.
        let size = &refs["size"];
        assert_eq!(size["bytes"], json!(st.len()));
        assert!(size["pictures"].as_u64().unwrap() >= (a.len() + b.len()) as u64, "{size}");
        assert!(size["ink"].as_u64().unwrap() < 200, "{size}");
        // A tab's save of one stroke writes only the ink; one sending a reference back keeps the picture.
        let n = 4;
        let r = update(&pool, &made.id, &json!({ "itemsDelta": [[0, n], { "t": "stroke", "c": "ink", "w": 2, "p": [0, 0, 0.5] }], "itemsOf": n, "baseRev": made.updated_at })).await.unwrap();
        assert!(r.size.unwrap()["bytes"].as_u64().unwrap() < 2000);
        let moved = json!({ "t": "image", "x": 99, "y": 0, "w": 10, "h": 10, "src": src });
        let r = update(&pool, &made.id, &json!({ "itemsDelta": [moved, [1, 4]], "itemsOf": 5, "baseRev": r.updated_at })).await.unwrap();
        assert_eq!(get(&pool, &made.id).await.unwrap().items.unwrap()[0]["src"], json!(a));
        assert_eq!(r.items, None);
        // A reference no board has is refused, not saved as a hole.
        let lost = json!([{ "t": "image", "x": 0, "y": 0, "w": 1, "h": 1, "src": format!("blob:{}", "e".repeat(64)) }]);
        assert!(matches!(update(&pool, &made.id, &json!({ "items": lost })).await, Err(AppError::Invalid(_))));
        assert!(matches!(create(&pool, &json!({ "title": "Q", "items": lost })).await, Err(AppError::Invalid(_))));
        assert_eq!(list(&pool, None).await.unwrap().len(), 1, "the refused board is not left half made");
    }

    #[tokio::test]
    async fn a_board_over_its_limit_with_pictures_inline_fits_once_they_are_beside_it() {
        let text = format!(r#"[{{"t":"image","src":"{}"}},{{"t":"stroke","p":[1,2,3]}}]"#, pic(3 << 20, 'A'));
        assert!(room(text.len(), 1 << 20, 0).is_err(), "inline it is 3 MB");
        assert!(room(stored_len(&text), 1 << 20, 0).is_ok(), "beside, its ink is what counts");
    }

    #[tokio::test]
    async fn an_old_board_moves_over_on_its_first_read_and_reads_back_the_same() {
        let pool = pool().await;
        let old = format!(r#"[{{"t":"image","x":0,"y":0,"w":1,"h":1,"src":"{}"}},{{"t":"stroke","c":"ink","w":2,"p":[0,0,0.5]}}]"#, pic(100_000, 'Z'));
        sqlx::query("INSERT INTO boards (id, title, items, created_at, updated_at) VALUES ('old', 'Old', ?, 1, 7)").bind(&old).execute(&pool).await.unwrap();
        // A failure on the way leaves it as it was, and it reads the same.
        sqlx::query("CREATE TRIGGER no_room BEFORE INSERT ON board_blobs BEGIN SELECT RAISE(ABORT, 'disk full'); END").execute(&pool).await.unwrap();
        let read = serde_json::to_value(view(&pool, "old", false, true).await.unwrap()).unwrap();
        assert_eq!(read["items"], serde_json::from_str::<Value>(&old).unwrap());
        assert_eq!(stored(&pool, "old").await, old, "untouched");
        sqlx::query("DROP TRIGGER no_room").execute(&pool).await.unwrap();
        // Then it moves: the board holds a reference, its revision stays, and it reads back byte for byte.
        let read = serde_json::to_value(view(&pool, "old", false, true).await.unwrap()).unwrap();
        assert!(read["items"][0]["src"].as_str().unwrap().starts_with("blob:"));
        assert_eq!(read["updatedAt"], 7);
        let st = stored(&pool, "old").await;
        assert!(st.len() < 500 && blob_rows(&pool, "old").await == 1);
        assert_eq!(inflate(&pool, "old", st).await.unwrap(), old);
        assert_eq!(get(&pool, "old").await.unwrap().items.unwrap(), serde_json::from_str::<Value>(&old).unwrap());
        // A joined board is the host's: kept as it was sent.
        sqlx::query("INSERT INTO boards (id, title, items, created_at, updated_at) VALUES ('j', 'J', ?, 1, 7)").bind(&old).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, created_at, ended_at) VALUES ('j', 'http://h', 'g', 'n', 1, 2)").execute(&pool).await.unwrap();
        assert_eq!(get(&pool, "j").await.unwrap().items.unwrap(), serde_json::from_str::<Value>(&old).unwrap());
        view(&pool, "j", false, true).await.unwrap();
        assert_eq!(stored(&pool, "j").await, old);
    }

    #[tokio::test]
    async fn pictures_nothing_refers_to_go_a_week_later_and_never_one_still_in_use() {
        let pool = pool().await;
        let (a, b) = (pic(5000, 'A'), pic(5000, 'B'));
        let img = |s: &str| json!({ "t": "image", "x": 0, "y": 0, "w": 1, "h": 1, "src": s });
        let bd = create(&pool, &json!({ "title": "T", "items": [img(&a)] })).await.unwrap();
        save_version(&pool, &bd.id, "with A").await.unwrap();
        update(&pool, &bd.id, &json!({ "items": [img(&b)] })).await.unwrap();
        let now = super::super::now_ts();
        let count = |p: &SqlitePool| { let (p, id) = (p.clone(), bd.id.clone()); async move { blob_rows(&p, &id).await } };
        tidy_pictures(&pool, &bd.id, now + 30 * DAY_MS).await.unwrap();
        assert_eq!(count(&pool).await, 2, "A is in a version, B on the board");
        sqlx::query("DELETE FROM board_versions").execute(&pool).await.unwrap();
        tidy_pictures(&pool, &bd.id, now).await.unwrap();
        assert_eq!(count(&pool).await, 2, "A is marked, not dropped");
        tidy_pictures(&pool, &bd.id, now + 6 * DAY_MS).await.unwrap();
        assert_eq!(count(&pool).await, 2, "still inside the week");
        // An undo in an open tab brings A back by its reference: kept, and unmarked.
        let ha = refs_in(&shelve_text(serde_json::to_string(&[img(&a)]).unwrap()).0).iter().map(|h| h.to_string()).next().unwrap();
        update(&pool, &bd.id, &json!({ "items": [img(&format!("blob:{ha}")), img(&b)] })).await.unwrap();
        tidy_pictures(&pool, &bd.id, now + 30 * DAY_MS).await.unwrap();
        assert_eq!(count(&pool).await, 2);
        assert_eq!(get(&pool, &bd.id).await.unwrap().items.unwrap()[0]["src"], json!(a));
        // Taken off for good: marked, then gone a week on; B stays throughout.
        update(&pool, &bd.id, &json!({ "items": [img(&b)] })).await.unwrap();
        sqlx::query("DELETE FROM board_versions").execute(&pool).await.unwrap();
        tidy_pictures(&pool, &bd.id, now + 31 * DAY_MS).await.unwrap();
        tidy_pictures(&pool, &bd.id, now + 38 * DAY_MS).await.unwrap();
        assert_eq!(count(&pool).await, 1);
        assert_eq!(get(&pool, &bd.id).await.unwrap().items.unwrap()[0]["src"], json!(b));
    }

    #[tokio::test]
    async fn a_picture_pasted_from_another_board_is_copied_beside_it_and_versions_share_the_rows() {
        let pool = pool().await;
        let a = pic(5000, 'A');
        let img = |s: &str| json!({ "t": "image", "x": 0, "y": 0, "w": 1, "h": 1, "src": s });
        let x = create(&pool, &json!({ "title": "X", "items": [img(&a)] })).await.unwrap();
        let r = serde_json::to_value(view(&pool, &x.id, false, true).await.unwrap()).unwrap();
        let y = create(&pool, &json!({ "title": "Y" })).await.unwrap();
        update(&pool, &y.id, &json!({ "items": [r["items"][0].clone()] })).await.unwrap();
        assert_eq!(blob_rows(&pool, &y.id).await, 1, "Y has its own copy");
        let z = create(&pool, &json!({ "title": "Z" })).await.unwrap();
        let named = json!([r["items"][0]]).to_string();
        assert!(names_another_boards_picture(&pool, &z.id, &named).await.unwrap(), "a guest of Z can't bring it over");
        assert!(!names_another_boards_picture(&pool, &y.id, &named).await.unwrap());
        assert!(!names_another_boards_picture(&pool, &z.id, &json!([img(&a)]).to_string()).await.unwrap());
        delete(&pool, &x.id).await.unwrap();
        assert_eq!(get(&pool, &y.id).await.unwrap().items.unwrap()[0]["src"], json!(a));
        // A version, a restore and a copy of a version keep the one row; the copy gets its own.
        save_version(&pool, &y.id, "v").await.unwrap();
        update(&pool, &y.id, &json!({ "items": [] })).await.unwrap();
        let v = list_versions(&pool, &y.id).await.unwrap()[0]["id"].as_str().unwrap().to_string();
        assert_eq!(blob_rows(&pool, &y.id).await, 1);
        assert_eq!(restore_version(&pool, &y.id, &v).await.unwrap().items.unwrap()[0]["src"], json!(a));
        assert!(stored(&pool, &y.id).await.contains("blob:"));
        let c = copy_version(&pool, &y.id, &v, None).await.unwrap();
        assert_eq!(c.items.unwrap()[0]["src"], json!(a));
        assert_eq!(blob_rows(&pool, &c.id).await, 1);
    }

    #[tokio::test]
    async fn a_pasted_picture_goes_beside_the_board_first_and_the_save_carries_only_its_fingerprint() {
        let pool = pool().await;
        let a = pic(9000, 'P');
        let b = create(&pool, &json!({ "title": "Paste" })).await.unwrap();
        let p = put_picture(&pool, &b.id, &a).await.unwrap();
        assert_eq!(put_picture(&pool, &b.id, &a).await.unwrap(), p, "once, however often");
        let src = p["src"].as_str().unwrap();
        let r = update(&pool, &b.id, &json!({ "itemsDelta": [{ "t": "image", "x": 0, "y": 0, "w": 1, "h": 1, "src": src }], "itemsOf": 0, "baseRev": b.updated_at })).await.unwrap();
        assert!(r.size.unwrap()["bytes"].as_u64().unwrap() < 200);
        assert_eq!(get(&pool, &b.id).await.unwrap().items.unwrap()[0]["src"], json!(a));
        for bad in ["data:,x", "javascript:alert(1)", &format!("data:image/png;base64,{}\"", "A".repeat(3000))] {
            assert!(matches!(put_picture(&pool, &b.id, bad).await, Err(AppError::Invalid(_))), "{bad:.40}");
        }
        assert!(matches!(put_picture(&pool, "none", &a).await, Err(AppError::NotFound(_))));
    }

    #[tokio::test]
    async fn a_shared_board_counts_its_pictures_inline() {
        let pool = pool().await;
        let a = pic(5 << 20, 'A');
        let img = |x: i64| json!({ "t": "image", "x": x, "y": 0, "w": 1, "h": 1, "src": a });
        let b = create(&pool, &json!({ "title": "S", "items": [img(0)] })).await.unwrap();
        let st = stored(&pool, &b.id).await;
        assert_eq!(whole_len(&pool, &b.id, &st, &[]).await.unwrap(), serde_json::to_string(&json!([img(0)])).unwrap().len());
        let two = shelve_text(serde_json::to_string(&json!([img(0), img(9)])).unwrap()).0;
        assert!(fits_shared(whole_len(&pool, &b.id, &two, &[]).await.unwrap()).is_err(), "twice 5 MB inline is past 8 MB");
    }
}
