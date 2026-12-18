//! Boards (Workings phase 1, docs/WORKINGS.md): a drawing canvas that opens as
//! a tab (`board:<id>`). The strokes are one JSON array, saved whole.

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, value::RawValue, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, State};

/// shortcut: a board's strokes are rewritten whole on every save; past ~5 MB
/// that gets slow, so split strokes into rows of their own when boards grow.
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
    pub updated_at: i64,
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
    /// A board joined from another app's share (live sharing phase 4): `{host, name, chatId, ended}`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined: Option<Value>,
    /// Asked for `since` a revision: in place of `items`, how the list went from that revision's to this one's, one
    /// `itemsDelta` (runs of the list before and new items) for each write in between, to be applied in turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items_since: Option<Vec<Box<serde_json::value::RawValue>>>,
    /// How much room the items take: `{bytes, limit}` (MB, 0 for none) on a save; a read of the whole board adds `pictures`, `ink` and `recordings` (bytes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<Value>,
}

type Row = (String, String, Option<String>, i64, i64, String, String, String, String, String, String, f64, String, Option<i64>, Option<String>);

fn board(r: Row, with_items: bool) -> Board {
    let (id, title, project_id, created_at, updated_at, items, paper, paper_color, touch, pressure, unit, scale, pages, recording_ms, notebook_id) = r;
    let items: Value = serde_json::from_str(&items).unwrap_or_else(|_| json!([]));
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
    }
}

/// `{bytes, limit}` for a board whose items weigh `bytes`; `limit` is in MB, 0 when there is none.
fn size_now(bytes: usize) -> Value {
    json!({ "bytes": bytes, "limit": LIMIT_MB.load(std::sync::atomic::Ordering::Relaxed) })
}

/// `size_now` with what takes the room: pictures and everything else in the items (ink, shapes, notes), and the recording's.
fn size_split(items: &str, recordings: i64) -> Value {
    #[derive(serde::Deserialize)]
    struct T<'a> { #[serde(borrow)] t: &'a str }
    let list: Vec<&RawValue> = serde_json::from_str(items).unwrap_or_default();
    let pictures: usize = list.iter().filter(|i| serde_json::from_str::<T>(i.get()).is_ok_and(|t| t.t == "image")).map(|i| i.get().len() + 1).sum();
    let mut v = size_now(items.len());
    v["pictures"] = json!(pictures);
    v["ink"] = json!(items.len().saturating_sub(pictures));
    v["recordings"] = json!(recordings);
    v
}

const COLS: &str = "id, title, project_id, created_at, updated_at, items, paper, paper_color, touch, pressure, unit, unit_scale, pages, (SELECT ms FROM board_audio WHERE board_id = boards.id), (SELECT id FROM notebooks WHERE board_id = boards.id ORDER BY created_at, id LIMIT 1)";

pub async fn list(db: &SqlitePool, project_id: Option<&str>) -> AppResult<Vec<Board>> {
    // Without the items: reading every board's ink and pictures to throw them away took half a second on a real library.
    let cols = COLS.replacen(" items,", " '[]',", 1);
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {cols} FROM boards WHERE ?1 IS NULL OR project_id = ?1 ORDER BY updated_at DESC"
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

pub async fn view(db: &SqlitePool, id: &str, strokes: bool) -> AppResult<BoardView> {
    let mut joined = crate::remote::joined::get(db, id).await;
    if let Some(j) = joined.as_ref().filter(|j| !j.ended) {
        if crate::remote::joined::fetch(db, j).await.is_err() {
            joined = crate::remote::joined::get(db, id).await;
        }
    }
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM boards WHERE id = ?")).bind(id).fetch_optional(db).await?;
    let mut row = row.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    let raw = std::mem::replace(&mut row.5, "[]".into());
    let mut board = board(row, false);
    board.joined = joined.as_ref().map(crate::remote::joined::view);
    let items = RawValue::from_string(raw).unwrap_or_else(|_| empty_list()); // unreadable reads as empty, as `get` has it
    let strokes = strokes.then(|| strokes_of(items.get()));
    let audio: Option<i64> = sqlx::query_scalar("SELECT length(src) FROM board_audio WHERE board_id = ?").bind(id).fetch_optional(db).await?;
    board.size = Some(size_split(items.get(), audio.unwrap_or(0)));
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
pub async fn changes_since(db: &SqlitePool, id: &str, since: i64, of: usize) -> AppResult<Option<Board>> {
    if crate::remote::joined::get(db, id).await.is_some() { return Ok(None); }
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM boards WHERE id = ?")).bind(id).fetch_optional(db).await?;
    let mut r = row.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    let Some(steps) = steps_since(id, since, of, r.4, &r.5) else { return Ok(None) };
    let bytes = r.5.len();
    r.5 = "[]".into();
    let mut b = board(r, false);
    b.size = Some(size_now(bytes));
    b.items_since = steps.iter().map(|d| serde_json::value::RawValue::from_string(d.to_string()).ok()).collect();
    Ok(b.items_since.is_some().then_some(b))
}

/// `get`, or only what changed since `since` (`of` items long) when that is known (`changes_since`).
pub async fn get_since(db: &SqlitePool, id: &str, since: Option<i64>, of: Option<u64>) -> AppResult<Board> {
    if let (Some(since), Some(of)) = (since, of.and_then(|n| usize::try_from(n).ok())) {
        if let Some(b) = changes_since(db, id, since, of).await? { return Ok(b); }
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

pub async fn read(db: &SqlitePool, id: &str, since: Option<i64>, of: Option<u64>, strokes: bool) -> AppResult<BoardRead> {
    if let (Some(since), Some(of)) = (since, of.and_then(|n| usize::try_from(n).ok())) {
        if let Some(b) = changes_since(db, id, since, of).await? { return Ok(BoardRead::Changes(b)); }
    }
    Ok(BoardRead::Whole(view(db, id, strokes).await?))
}

/// The board as this app holds it (for a joined board, the copy, at the host's revision).
async fn local(db: &SqlitePool, id: &str, joined: Option<&crate::remote::joined::Joined>) -> AppResult<Board> {
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM boards WHERE id = ?"))
        .bind(id)
        .fetch_optional(db)
        .await?;
    let mut b = row.map(|r| board(r, true)).ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    b.joined = joined.map(crate::remote::joined::view);
    Ok(b)
}

fn clean_title(title: &str) -> AppResult<String> {
    let t = title.trim();
    if t.is_empty() {
        return Err(AppError::Invalid("a board needs a title".into()));
    }
    Ok(t.chars().take(200).collect())
}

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
/// The items' text, unless it is more than a board holds (or than it held already).
fn full(text: String, was: usize) -> AppResult<String> {
    room(text.len(), max_bytes(), was)?;
    Ok(text)
}

/// Refuses items a shared board has no room for.
pub(crate) fn fits_shared(len: usize) -> AppResult<()> {
    if len > SHARED_BYTES {
        return Err(AppError::Invalid(format!("this board is {:.1} MB and a shared board holds {} MB, so that friends with an older app can open it too; move some to another board, or take out a picture", len as f64 / 1048576.0, SHARED_BYTES >> 20)));
    }
    Ok(())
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
                serde_json::from_str::<Vec<Typed>>(&format!("[{text}]")).map_err(|_| bad())?;
                if !text.trim().is_empty() { out.push(text.as_str().into()); step.push(text.as_str().into()); }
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
const STEP_BOARDS: usize = 24;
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

/// What a write means for the item list: `items` replaces it; an old client's
/// `strokes` replaces only the stroke items and keeps the rest.
fn merged_items(current: &str, body: &Value) -> AppResult<Option<String>> {
    if let Some(items) = body.get("items") {
        return items_text_over(items, current.len()).map(Some);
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
    items_text_over(&Value::Array(all), current.len()).map(Some)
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
    let id = super::new_id();
    let now = super::now_ts();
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
        .execute(db)
        .await?;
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
        None => (merged_items(&current, body)?, None),
    };
    if items.is_some() && crate::remote::share::board_shared(db, id).await {
        // Shared: every item keeps a `u` of its own, which the merge goes by.
        sent = None; // what was sent may have been given ids: worked out from the list as written
        items = items.map(|t| {
            let mut v: Vec<Value> = serde_json::from_str(&t).unwrap_or_default();
            if crate::remote::share::with_ids(&mut v) { Value::Array(v).to_string() } else { t }
        });
        let now = items.as_ref().map_or(0, String::len);
        if now > current.len() { fits_shared(now)?; } // one that is over already may still be made smaller
    }
    if let (Some(p), None) = (&pages, &items) {
        // Pages written without items: what sat on a page that is gone goes with it.
        let keep: Vec<String> = serde_json::from_str::<Vec<Value>>(p).unwrap_or_default().iter().filter_map(|x| x["id"].as_str().map(str::to_string)).collect();
        let all: Vec<Value> = serde_json::from_str(&current).unwrap_or_default();
        let kept: Vec<&Value> = all.iter().filter(|i| i["pg"].as_str().map_or(true, |g| keep.iter().any(|k| k == g))).collect();
        if kept.len() < all.len() { items = Some(serde_json::to_string(&kept).unwrap_or_default()); }
    }
    if items.as_deref().is_some_and(|n| n != current) {
        snapshot(db, id, "", &current, &current_pages, false).await?;
    }
    let done: Option<(i64,)> = sqlx::query_as(
        "UPDATE boards SET title = COALESCE(?, title), items = COALESCE(?, items), paper = COALESCE(?, paper), \
         paper_color = COALESCE(?, paper_color), touch = COALESCE(?, touch), pressure = COALESCE(?, pressure), \
         unit = COALESCE(?, unit), unit_scale = COALESCE(?, unit_scale), pages = COALESCE(?, pages), updated_at = MAX(?, updated_at + 1) \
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

/// Swap every picture's data URL for `blob:<hash>` (storing it once); `None` when the text is not item JSON.
async fn shelve_images(db: &SqlitePool, id: &str, items: &str) -> AppResult<String> {
    use sha2::{Digest, Sha256};
    let Ok(mut v) = serde_json::from_str::<Value>(items) else { return Ok(items.to_string()) };
    let mut found = Vec::new();
    for it in v.as_array_mut().into_iter().flatten() {
        if let Some(src) = it["src"].as_str().filter(|s| it["t"] == "image" && s.len() >= BLOB_MIN && s.starts_with("data:")) {
            let hash = format!("{:x}", Sha256::digest(src.as_bytes()));
            found.push((hash.clone(), src.to_string()));
            it["src"] = json!(format!("blob:{hash}"));
        }
    }
    if found.is_empty() {
        return Ok(items.to_string());
    }
    for (hash, data) in found {
        sqlx::query("INSERT OR IGNORE INTO board_blobs (board_id, hash, data) VALUES (?, ?, ?)").bind(id).bind(hash).bind(data).execute(db).await?;
    }
    Ok(v.to_string())
}

/// The reverse of `shelve_images`.
async fn unshelve_images(db: &SqlitePool, id: &str, items: &str) -> AppResult<String> {
    if !items.contains("\"blob:") {
        return Ok(items.to_string());
    }
    let Ok(mut v) = serde_json::from_str::<Value>(items) else { return Ok(items.to_string()) };
    for it in v.as_array_mut().into_iter().flatten() {
        if let Some(hash) = it["src"].as_str().and_then(|s| s.strip_prefix("blob:")).map(str::to_string) {
            let d: Option<(String,)> = sqlx::query_as("SELECT data FROM board_blobs WHERE board_id = ? AND hash = ?").bind(id).bind(hash).fetch_optional(db).await?;
            if let Some((d,)) = d {
                it["src"] = json!(d);
            }
        }
    }
    Ok(v.to_string())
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
    let items = &shelve_images(db, id, items).await?;
    if last.is_some() {
        let same: (bool,) = sqlx::query_as("SELECT items = ?2 FROM board_versions WHERE board_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1").bind(id).bind(items).fetch_one(db).await?;
        if same.0 {
            return Ok(false);
        }
    }
    sqlx::query("INSERT INTO board_versions (id, board_id, created_at, label, items, pages) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(super::new_id()).bind(id).bind(now).bind(label).bind(items).bind(pages).execute(db).await?;
    let rows: Vec<(String, i64, bool)> = sqlx::query_as("SELECT id, created_at, label != '' FROM board_versions WHERE board_id = ?").bind(id).fetch_all(db).await?;
    for gone in thin(&rows, now) {
        sqlx::query("DELETE FROM board_versions WHERE id = ?").bind(gone).execute(db).await?;
    }
    sqlx::query("DELETE FROM board_versions WHERE board_id = ?1 AND id NOT IN (SELECT id FROM board_versions WHERE board_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2)")
        .bind(id).bind(HISTORY_CAP).execute(db).await?;
    // Over the byte cap: drop the oldest until it fits, keeping the newest two.
    sqlx::query("DELETE FROM board_versions WHERE board_id = ?1 AND id IN (SELECT id FROM (SELECT id, SUM(length(items)) OVER (ORDER BY created_at DESC, rowid DESC) AS run, ROW_NUMBER() OVER (ORDER BY created_at DESC, rowid DESC) AS n FROM board_versions WHERE board_id = ?1) WHERE run > ?2 AND n > 2)")
        .bind(id).bind(HISTORY_BYTES).execute(db).await?;
    sqlx::query("DELETE FROM board_blobs WHERE board_id = ?1 AND NOT EXISTS (SELECT 1 FROM board_versions v WHERE v.board_id = ?1 AND instr(v.items, 'blob:' || hash) > 0)")
        .bind(id).execute(db).await?;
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
    let v: Option<(String, String)> = sqlx::query_as("SELECT items, pages FROM board_versions WHERE id = ? AND board_id = ?").bind(version_id).bind(id).fetch_optional(db).await?;
    let (items, pages) = v.ok_or_else(|| AppError::NotFound(format!("version {version_id} of board {id}")))?;
    let items = unshelve_images(db, id, &items).await?;
    if crate::remote::share::board_shared(db, id).await { fits_shared(items.len())?; }
    let cur: (String, String) = sqlx::query_as("SELECT items, pages FROM boards WHERE id = ?").bind(id).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("board {id}")))?;
    snapshot(db, id, "Before a restore", &cur.0, &cur.1, true).await?;
    sqlx::query("UPDATE boards SET items = ?, pages = ?, updated_at = ? WHERE id = ?").bind(items).bind(pages).bind(super::now_ts()).bind(id).execute(db).await?;
    get(db, id).await
}

/// A version as a new board beside this one (the original's "Open as a new board"): the version's items and pages, with
/// this board's project, paper, colour, touch, pressure, unit and scale. The board itself is left as it is.
pub async fn copy_version(db: &SqlitePool, id: &str, version_id: &str, title: Option<&str>) -> AppResult<Board> {
    let v: Option<(String, String)> = sqlx::query_as("SELECT items, pages FROM board_versions WHERE id = ? AND board_id = ?").bind(version_id).bind(id).fetch_optional(db).await?;
    let (items, pages) = v.ok_or_else(|| AppError::NotFound(format!("version {version_id} of board {id}")))?;
    let items = unshelve_images(db, id, &items).await?;
    let b = get(db, id).await?;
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
    create(db, &json!({ "title": format!("{} (copy)", b.title.chars().take(190).collect::<String>()), "items": items, "pages": b.pages, "paper": b.paper, "paperColor": b.paper_color, "touch": b.touch, "pressure": b.pressure, "unit": b.unit, "scale": b.scale })).await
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
    let mut items = b.items.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    for i in items.iter_mut() { if let Some(o) = i.as_object_mut() { o.remove("at"); } }
    update(db, id, &json!({ "items": items })).await
}

pub async fn delete(db: &SqlitePool, id: &str) -> AppResult<()> {
    // The room chat of a shared board goes with it (its shares and guests cascade); the share rows cascade from the board, so read them first.
    let rooms: Vec<String> = sqlx::query_scalar("SELECT DISTINCT chat_id FROM chat_shares WHERE board_id = ?1").bind(id).fetch_all(db).await?;
    let joined = crate::remote::joined::get(db, id).await.is_some();
    let done = sqlx::query("DELETE FROM boards WHERE id = ?").bind(id).execute(db).await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("board {id}")));
    }
    // Leaving a joined board: its token is forgotten here; the host is not told or touched (it lists the guest until it removes it).
    if joined {
        crate::remote::joined::forget(db, id).await;
    }
    // Its notebooks go with it (cascade); their to-dos would still fire and open a board that is gone.
    sqlx::query("DELETE FROM reminders_fired WHERE reminder_id IN (SELECT id FROM reminders WHERE board_id = ?1)").bind(id).execute(db).await?;
    sqlx::query("DELETE FROM reminders WHERE board_id = ?1").bind(id).execute(db).await?;
    for chat in rooms {
        sqlx::query("DELETE FROM chats WHERE id = ?1").bind(&chat).execute(db).await?;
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

#[tauri::command]
pub async fn list_boards(state: State<'_, AppState>, project_id: Option<String>) -> AppResult<Vec<Board>> {
    list(&state.db, project_id.as_deref()).await
}

#[tauri::command]
pub async fn get_board(state: State<'_, AppState>, board_id: String, since: Option<i64>, of: Option<u64>) -> AppResult<BoardRead> {
    read(&state.db, &board_id, since, of, false).await // the window reads items, never strokes
}

#[tauri::command]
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

#[tauri::command]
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
    source: Option<String>,
) -> AppResult<Board> {
    // The same keys the HTTP route takes, so the browser mapping sends one body for both.
    let patch = json!({ "title": title, "items": items, "itemsDelta": items_delta, "itemsOf": items_of, "paper": paper, "paperColor": paper_color, "touch": touch, "pressure": pressure, "unit": unit, "scale": scale, "pages": pages, "baseRev": base_rev });
    let patch = Value::Object(patch.as_object().unwrap().iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect());
    let b = update(&state.db, &board_id, &patch).await?;
    announce(&app, &b.id, false, source.as_deref());
    Ok(b)
}

/// `update_board` with its arguments as one JSON body, written out by the window beforehand (src/lib/tauri.ts
/// updateBoardWritten): a save of many changed items, which the window would otherwise write out again in one go.
#[tauri::command]
pub async fn update_board_json(app: AppHandle, state: State<'_, AppState>, request: tauri::ipc::Request<'_>) -> AppResult<Board> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err(AppError::Invalid("send the save as JSON bytes".into())) };
    let mut body: Value = serde_json::from_slice(bytes).map_err(|e| AppError::Invalid(format!("the save is not JSON: {e}")))?;
    let o = body.as_object_mut().ok_or_else(|| AppError::Invalid("the save is a JSON object".into()))?;
    let id = o.remove("boardId").and_then(|v| v.as_str().map(str::to_string)).ok_or_else(|| AppError::Invalid("the save names its boardId".into()))?;
    let source = o.remove("source").and_then(|v| v.as_str().map(str::to_string));
    let b = update(&state.db, &id, &body).await?;
    announce(&app, &b.id, false, source.as_deref());
    Ok(b)
}

#[tauri::command]
pub async fn list_board_versions(state: State<'_, AppState>, board_id: String) -> AppResult<Vec<Value>> {
    list_versions(&state.db, &board_id).await
}

#[tauri::command]
pub async fn save_board_version(state: State<'_, AppState>, board_id: String, label: Option<String>) -> AppResult<Value> {
    save_version(&state.db, &board_id, label.as_deref().unwrap_or("")).await
}

#[tauri::command]
pub async fn restore_board_version(app: AppHandle, state: State<'_, AppState>, board_id: String, version_id: String) -> AppResult<Board> {
    let b = restore_version(&state.db, &board_id, &version_id).await?;
    announce(&app, &board_id, false, None);
    Ok(b)
}

#[tauri::command]
pub async fn copy_joined_board(app: AppHandle, state: State<'_, AppState>, board_id: String) -> AppResult<Board> {
    let b = copy_joined(&state.db, &board_id).await?;
    announce(&app, &b.id, false, None);
    Ok(b)
}

#[tauri::command]
pub async fn copy_board_version(app: AppHandle, state: State<'_, AppState>, board_id: String, version_id: String, title: Option<String>) -> AppResult<Board> {
    let b = copy_version(&state.db, &board_id, &version_id, title.as_deref()).await?;
    announce(&app, &b.id, false, None);
    Ok(b)
}

#[tauri::command]
pub async fn get_board_audio(state: State<'_, AppState>, board_id: String) -> AppResult<Value> {
    get_audio(&state.db, &board_id).await
}

#[tauri::command]
pub async fn set_board_audio(app: AppHandle, state: State<'_, AppState>, board_id: String, src: String, ms: i64, events: Option<Value>, source: Option<String>) -> AppResult<Board> {
    let b = set_audio(&state.db, &board_id, &json!({ "src": src, "ms": ms, "events": events })).await?;
    announce(&app, &board_id, false, source.as_deref());
    Ok(b)
}

#[tauri::command]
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
    let b = get(db, id).await?;
    let mut items: Vec<Value> = b.items.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let at = items.iter().position(|i| i["id"].as_str() == Some(root))
        .or_else(|| root.trim_start_matches('#').parse::<usize>().ok().filter(|n| *n < items.len()))
        .ok_or_else(|| AppError::Invalid(format!("no item {root} on this board; give an item's id or its number from board_read")))?;
    if items[at]["id"].as_str().is_none() {
        items[at]["id"] = json!(new_id());
    }
    let moved = tree_layout(&mut items, at, direction == "right");
    let b = update(db, id, &json!({ "items": items })).await?;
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

/// Put pages of a PDF on a board as pictures to write over. `pages` is a spec like "3" or "1-4,9" (default "1").
/// `{board, placed, pageCount, truncated}`. The window rasterizes them (see `pdf_bridge`), so one has to be open.
pub async fn place_pdf(app: &AppHandle, db: &SqlitePool, id: &str, path: &str, pages: &str, page: usize) -> AppResult<Value> {
    pdf_path(path)?;
    let page = page_in(db, id, page).await?;
    let p = std::path::Path::new(path);
    let board = get(db, id).await?;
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
    let mut all: Vec<Value> = board.items.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let ids = crate::tools::boards::page_ids(&board.pages);
    let here: Vec<Value> = all.iter().filter(|i| crate::tools::boards::page_of(i, &ids) == page).cloned().collect();
    let mut placed = page_items(&here, &got.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>());
    for (it, (n, _)) in placed.iter_mut().zip(&got) {
        it["pdf"] = json!(path); // so the window can draw the page sharper when zoomed
        it["pn"] = json!(n);
    }
    crate::tools::boards::tag_page(&mut placed, &ids, page);
    all.extend(placed);
    let b = update(db, id, &json!({ "items": all })).await?;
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

#[tauri::command]
pub async fn import_dpo_board(app: AppHandle, state: State<'_, AppState>, path: String, project_id: Option<String>) -> AppResult<Value> {
    let out = import_dpo(&state.db, &path, project_id.as_deref()).await?;
    announce(&app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok(out)
}

#[tauri::command]
pub async fn add_pdf_pages(app: AppHandle, state: State<'_, AppState>, board_id: String, path: String, pages: Option<String>, page: Option<usize>) -> AppResult<Value> {
    let out = place_pdf(&app, &state.db, &board_id, &path, pages.as_deref().unwrap_or("1"), page.unwrap_or(0)).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

#[tauri::command]
pub async fn add_flowchart(app: AppHandle, state: State<'_, AppState>, board_id: String, mermaid: String, page: Option<usize>) -> AppResult<Value> {
    let out = flowchart(&state.db, &board_id, &mermaid, page.unwrap_or(0)).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

/// The units calculator: `text` is a worksheet, a sum a line; answers `{lines: [{src, out, err?}]}`.
#[tauri::command]
pub async fn calc_text(text: String) -> AppResult<Value> {
    Ok(json!({ "lines": crate::calc::lines(&text) }))
}

#[tauri::command]
pub async fn layout_board_tree(app: AppHandle, state: State<'_, AppState>, board_id: String, root: String, direction: Option<String>) -> AppResult<Value> {
    let out = layout_tree(&state.db, &board_id, &root, direction.as_deref().unwrap_or("down")).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

#[tauri::command]
pub async fn delete_board(app: AppHandle, state: State<'_, AppState>, board_id: String) -> AppResult<()> {
    delete(&state.db, &board_id).await?;
    announce(&app, &board_id, true, None);
    Ok(())
}

#[cfg(test)]
mod tests {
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
        let size = serde_json::to_value(view(&pool, &b.id, false).await.unwrap()).unwrap()["size"].clone();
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
        let mut whole = serde_json::to_value(view(&pool, &b.id, true).await.unwrap()).unwrap();
        let size = whole.as_object_mut().unwrap().remove("size").unwrap();
        assert_eq!((size["bytes"].as_u64(), size["pictures"].as_u64(), size["recordings"].as_u64()), (Some(items.to_string().len() as u64), Some(0), Some(0)));
        assert_eq!(size["ink"], size["bytes"], "no pictures: all of it is ink");
        assert_eq!(whole, full, "the same, strokes and all");
        let lean = serde_json::to_value(view(&pool, &b.id, false).await.unwrap()).unwrap();
        assert!(lean.get("strokes").is_none());
        assert_eq!(lean["items"], full["items"]);
        sqlx::query("UPDATE boards SET items = 'not json'").execute(&pool).await.unwrap();
        assert_eq!(serde_json::to_value(view(&pool, &b.id, true).await.unwrap()).unwrap()["items"], json!([]), "unreadable reads as empty");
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

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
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
    async fn history_stops_at_a_total_size_and_keeps_the_newest() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "Big", "items": [{ "t": "text", "x": 0, "y": 0, "s": "now", "c": "ink", "size": 16 }] })).await.unwrap();
        for t in 1..=3 {
            // named, so thinning by age keeps them and only the size cap is tried
            sqlx::query("INSERT INTO board_versions (id, board_id, created_at, label, items) VALUES (?, ?, ?, 'old', '[' || char(34) || replace(hex(zeroblob(8000000)), '0', 'a') || char(34) || ']')").bind(format!("v{t}")).bind(&b.id).bind(t).execute(&pool).await.unwrap();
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
        assert!(pdf_path("/tmp/Notes.PDF").is_ok());
        for bad in ["notes.pdf", "/tmp/x.txt", ""] {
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
}
