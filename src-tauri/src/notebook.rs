//! Meeting notebook, phase 1 (docs/NOTEBOOK.md, docs/designs/notebook.md).
//!
//! Record on the computer (or import an audio file) → transcript in slices of about 30 s,
//! each with timestamps → who spoke (`diarise`) → a write-up from the model (summary,
//! decisions, to-dos) placed on the notebook's board → the to-dos as reminders. The audio
//! is kept as a 16 kHz mono WAV in `<data>/notebooks/<id>.wav`, seekable from each line,
//! until "delete audio, keep notes".
//!
//! Transcription goes to the computer's own whisper unless a provider is picked
//! (`notebookSttProviderId`). Speaker names are stored apart from the transcript
//! (`speakers`), so naming "Speaker 1" once renames every line, the write-up and the
//! reminders.

use crate::commands::{boards, new_id, now_ts};
use crate::diarise;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

const RATE: usize = crate::audio::WHISPER_SAMPLE_RATE as usize;
/// Slices are about this long, cut at the quietest moment near it.
const SLICE_MS: usize = 30_000;
/// Lines by one speaker this close together read as one.
const JOIN_GAP_MS: i64 = 1_500;
/// The longest transcript sent for the write-up (the start and end are kept).
/// shortcut: a longer meeting is cut in the middle; summarise it in parts when hour-long meetings are common.
const MAX_PROMPT_CHARS: usize = 120_000;
/// The biggest audio file taken.
const MAX_AUDIO_BYTES: usize = 400 * 1024 * 1024;

pub const SUMMARY_PAGE: &str = "nb-summary";
pub const TRANSCRIPT_PAGE: &str = "nb-transcript";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Seg {
    pub start: i64,
    pub end: i64,
    #[serde(default)]
    pub speaker: usize,
    pub text: String,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    board_id: String,
    title: String,
    status: String,
    progress: String,
    error: Option<String>,
    has_audio: bool,
    audio_ms: i64,
    segments: String,
    speakers: String,
    summary: Option<String>,
    created_at: i64,
    updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notebook {
    pub id: String,
    pub board_id: String,
    pub title: String,
    /// new | recording | transcribing | summarising | ready | failed
    pub status: String,
    pub progress: String,
    pub error: Option<String>,
    pub has_audio: bool,
    pub audio_ms: i64,
    pub segments: Vec<Seg>,
    /// Names given to speakers: {"0": "Ana"}; the rest read "Speaker N".
    pub speakers: Value,
    /// {summary, decisions: [..], todos: [{text, who?, due?}]}, with names in place.
    pub summary: Option<Value>,
    /// The transcript as read: one speaker's run of segments joined, with names.
    pub lines: Vec<Value>,
    /// How many speakers were heard.
    pub speaker_count: usize,
    pub created_at: i64,
    pub updated_at: i64,
}

fn view(r: Row) -> Notebook {
    let segments: Vec<Seg> = serde_json::from_str(&r.segments).unwrap_or_default();
    let speakers: Value = serde_json::from_str(&r.speakers).unwrap_or_else(|_| json!({}));
    let summary = r.summary.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()).map(|s| named_value(&s, &speakers));
    let lines = lines(&segments).iter().map(|l| json!({ "start": l.start, "end": l.end, "speaker": l.speaker, "name": label(l.speaker, &speakers), "text": l.text })).collect();
    Notebook {
        id: r.id,
        board_id: r.board_id,
        title: r.title,
        status: r.status,
        progress: r.progress,
        error: r.error,
        has_audio: r.has_audio,
        audio_ms: r.audio_ms,
        speaker_count: segments.iter().map(|s| s.speaker + 1).max().unwrap_or(0),
        segments,
        speakers,
        summary,
        lines,
        created_at: r.created_at,
        updated_at: r.updated_at,
    }
}

// ─── Pure parts (tested below) ───────────────────────────────────────────────

/// "Speaker 1" for speaker 0, unless named.
pub fn label(speaker: usize, names: &Value) -> String {
    names.get(speaker.to_string()).and_then(Value::as_str).filter(|n| !n.trim().is_empty()).map_or_else(|| format!("Speaker {}", speaker + 1), |n| n.trim().to_string())
}

/// `text` with every "Speaker N" that has a name replaced by it (Speaker 10 before Speaker 1).
pub fn named(text: &str, names: &Value) -> String {
    let mut ids: Vec<usize> = names.as_object().into_iter().flatten().filter_map(|(k, _)| k.parse().ok()).collect();
    ids.sort_by(|a, b| b.cmp(a));
    ids.iter().fold(text.to_string(), |t, &i| t.replace(&format!("Speaker {}", i + 1), &label(i, names)))
}

fn named_value(v: &Value, names: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(named(s, names)),
        Value::Array(a) => Value::Array(a.iter().map(|x| named_value(x, names)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), named_value(x, names))).collect()),
        x => x.clone(),
    }
}

/// Where to cut `samples` into slices of about `every` samples: the quietest 100 ms within
/// 5 s of each mark, so a word is not cut in half. Answers the slice bounds, 0 to len.
pub fn cut_points(samples: &[f32], every: usize) -> Vec<usize> {
    let win = RATE / 10;
    let reach = RATE * 5;
    let mut cuts = vec![0];
    let mut mark = every;
    while mark + reach < samples.len() {
        let lo = (mark - reach.min(mark)).max(cuts.last().unwrap() + win);
        let best = (lo..mark + reach).step_by(win / 2).min_by(|a, b| {
            let e = |s: usize| samples[s..(s + win).min(samples.len())].iter().map(|v| v * v).sum::<f32>();
            e(*a).total_cmp(&e(*b))
        });
        let c = best.map_or(mark, |b| b + win / 2);
        cuts.push(c);
        mark = c + every;
    }
    cuts.push(samples.len());
    cuts
}

/// Whisper's segments for one slice, moved to where the slice starts (ms), without the
/// markers it writes for silence or music.
pub fn place_segments(segs: &[crate::stt_api::TranscriptSegment], offset_ms: i64, slice_ms: i64) -> Vec<Seg> {
    let noise = regex::Regex::new(r"^[\[(][^\])]*[\])]$").unwrap();
    segs.iter()
        .filter_map(|s| {
            let text = s.text.trim();
            if text.is_empty() || noise.is_match(text) { return None; }
            let start = offset_ms + ((s.start * 1000.0) as i64).clamp(0, slice_ms);
            let end = offset_ms + ((s.end * 1000.0) as i64).clamp(0, slice_ms);
            Some(Seg { start, end: end.max(start), speaker: 0, text: text.to_string() })
        })
        .collect()
}

/// The transcript as read: consecutive segments by one speaker, less than `JOIN_GAP_MS` apart, are one line.
pub fn lines(segs: &[Seg]) -> Vec<Seg> {
    let mut out: Vec<Seg> = vec![];
    for s in segs {
        match out.last_mut() {
            Some(l) if l.speaker == s.speaker && s.start - l.end <= JOIN_GAP_MS => {
                l.end = l.end.max(s.end);
                l.text = format!("{} {}", l.text, s.text);
            }
            _ => out.push(s.clone()),
        }
    }
    out
}

pub fn clock(ms: i64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The model's write-up, read leniently (a code fence or words around the JSON are fine), as
/// {summary, decisions: [string], todos: [{text, who?, due?}]}.
pub fn parse_summary(reply: &str) -> Option<Value> {
    let reply = crate::project_setup::after_thinking(reply);
    let (a, b) = (reply.find('{')?, reply.rfind('}')?);
    let v: Value = serde_json::from_str(reply.get(a..=b)?).ok()?;
    let strs = |k: &str| v[k].as_array().into_iter().flatten().filter_map(|x| x.as_str().or_else(|| x["text"].as_str())).map(str::trim).filter(|s| !s.is_empty()).map(Value::from).collect::<Vec<_>>();
    let opt = |x: &Value, k: &str| x[k].as_str().map(str::trim).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null")).map(Value::from).unwrap_or(Value::Null);
    let todos: Vec<Value> = v["todos"].as_array().into_iter().flatten().filter_map(|t| {
        let text = t.as_str().or_else(|| t["text"].as_str()).map(str::trim).filter(|s| !s.is_empty())?;
        Some(json!({ "text": text, "who": opt(t, "who"), "due": opt(t, "due") }))
    }).collect();
    let summary = v["summary"].as_str().unwrap_or("").trim().to_string();
    (!summary.is_empty() || !todos.is_empty() || !strs("decisions").is_empty()).then(|| json!({ "summary": summary, "decisions": strs("decisions"), "todos": todos }))
}

fn wrap(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut len = 0;
    for w in text.split_whitespace() {
        if len > 0 && len + 1 + w.chars().count() > width { out.push('\n'); len = 0; } else if len > 0 { out.push(' '); len += 1; }
        out.push_str(w);
        len += w.chars().count();
    }
    out
}

/// The notebook's items for its two pages, each marked `nb` with its id so a redraw replaces only them.
pub fn board_items(id: &str, title: &str, created_at: i64, segs: &[Seg], summary: Option<&Value>, names: &Value) -> Vec<Value> {
    let mut items = vec![];
    let mut text = |pg: &str, x: f64, y: f64, s: String, size: f64| items.push(json!({ "t": "text", "nb": id, "pg": pg, "x": x, "y": y, "s": s, "c": "ink", "size": size }));
    let when = chrono::DateTime::from_timestamp_millis(created_at).map(|t| t.with_timezone(&chrono::Local).format("%a %-d %b %Y, %H:%M").to_string()).unwrap_or_default();
    text(SUMMARY_PAGE, 0.0, 0.0, title.to_string(), 30.0);
    text(SUMMARY_PAGE, 0.0, 44.0, when, 15.0);
    let mut y = 90.0;
    let mut notes: Vec<Value> = vec![];
    if let Some(s) = summary.map(|s| named_value(s, names)) {
        let body = wrap(s["summary"].as_str().unwrap_or(""), 90);
        if !body.is_empty() {
            let n = body.lines().count() as f64;
            text(SUMMARY_PAGE, 0.0, y, body, 17.0);
            y += n * 24.0 + 30.0;
        }
        for (heading, key, bg) in [("Decisions", "decisions", "#bbf7d0"), ("To-dos", "todos", "#fed7aa")] {
            let list = s[key].as_array().cloned().unwrap_or_default();
            if list.is_empty() { continue; }
            text(SUMMARY_PAGE, 0.0, y, heading.into(), 22.0);
            y += 40.0;
            let mut row_h: f64 = 0.0;
            for (i, it) in list.iter().enumerate() {
                let mut s = it.as_str().map(str::to_string).unwrap_or_else(|| it["text"].as_str().unwrap_or("").to_string());
                let meta: Vec<&str> = [it["who"].as_str(), it["due"].as_str()].into_iter().flatten().collect();
                if !meta.is_empty() { s = format!("{s}\n— {}", meta.join(", ")); }
                let s = s.split('\n').map(|l| wrap(l, 30)).collect::<Vec<_>>().join("\n");
                let h = (s.lines().count() as f64 * 20.0 + 24.0).max(80.0);
                let (col, x) = (i % 3, (i % 3) as f64 * 290.0);
                if col == 0 && i > 0 { y += row_h + 20.0; row_h = 0.0; }
                row_h = row_h.max(h);
                notes.push(json!({ "t": "note", "nb": id, "pg": SUMMARY_PAGE, "x": x, "y": y, "w": 270, "h": h, "s": s, "bg": bg }));
            }
            y += row_h + 40.0;
        }
    }
    let mut ty = 0.0;
    text(TRANSCRIPT_PAGE, 0.0, ty, format!("Transcript · {title}"), 24.0);
    ty += 50.0;
    for l in lines(segs) {
        let s = wrap(&format!("{} {}: {}", clock(l.start), label(l.speaker, names), l.text), 100);
        let n = s.lines().count() as f64;
        text(TRANSCRIPT_PAGE, 0.0, ty, s, 16.0);
        ty += n * 22.0 + 12.0;
    }
    items.extend(notes);
    // Ids, so an Everything hit (it cites an item id) opens at the line, not the board's top.
    for (n, it) in items.iter_mut().enumerate() {
        it["id"] = json!(format!("{id}-{n}"));
        // Clear of the board's tool rail and the notebook panel, which sit over the view's top-left corner.
        it["x"] = json!(it["x"].as_f64().unwrap_or(0.0) + ORIGIN.0);
        it["y"] = json!(it["y"].as_f64().unwrap_or(0.0) + ORIGIN.1);
    }
    items
}

/// Where the write-up and transcript start on their pages (board units = px at 100%).
const ORIGIN: (f64, f64) = (80.0, 180.0);

// ─── Store ───────────────────────────────────────────────────────────────────

const COLS: &str = "id, board_id, title, status, progress, error, has_audio, audio_ms, segments, speakers, summary, created_at, updated_at";

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Notebook> {
    let r: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM notebooks WHERE id = ?")).bind(id).fetch_optional(db).await?;
    r.map(view).ok_or_else(|| AppError::NotFound(format!("notebook {id}")))
}

pub async fn list(db: &SqlitePool, board_id: Option<&str>) -> AppResult<Vec<Notebook>> {
    let rows: Vec<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM notebooks WHERE ?1 IS NULL OR board_id = ?1 ORDER BY created_at DESC")).bind(board_id).fetch_all(db).await?;
    Ok(rows.into_iter().map(view).collect())
}

fn audio_path(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join("notebooks").join(format!("{id}.wav"))
}

fn announce(app: &AppHandle, nb: &Notebook) {
    let _ = app.emit("notebooks-changed", json!({ "id": nb.id, "boardId": nb.board_id, "status": nb.status }));
}

async fn set_status(app: &AppHandle, id: &str, status: &str, progress: &str, error: Option<&str>) -> AppResult<Notebook> {
    let db = &app.state::<AppState>().db;
    sqlx::query("UPDATE notebooks SET status = ?1, progress = ?2, error = ?3, updated_at = ?4 WHERE id = ?5").bind(status).bind(progress).bind(error).bind(now_ts()).bind(id).execute(db).await?;
    let nb = get(db, id).await?;
    announce(app, &nb);
    Ok(nb)
}

/// The notebook's two pages on its board, added after any it has.
fn with_pages(pages: &Value) -> Value {
    let mut p = pages.as_array().cloned().unwrap_or_default();
    if p.is_empty() { p.push(json!({ "id": "p1", "name": "" })); }
    for (id, name) in [(SUMMARY_PAGE, "Summary"), (TRANSCRIPT_PAGE, "Transcript")] {
        if !p.iter().any(|x| x["id"] == id) { p.push(json!({ "id": id, "name": name })); }
    }
    Value::Array(p)
}

/// `{title?, boardId?, projectId?}`: a notebook on that board (one a board; asking again answers the one it has),
/// or on a new board of its own whose first page is the write-up.
pub async fn create(app: &AppHandle, v: &Value) -> AppResult<Notebook> {
    let db = &app.state::<AppState>().db;
    let title = v["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
        .unwrap_or_else(|| format!("Notebook {}", chrono::Local::now().format("%-d %b %H:%M")));
    let board = match v["boardId"].as_str().filter(|b| !b.is_empty()) {
        Some(b) => {
            if let Some(nb) = list(db, Some(b)).await?.into_iter().next() { return Ok(nb); }
            let board = boards::get(db, b).await?;
            boards::update(db, b, &json!({ "pages": with_pages(&board.pages) })).await?
        }
        None => boards::create(db, &json!({ "title": title, "projectId": v["projectId"], "pages": [{ "id": SUMMARY_PAGE, "name": "Summary" }, { "id": TRANSCRIPT_PAGE, "name": "Transcript" }] })).await?,
    };
    let (id, now) = (new_id(), now_ts());
    sqlx::query("INSERT INTO notebooks (id, board_id, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)").bind(&id).bind(&board.id).bind(&title).bind(now).execute(db).await?;
    render(app, &id).await?;
    let nb = get(db, &id).await?;
    announce(app, &nb);
    Ok(nb)
}

/// Redraw the notebook's items on its board, keeping everything else there.
async fn render(app: &AppHandle, id: &str) -> AppResult<()> {
    let db = &app.state::<AppState>().db;
    let nb = get(db, id).await?;
    let raw: Option<String> = sqlx::query_scalar("SELECT summary FROM notebooks WHERE id = ?").bind(id).fetch_one(db).await?;
    let summary = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let board = boards::get(db, &nb.board_id).await?;
    let mut items: Vec<Value> = board.items.and_then(|i| i.as_array().cloned()).unwrap_or_default();
    items.retain(|i| i["nb"] != id);
    items.extend(board_items(id, &nb.title, nb.created_at, &nb.segments, summary.as_ref(), &nb.speakers));
    boards::update(db, &nb.board_id, &json!({ "items": items, "pages": with_pages(&board.pages) })).await?;
    boards::announce(app, &nb.board_id, false, None);
    Ok(())
}

/// Any of `{title, speakers: {"0": "Ana"}}`. A name applies to every line, the write-up, the
/// board and the reminders; an empty name gives "Speaker N" back.
pub async fn update(app: &AppHandle, id: &str, v: &Value) -> AppResult<Notebook> {
    let db = &app.state::<AppState>().db;
    let before = get(db, id).await?;
    if let Some(t) = v.get("title").and_then(Value::as_str) {
        let t = t.trim();
        if t.is_empty() { return Err(AppError::Invalid("a notebook needs a title".into())); }
        sqlx::query("UPDATE notebooks SET title = ? WHERE id = ?").bind(t.chars().take(200).collect::<String>()).bind(id).execute(db).await?;
    }
    if let Some(given) = v.get("speakers").filter(|s| !s.is_null()) {
        let given = given.as_object().ok_or_else(|| AppError::Invalid("speakers must be {\"0\": \"a name\"}, by speaker number from 0".into()))?;
        let mut names = before.speakers.as_object().cloned().unwrap_or_default();
        for (k, n) in given {
            if k.parse::<usize>().is_err() { return Err(AppError::Invalid(format!("speaker {k} is not a number (0 is Speaker 1)"))); }
            match n.as_str().map(str::trim) {
                Some(n) if !n.is_empty() => { names.insert(k.clone(), json!(n.chars().take(60).collect::<String>())); }
                _ => { names.remove(k); }
            }
        }
        let names = Value::Object(names);
        sqlx::query("UPDATE notebooks SET speakers = ? WHERE id = ?").bind(names.to_string()).bind(id).execute(db).await?;
        // Reminders carry the name in their words: swap the old one for the new.
        for (k, _) in given {
            let i: usize = k.parse().unwrap_or(0);
            let (old, new) = (label(i, &before.speakers), label(i, &names));
            if old == new { continue; }
            for r in crate::reminders::list(db, Some(id), false).await? {
                let (t, b) = (r.title.replace(&old, &new), r.body.replace(&old, &new));
                if t != r.title || b != r.body {
                    crate::reminders::update(db, &r.id, &json!({ "title": t, "body": b })).await?;
                }
            }
        }
    }
    sqlx::query("UPDATE notebooks SET updated_at = ? WHERE id = ?").bind(now_ts()).bind(id).execute(db).await?;
    render(app, id).await?;
    let nb = get(db, id).await?;
    announce(app, &nb);
    Ok(nb)
}

/// The notebook and its audio go; its board (with the notes) and done reminders stay.
pub async fn delete(app: &AppHandle, id: &str) -> AppResult<()> {
    let st = app.state::<AppState>();
    let nb = get(&st.db, id).await?;
    let _ = std::fs::remove_file(audio_path(&st.app_data_dir, id));
    sqlx::query("DELETE FROM reminders WHERE notebook_id = ? AND done = 0").bind(id).execute(&st.db).await?;
    sqlx::query("DELETE FROM notebooks WHERE id = ?").bind(id).execute(&st.db).await?;
    let _ = app.emit("notebooks-changed", json!({ "id": id, "boardId": nb.board_id, "deleted": true }));
    Ok(())
}

// ─── Audio ───────────────────────────────────────────────────────────────────

/// Any WAV, as 16 kHz mono samples.
fn decode_wav(bytes: &[u8]) -> AppResult<Vec<f32>> {
    let mut r = hound::WavReader::new(std::io::Cursor::new(bytes)).map_err(|e| AppError::Invalid(format!("not a WAV file this app can read: {e}")))?;
    let spec = r.spec();
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>(),
        hound::SampleFormat::Int => { let scale = (1i64 << (spec.bits_per_sample - 1)) as f32; r.samples::<i32>().map(|s| s.map(|v| v as f32 / scale)).collect::<Result<_, _>>() }
    }
    .map_err(|e| AppError::Invalid(format!("the WAV file is damaged: {e}")))?;
    let ch = spec.channels.max(1) as usize;
    let mono: Vec<f32> = raw.chunks(ch).map(|f| f.iter().sum::<f32>() / f.len() as f32).collect();
    Ok(crate::audio::resample_linear(&mono, spec.sample_rate, RATE as u32))
}

/// Keep `samples` as the notebook's audio, and start transcribing.
async fn keep_audio(app: &AppHandle, id: &str, samples: &[f32]) -> AppResult<Notebook> {
    if samples.len() < RATE / 2 { return Err(AppError::Invalid("the recording is shorter than half a second".into())); }
    let st = app.state::<AppState>();
    let path = audio_path(&st.app_data_dir, id);
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, crate::commands::voice::encode_wav(samples)?)?;
    let ms = (samples.len() * 1000 / RATE) as i64;
    sqlx::query("UPDATE notebooks SET has_audio = 1, audio_ms = ?1, segments = '[]', summary = NULL, updated_at = ?2 WHERE id = ?3").bind(ms).bind(now_ts()).bind(id).execute(&st.db).await?;
    start_processing(app, id).await
}

/// `{path}` (a file on this computer) or `{src: a data URL, name?}`. WAV is read here; other
/// formats need ffmpeg (as dictation's uploads do).
pub async fn set_audio(app: &AppHandle, id: &str, v: &Value) -> AppResult<Notebook> {
    get(&app.state::<AppState>().db, id).await?;
    let (bytes, name) = if let Some(p) = v["path"].as_str().filter(|p| !p.is_empty()) {
        let meta = std::fs::metadata(p).map_err(|e| AppError::Invalid(format!("could not read {p}: {e}")))?;
        if meta.len() as usize > MAX_AUDIO_BYTES { return Err(AppError::Invalid(format!("{p} is over {} MB", MAX_AUDIO_BYTES >> 20))); }
        (std::fs::read(p)?, Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or("audio.wav").to_string())
    } else if let Some(src) = v["src"].as_str() {
        let (head, data) = src.split_once(',').ok_or_else(|| AppError::Invalid("src must be a data URL (data:audio/wav;base64,…)".into()))?;
        let ext = head.strip_prefix("data:").and_then(|m| m.split(';').next()).map(|m| match m { "audio/webm" | "video/webm" => "webm", "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a", "audio/mpeg" => "mp3", "audio/ogg" => "ogg", "audio/flac" => "flac", "audio/aiff" | "audio/x-aiff" => "aiff", _ => "wav" }).unwrap_or("wav");
        let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| AppError::Invalid(format!("src is not base64: {e}")))?;
        (bytes, v["name"].as_str().map(str::to_string).unwrap_or_else(|| format!("audio.{ext}")))
    } else {
        return Err(AppError::Invalid("give the audio as {path} (a file on this computer) or {src} (a data URL)".into()));
    };
    let samples = match decode_wav(&bytes) {
        Ok(s) => s,
        Err(_) => {
            let p = crate::transcode::prepare_for_transcription(bytes, &name).await;
            decode_wav(&p.bytes).map_err(|_| AppError::Invalid(format!("{name}: only WAV can be read without ffmpeg{}", p.note.map(|n| format!(" ({n})")).unwrap_or_default())))?
        }
    };
    keep_audio(app, id, &samples).await
}

/// The kept audio as `{mime, ms, src (a data URL)}`, for the player.
pub async fn get_audio(app: &AppHandle, id: &str) -> AppResult<Value> {
    let st = app.state::<AppState>();
    let nb = get(&st.db, id).await?;
    let bytes = std::fs::read(audio_path(&st.app_data_dir, id)).map_err(|_| AppError::NotFound(format!("audio for notebook {id} (deleted, or never recorded)")))?;
    Ok(json!({ "mime": "audio/wav", "ms": nb.audio_ms, "src": format!("data:audio/wav;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)) }))
}

/// Delete the audio, keep the transcript, write-up, board and reminders.
pub async fn delete_audio(app: &AppHandle, id: &str) -> AppResult<Notebook> {
    let st = app.state::<AppState>();
    get(&st.db, id).await?;
    match std::fs::remove_file(audio_path(&st.app_data_dir, id)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    sqlx::query("UPDATE notebooks SET has_audio = 0, updated_at = ? WHERE id = ?").bind(now_ts()).bind(id).execute(&st.db).await?;
    let nb = get(&st.db, id).await?;
    announce(app, &nb);
    Ok(nb)
}

/// Audio files whose notebook is gone (its board was deleted) are removed at start.
pub fn sweep(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let st = app.state::<AppState>();
        let Ok(dir) = std::fs::read_dir(st.app_data_dir.join("notebooks")) else { return };
        let keep: HashSet<String> = sqlx::query_scalar("SELECT id FROM notebooks WHERE has_audio = 1").fetch_all(&st.db).await.unwrap_or_default().into_iter().collect();
        for f in dir.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "wav") && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| !keep.contains(s)) {
                let _ = std::fs::remove_file(p);
            }
        }
    });
}

// ─── Recording on this computer ──────────────────────────────────────────────

fn rec_key(id: &str) -> String { format!("notebook:{id}") }

/// Record from the computer's microphone (as dictation does) until `record_stop`.
pub async fn record_start(app: &AppHandle, id: &str, device: Option<String>) -> AppResult<Notebook> {
    let st = app.state::<AppState>();
    get(&st.db, id).await?;
    let mut sessions = st.voice_sessions.lock().await;
    if !sessions.is_empty() { return Err(AppError::Invalid("the microphone is already recording (dictation or another notebook)".into())); }
    let handle = tokio::task::spawn_blocking(move || crate::audio::start_capture(device)).await.map_err(|e| AppError::Other(format!("capture failed to start: {e}")))??;
    sessions.insert(rec_key(id), handle);
    drop(sessions);
    set_status(app, id, "recording", "", None).await
}

/// Stop recording, keep the audio, and transcribe it.
pub async fn record_stop(app: &AppHandle, id: &str) -> AppResult<Notebook> {
    let st = app.state::<AppState>();
    let handle = st.voice_sessions.lock().await.remove(&rec_key(id)).ok_or_else(|| AppError::NotFound(format!("notebook {id} is not recording")))?;
    let samples = tokio::task::spawn_blocking(move || crate::audio::stop_capture(handle)).await.map_err(|e| AppError::Other(format!("capture failed to stop: {e}")))??;
    keep_audio(app, id, &samples).await
}

/// Seconds recorded so far and the input level, while recording.
pub async fn record_level(app: &AppHandle, id: &str) -> f32 {
    app.state::<AppState>().voice_sessions.lock().await.get(&rec_key(id)).map_or(0.0, |h| h.level())
}

// ─── Transcribe, tell speakers apart, write up ───────────────────────────────

static RUNNING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Transcribe (again) in the background; the notebook's status says how far it is.
pub async fn start_processing(app: &AppHandle, id: &str) -> AppResult<Notebook> {
    let st = app.state::<AppState>();
    let nb = get(&st.db, id).await?;
    if !nb.has_audio { return Err(AppError::Invalid("there is no audio to transcribe: record or import some first".into())); }
    if !RUNNING.lock().unwrap().get_or_insert_with(HashSet::new).insert(id.to_string()) {
        return Ok(nb);
    }
    let nb = set_status(app, id, "transcribing", "", None).await?;
    let (app, id) = (app.clone(), id.to_string());
    tauri::async_runtime::spawn(async move {
        if let Err(e) = process(&app, &id).await {
            tracing::warn!("notebook {id} failed: {e}");
            let _ = set_status(&app, &id, "failed", "", Some(&e.to_string())).await;
        }
        RUNNING.lock().unwrap().get_or_insert_with(HashSet::new).remove(&id);
    });
    Ok(nb)
}

/// The transcriber: `notebookSttProviderId` if set, else this computer's whisper with
/// `notebookSttModel`, dictation's local model, or the first one downloaded.
async fn transcriber(st: &AppState) -> AppResult<(String, Option<String>, String, Option<String>)> {
    let set = |k: &'static str| async move { crate::limit_resume::app_setting(&st.db, k).await.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string) };
    let provider = set("notebookSttProviderId").await.unwrap_or_else(|| crate::local_stt::PROVIDER_ID.into());
    let local = provider == crate::local_stt::PROVIDER_ID;
    let mut model = set("notebookSttModel").await;
    if model.is_none() && set("sttProviderId").await.as_deref() == Some(&provider) { model = set("sttModel").await; }
    if model.is_none() && local {
        model = crate::local_stt::MODELS.iter().find(|m| crate::local_stt::installed(&st.app_data_dir, m.id)).map(|m| m.id.to_string());
    }
    let model = model.ok_or_else(|| AppError::Invalid(if local {
        "download a speech model first: Settings → Dictation → On this computer".into()
    } else {
        "pick the model the notebook transcribes with (notebookSttModel)".into()
    }))?;
    let gpu = crate::limit_resume::app_setting(&st.db, "sttLocalGpu").await.as_bool().unwrap_or(true);
    let (url, key) = crate::commands::voice::stt_endpoint(st, &provider, &model, gpu).await?;
    Ok((url, key, model, set("sttLanguage").await))
}

async fn save_segments(db: &SqlitePool, id: &str, segs: &[Seg]) -> AppResult<()> {
    sqlx::query("UPDATE notebooks SET segments = ?, updated_at = ? WHERE id = ?").bind(serde_json::to_string(segs)?).bind(now_ts()).bind(id).execute(db).await?;
    Ok(())
}

async fn process(app: &AppHandle, id: &str) -> AppResult<()> {
    let st = app.state::<AppState>();
    let db = &st.db;
    let bytes = std::fs::read(audio_path(&st.app_data_dir, id))?;
    let samples = decode_wav(&bytes)?;
    let (url, key, model, lang) = transcriber(&st).await?;
    let cuts = cut_points(&samples, RATE * SLICE_MS / 1000);
    let n = cuts.len() - 1;
    let mut segs: Vec<Seg> = vec![];
    for (i, w) in cuts.windows(2).enumerate() {
        set_status(app, id, "transcribing", &format!("part {} of {n}", i + 1), None).await?;
        let wav = crate::commands::voice::encode_wav(&samples[w[0]..w[1]])?;
        let (offset, len) = ((w[0] * 1000 / RATE) as i64, ((w[1] - w[0]) * 1000 / RATE) as i64);
        // A dropped part is tried again, not the whole recording.
        let mut tries = 0;
        let t = loop {
            match crate::stt_api::transcribe_via_provider(&st.http, &url, key.as_deref(), &model, wav.clone(), "notebook.wav", lang.as_deref(), true).await {
                Ok(t) => break t,
                Err(e) if tries < 2 => { tries += 1; tracing::warn!("notebook {id} part {} failed, trying again: {e}", i + 1); }
                Err(e) => return Err(AppError::Other(format!("transcribing part {} of {n} failed: {e}", i + 1))),
            }
        };
        let mut placed = place_segments(&t.segments, offset, len);
        if placed.is_empty() && t.segments.is_empty() && !t.text.trim().is_empty() {
            placed.push(Seg { start: offset, end: offset + len, speaker: 0, text: t.text.trim().to_string() });
        }
        segs.extend(placed);
        save_segments(db, id, &segs).await?; // words appear part by part
    }
    set_status(app, id, "transcribing", "telling speakers apart", None).await?;
    let prints: Vec<Option<Vec<f64>>> = segs.iter().map(|s| {
        let (a, b) = ((s.start as usize * RATE / 1000).min(samples.len()), (s.end as usize * RATE / 1000).min(samples.len()));
        diarise::voice_print(&samples[a..b])
    }).collect();
    for (s, who) in segs.iter_mut().zip(diarise::speakers_for(&prints)) { s.speaker = who; }
    save_segments(db, id, &segs).await?;
    render(app, id).await?;
    if segs.is_empty() {
        set_status(app, id, "ready", "", Some("no speech was heard")).await?;
        return Ok(());
    }
    set_status(app, id, "summarising", "writing up", None).await?;
    let nb = get(db, id).await?;
    let note = match summarise(&st, &nb.title, &segs).await {
        Ok(s) => {
            sqlx::query("UPDATE notebooks SET summary = ? WHERE id = ?").bind(s.to_string()).bind(id).execute(db).await?;
            let todos: Vec<Value> = named_value(&s, &nb.speakers)["todos"].as_array().cloned().unwrap_or_default();
            crate::reminders::from_todos(db, id, &nb.board_id, &nb.title, &todos).await?;
            None
        }
        Err(e) => Some(format!("the transcript is done; the write-up failed: {e}")),
    };
    render(app, id).await?;
    set_status(app, id, "ready", "", note.as_deref()).await?;
    Ok(())
}

/// The write-up, from the base zone's model.
async fn summarise(st: &AppState, title: &str, segs: &[Seg]) -> AppResult<Value> {
    let mut transcript = lines(segs).iter().map(|l| format!("[{}] Speaker {}: {}", clock(l.start), l.speaker + 1, l.text)).collect::<Vec<_>>().join("\n");
    if transcript.len() > MAX_PROMPT_CHARS {
        let chars: Vec<char> = transcript.chars().collect();
        let half = MAX_PROMPT_CHARS / 2;
        transcript = format!("{}\n[… the middle of the meeting is left out …]\n{}", chars[..half].iter().collect::<String>(), chars[chars.len().saturating_sub(half)..].iter().collect::<String>());
    }
    let today = chrono::Local::now().format("%A %Y-%m-%d");
    let prompt = format!(
        "You are the meeting notebook's note-taker. Today is {today}. Below is the transcript of \"{title}\", one line per turn, \
with the time and the speaker (\"Speaker 1\", \"Speaker 2\"… unless the transcript shows their names).\n\n\
Answer with ONLY a JSON object, no other words:\n\
{{\"summary\": \"3 to 6 sentences: what it was about and where it ended up\",\n \"decisions\": [\"each thing that was decided, one short sentence each\"],\n \
\"todos\": [{{\"text\": \"the action, starting with a verb\", \"who\": \"Speaker N or a name, or null\", \"due\": \"YYYY-MM-DD or YYYY-MM-DDTHH:MM if a day or time was said (work out words like Friday from today), else null\"}}]}}\n\
Use empty lists when there are none. Refer to people as the transcript does.\n\nTranscript:\n{transcript}"
    );
    let reply = crate::project_setup::complete(&st.db, &st.http, None, prompt, 2048).await?;
    parse_summary(&reply).ok_or_else(|| AppError::Other(format!("the model's answer was not the write-up asked for: {}", reply.chars().take(200).collect::<String>())))
}

// ─── Commands (the window); the same bodies as the HTTP routes ───────────────

fn obj(pairs: &[(&str, Value)]) -> Value {
    Value::Object(pairs.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.to_string(), v.clone())).collect())
}

#[tauri::command]
pub async fn list_notebooks(state: tauri::State<'_, AppState>, board_id: Option<String>) -> AppResult<Vec<Notebook>> {
    list(&state.db, board_id.as_deref()).await
}

#[tauri::command]
pub async fn get_notebook(state: tauri::State<'_, AppState>, notebook_id: String) -> AppResult<Notebook> {
    get(&state.db, &notebook_id).await
}

#[tauri::command]
pub async fn create_notebook(app: AppHandle, title: Option<String>, board_id: Option<String>, project_id: Option<String>) -> AppResult<Notebook> {
    create(&app, &obj(&[("title", json!(title)), ("boardId", json!(board_id)), ("projectId", json!(project_id))])).await
}

#[tauri::command]
pub async fn update_notebook(app: AppHandle, notebook_id: String, title: Option<String>, speakers: Option<Value>) -> AppResult<Notebook> {
    update(&app, &notebook_id, &obj(&[("title", json!(title)), ("speakers", speakers.unwrap_or(Value::Null))])).await
}

#[tauri::command]
pub async fn delete_notebook(app: AppHandle, notebook_id: String) -> AppResult<()> {
    delete(&app, &notebook_id).await
}

#[tauri::command]
pub async fn set_notebook_audio(app: AppHandle, notebook_id: String, path: Option<String>, src: Option<String>, name: Option<String>) -> AppResult<Notebook> {
    set_audio(&app, &notebook_id, &obj(&[("path", json!(path)), ("src", json!(src)), ("name", json!(name))])).await
}

#[tauri::command]
pub async fn get_notebook_audio(app: AppHandle, notebook_id: String) -> AppResult<Value> {
    get_audio(&app, &notebook_id).await
}

#[tauri::command]
pub async fn delete_notebook_audio(app: AppHandle, notebook_id: String) -> AppResult<Notebook> {
    delete_audio(&app, &notebook_id).await
}

#[tauri::command]
pub async fn process_notebook(app: AppHandle, notebook_id: String) -> AppResult<Notebook> {
    start_processing(&app, &notebook_id).await
}

#[tauri::command]
pub async fn start_notebook_recording(app: AppHandle, notebook_id: String, device_name: Option<String>) -> AppResult<Notebook> {
    record_start(&app, &notebook_id, device_name).await
}

#[tauri::command]
pub async fn stop_notebook_recording(app: AppHandle, notebook_id: String) -> AppResult<Notebook> {
    record_stop(&app, &notebook_id).await
}

#[tauri::command]
pub async fn notebook_recording_level(app: AppHandle, notebook_id: String) -> AppResult<f32> {
    Ok(record_level(&app, &notebook_id).await)
}

#[tauri::command]
pub async fn list_reminders(state: tauri::State<'_, AppState>, notebook_id: Option<String>, pending: Option<bool>) -> AppResult<Vec<crate::reminders::Reminder>> {
    crate::reminders::list(&state.db, notebook_id.as_deref(), pending.unwrap_or(false)).await
}

#[tauri::command]
pub async fn create_reminder(app: AppHandle, state: tauri::State<'_, AppState>, title: String, body: Option<String>, due_at: i64, board_id: Option<String>, notebook_id: Option<String>) -> AppResult<crate::reminders::Reminder> {
    let r = crate::reminders::create(&state.db, &obj(&[("title", json!(title)), ("body", json!(body)), ("dueAt", json!(due_at)), ("boardId", json!(board_id)), ("notebookId", json!(notebook_id))])).await?;
    let _ = app.emit("reminders-changed", json!({ "id": r.id }));
    Ok(r)
}

#[tauri::command]
pub async fn update_reminder(app: AppHandle, state: tauri::State<'_, AppState>, reminder_id: String, title: Option<String>, body: Option<String>, due_at: Option<i64>, done: Option<bool>) -> AppResult<crate::reminders::Reminder> {
    let r = crate::reminders::update(&state.db, &reminder_id, &obj(&[("title", json!(title)), ("body", json!(body)), ("dueAt", json!(due_at)), ("done", json!(done))])).await?;
    let _ = app.emit("reminders-changed", json!({ "id": r.id }));
    Ok(r)
}

#[tauri::command]
pub async fn delete_reminder(app: AppHandle, state: tauri::State<'_, AppState>, reminder_id: String) -> AppResult<()> {
    crate::reminders::delete(&state.db, &reminder_id).await?;
    let _ = app.emit("reminders-changed", json!({ "id": reminder_id }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt_api::TranscriptSegment;

    fn seg(start: i64, end: i64, speaker: usize, text: &str) -> Seg { Seg { start, end, speaker, text: text.into() } }
    fn ts(start: f64, end: f64, text: &str) -> TranscriptSegment { serde_json::from_value(json!({"start": start, "end": end, "text": text})).unwrap() }

    #[test]
    fn segments_move_to_their_slice_and_lose_silence_markers() {
        let got = place_segments(&[ts(0.0, 2.5, " Hello there."), ts(2.5, 3.0, "[BLANK_AUDIO]"), ts(3.0, 4.0, "(music)"), ts(4.0, 40.0, "Bye ")], 30_000, 31_000);
        assert_eq!(got, vec![seg(30_000, 32_500, 0, "Hello there."), seg(34_000, 61_000, 0, "Bye")]);
    }

    #[test]
    fn one_speakers_run_is_one_line_and_a_pause_or_another_voice_starts_a_new_one() {
        let segs = [seg(0, 2000, 0, "Shall we start?"), seg(2500, 4000, 0, "Good."), seg(4200, 6000, 1, "Yes."), seg(9000, 10_000, 1, "Next item."), seg(10_100, 11_000, 0, "Agreed.")];
        let l = lines(&segs);
        assert_eq!(l, vec![seg(0, 4000, 0, "Shall we start? Good."), seg(4200, 6000, 1, "Yes."), seg(9000, 10_000, 1, "Next item."), seg(10_100, 11_000, 0, "Agreed.")]);
    }

    #[test]
    fn a_name_given_once_reads_everywhere() {
        let names = json!({"0": "Ana", "9": "Tom"});
        assert_eq!(label(0, &names), "Ana");
        assert_eq!(label(1, &names), "Speaker 2");
        assert_eq!(named("Speaker 1 asked Speaker 10 and Speaker 2", &names), "Ana asked Tom and Speaker 2");
        let s = named_value(&json!({"todos": [{"text": "Call", "who": "Speaker 1", "due": null}]}), &names);
        assert_eq!(s["todos"][0]["who"], "Ana");
        assert_eq!(s["todos"][0]["due"], Value::Null);
    }

    #[test]
    fn slices_are_cut_in_the_quiet_near_each_mark() {
        // 70 s of "speech" with a gap of silence at 28-29 s and at 59-60 s.
        let mut s: Vec<f32> = (0..RATE * 70).map(|i| ((i as f32) * 0.05).sin() * 0.5).collect();
        for r in [(28 * RATE)..(29 * RATE), (59 * RATE)..(60 * RATE)] { for v in &mut s[r] { *v = 0.0; } }
        let cuts = cut_points(&s, RATE * 30);
        assert_eq!(cuts.len(), 4, "{cuts:?}");
        assert!((28 * RATE..29 * RATE).contains(&cuts[1]), "{cuts:?}");
        assert!((59 * RATE..60 * RATE).contains(&cuts[2]), "{cuts:?}");
        assert_eq!(*cuts.last().unwrap(), s.len());
        // A short recording is one slice.
        assert_eq!(cut_points(&s[..RATE * 20], RATE * 30), vec![0, RATE * 20]);
    }

    #[test]
    fn the_write_up_is_read_from_a_chatty_answer() {
        let reply = "Here you go:\n```json\n{\"summary\": \"We met.\", \"decisions\": [\"Ship Friday\"], \"todos\": [{\"text\": \"Send notes\", \"who\": \"Speaker 2\", \"due\": \"null\"}, \"Book room\"]}\n```";
        let s = parse_summary(reply).unwrap();
        assert_eq!(s, json!({"summary": "We met.", "decisions": ["Ship Friday"], "todos": [{"text": "Send notes", "who": "Speaker 2", "due": null}, {"text": "Book room", "who": null, "due": null}]}));
        assert!(parse_summary("no idea").is_none());
        assert!(parse_summary("{\"summary\": \"\"}").is_none());
    }

    #[test]
    fn the_board_shows_names_and_marks_its_own_items() {
        let segs = [seg(0, 2000, 0, "Hi."), seg(65_000, 66_000, 1, "Bye.")];
        let summary = json!({"summary": "Short.", "decisions": ["Go"], "todos": [{"text": "Write it", "who": "Speaker 1", "due": "2026-12-15"}]});
        let items = board_items("nb1", "Standup", 0, &segs, Some(&summary), &json!({"0": "Ana"}));
        assert!(items.iter().all(|i| i["nb"] == "nb1"));
        let ids: std::collections::HashSet<&str> = items.iter().filter_map(|i| i["id"].as_str()).collect();
        assert_eq!(ids.len(), items.len(), "every item has its own id");
        let texts: Vec<&str> = items.iter().filter_map(|i| i["s"].as_str()).collect();
        assert!(texts.contains(&"0:00 Ana: Hi."));
        assert!(texts.contains(&"1:05 Speaker 2: Bye."));
        assert!(texts.iter().any(|t| t.contains("Write it") && t.contains("Ana, 2026-12-15")));
        assert_eq!(items.iter().filter(|i| i["t"] == "note").count(), 2);
        assert!(items.iter().all(|i| i["x"].as_f64().unwrap() >= 80.0 && i["y"].as_f64().unwrap() >= 180.0), "nothing under the rail or the panel");
    }
}
