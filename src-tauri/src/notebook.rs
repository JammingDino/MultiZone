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
use std::collections::{HashMap, HashSet};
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
    /// Who the transcribing provider said spoke (when it labels speakers); `speaker` is its label's number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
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
    entries: String,
    rec_started_at: Option<i64>,
    page_tag: String,
    carded: bool,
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
    /// Bench mode: photos and readings, in the order added.
    pub entries: Vec<Entry>,
    /// The transcript's lines with the photos and readings at their moment:
    /// `{kind: "line", ms, end, speaker, name, text}` or `{kind: "entry", ms, id}` (`ms` null: no moment in the recording).
    pub timeline: Vec<Value>,
    /// When the current recording began (ms since 1970), to stamp what is added during it.
    pub rec_started_at: Option<i64>,
    /// The ids of its two pages on the board: `nb-summary{tag}` and `nb-transcript{tag}`.
    pub page_tag: String,
    /// It has had its card on the board once (the user may have taken it off since).
    pub carded: bool,
    /// Words heard so far while recording on this computer: a preview the transcript after Stop replaces.
    pub live_words: String,
    /// Why there are none (no speech model yet), said quietly.
    pub live_note: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

fn view(r: Row) -> Notebook {
    let (live_words, live_note) = live_get(&r.id);
    let segments: Vec<Seg> = serde_json::from_str(&r.segments).unwrap_or_default();
    let speakers: Value = serde_json::from_str(&r.speakers).unwrap_or_else(|_| json!({}));
    let summary = r.summary.as_deref().and_then(|s| serde_json::from_str::<Value>(s).ok()).map(|s| named_value(&s, &speakers));
    let read = lines(&segments);
    let lines = read.iter().map(|l| json!({ "start": l.start, "end": l.end, "speaker": l.speaker, "name": label(l.speaker, &speakers), "text": l.text })).collect();
    let mut entries: Vec<Entry> = serde_json::from_str(&r.entries).unwrap_or_default();
    entries.retain(|e| e.state != "gone");
    let timeline = timeline(&read, &entries).into_iter().map(|m| match m {
        Moment::Line(l) => json!({ "kind": "line", "ms": l.start, "end": l.end, "speaker": l.speaker, "name": label(l.speaker, &speakers), "text": l.text }),
        Moment::Entry(e) => json!({ "kind": "entry", "ms": e.ms, "id": e.id }),
    }).collect();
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
        timeline,
        entries,
        rec_started_at: r.rec_started_at,
        page_tag: r.page_tag,
        carded: r.carded,
        live_words,
        live_note,
        created_at: r.created_at,
        updated_at: r.updated_at,
    }
}

// ─── Pure parts (tested below) ───────────────────────────────────────────────

/// "Speaker 1" for speaker 0, unless named.
pub fn label(speaker: usize, names: &Value) -> String {
    names.get(speaker.to_string()).and_then(Value::as_str).filter(|n| !n.trim().is_empty()).map_or_else(|| format!("Speaker {}", speaker + 1), |n| n.trim().to_string())
}

/// `text` with every "Speaker N" that has a name replaced by it. The number is read whole, and once: "Speaker 12" is not
/// "Speaker 1", and a name that says "Speaker 2" stays as typed.
pub fn named(text: &str, names: &Value) -> String {
    let mut parts = text.split("Speaker ");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let digits = part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        match part[..digits].parse::<usize>().ok().filter(|n| *n > 0 && names.get((n - 1).to_string()).is_some()) {
            Some(n) => out.push_str(&(label(n - 1, names) + &part[digits..])),
            None => out.extend(["Speaker ", part]),
        }
    }
    out
}

pub(crate) fn named_value(v: &Value, names: &Value) -> Value {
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
            Some(Seg { start, end: end.max(start), speaker: 0, text: text.to_string(), label: s.speaker.clone() })
        })
        .collect()
}

/// Speaker numbers from the labels a transcribing provider gave (any spelling: "A", "SPEAKER_00", a name; case and
/// spaces ignored), numbered in the order first heard. A segment with no label takes the one before it (a leading
/// one the first label heard). None when the provider labelled nothing, so the voice-print splitter is used instead.
/// shortcut: labels are taken as the same speaker across slices; a provider that renumbers per request needs a match by voice.
pub fn provider_speakers(labels: &[Option<&str>]) -> Option<Vec<usize>> {
    let key = |l: &str| l.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let mut seen: Vec<String> = vec![];
    let mut ids: Vec<Option<usize>> = labels.iter().map(|l| l.map(key).filter(|k| !k.is_empty()).map(|k| seen.iter().position(|s| *s == k).unwrap_or_else(|| { seen.push(k); seen.len() - 1 }))).collect();
    let first = ids.iter().flatten().next().copied()?;
    let mut last = first;
    for i in &mut ids { last = *i.get_or_insert(last); }
    Some(ids.into_iter().flatten().collect())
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
    let title = opt(&v, "title");
    (!summary.is_empty() || !todos.is_empty() || !strs("decisions").is_empty()).then(|| {
        let mut o = json!({ "summary": summary, "decisions": strs("decisions"), "todos": todos });
        if !title.is_null() { o["title"] = title; }
        o
    })
}

/// "Notebook 14 Dec 01:56": the name it was given when nobody named it.
fn is_default_title(t: &str) -> bool {
    t.strip_prefix("Notebook ").is_some_and(|r| r.split_whitespace().count() == 3 && r.contains(':'))
}

/// The write-up's own short title, else its first sentence trimmed.
fn title_from_write_up(s: &Value) -> Option<String> {
    let t = s["title"].as_str().map(str::to_string).unwrap_or_else(|| {
        let first = s["summary"].as_str().unwrap_or("").split(|c| c == '.' || c == '\n').next().unwrap_or("").trim().to_string();
        if first.chars().count() > 50 { format!("{}…", crate::util::names::cut(&first, 49).trim_end()) } else { first }
    });
    let t = t.trim().trim_matches('"').trim().to_string();
    (!t.is_empty()).then(|| crate::util::names::cut(&t, 60).to_string())
}

/// A photo or a reading added at the bench (phase 2), stamped when it was added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    /// When it was added (ms since 1970).
    pub at: i64,
    /// Where it falls in the recording (ms into the audio); none when nothing was recording.
    #[serde(default)]
    pub ms: Option<i64>,
    /// A photo goes with it (GET …/entries/:id/photo).
    #[serde(default)]
    pub photo: bool,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub unit: String,
    /// The words as typed, or as the vision model read the photo.
    #[serde(default)]
    pub text: String,
    /// ok | reading (the vision model is reading the photo) | check (read off the photo, waiting for the user) | failed
    /// | gone (a deleted reading said aloud, kept out of sight so a new transcript doesn't bring it back)
    pub state: String,
    #[serde(default)]
    pub note: Option<String>,
    /// A reading said aloud that the user then changed: the words first heard, which the next transcript says again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

impl Entry {
    /// In the readings table, the chart and the write-up: confirmed, with a number.
    pub fn is_reading(&self) -> bool { self.state == "ok" && self.value.is_some() }
    /// Typed words with no number: in the timeline and the write-up, never the table.
    pub fn is_note(&self) -> bool { self.state == "ok" && self.value.is_none() && !self.photo && !self.text.is_empty() }
    /// "Voltage 12.3 V"
    pub fn reading(&self) -> String {
        [self.label.clone(), self.value.map(|v| v.to_string()).unwrap_or_default(), self.unit.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
    }
}

/// "pH 7.2", "14.3 V", "Voltage: 14.3V at 14:05", "CH2 3.3V", "1,234.5 rpm" → (label, value, unit).
/// A time of day is not the reading; a number inside a word (CH2) is part of the label.
pub fn parse_reading(text: &str) -> Option<(String, f64, String)> {
    let time = regex::Regex::new(r"(?i)\s*(?:\bat\s+|@\s*)?\b\d{1,2}:\d{2}(?::\d{2})?(?:\s*[ap]m\b)?").unwrap();
    let t = time.replace_all(text, " ");
    let num = regex::Regex::new(r"(?:^|[\s:=(])([-+−]?(?:\d[\d,]*(?:\.\d+)?|\.\d+))(?:\s*([^\s\d][^\s]*))?").unwrap();
    let c = num.captures(&t)?;
    let m = c.get(1)?;
    let raw = m.as_str().replace('−', "-");
    let raw = raw.trim_end_matches(',');
    // 1,234.5 is a thousand; 7,2 is seven point two.
    let digits = if regex::Regex::new(r"^[-+]?\d{1,3}(,\d{3})+(\.\d+)?$").unwrap().is_match(raw) { raw.replace(',', "") } else { raw.replacen(',', ".", 1) };
    let value: f64 = digits.parse().ok().filter(|v: &f64| v.is_finite())?;
    let label = t[..m.start()].trim().trim_end_matches([':', '=', '-', '(']).trim().to_string();
    let unit = c.get(2).map(|u| u.as_str().trim_end_matches(['.', ',', ';', ':', ')']))
        .filter(|u| !u.is_empty() && !["at", "on", "and", "then", "was", "is", "@"].contains(&u.to_lowercase().as_str()))
        .unwrap_or("").to_string();
    Some((label, value, unit))
}

/// The vision model's answer: JSON `{label, value, unit}`, or a list of them (or `{readings: [...]}`) when the
/// display shows several numbers; value a number or "12.3", null when it could not read one. Else words as
/// `parse_reading` reads them (one).
pub fn parse_vision_all(reply: &str) -> Vec<(String, f64, String)> {
    let reply = crate::project_setup::after_thinking(reply);
    let json = [('[', ']'), ('{', '}')].iter().find_map(|(o, c)| reply.find(*o).zip(reply.rfind(*c)).and_then(|(a, b)| reply.get(a..=b)).and_then(|j| serde_json::from_str::<Value>(j).ok()));
    let Some(v) = json else { return reply.lines().find_map(parse_reading).into_iter().collect() };
    let items = match (&v, v["readings"].as_array()) { (_, Some(a)) => a.clone(), (Value::Array(a), _) => a.clone(), _ => vec![v.clone()] };
    items.iter().filter_map(|v| {
        let s = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let value = v["value"].as_f64().or_else(|| v["value"].as_str().and_then(parse_reading).map(|r| r.1))?;
        Some((s("label"), value, s("unit")))
    }).collect()
}

/// The first number the vision model read (see `parse_vision_all`).
#[cfg(test)]
pub fn parse_vision(reply: &str) -> Option<(String, f64, String)> { parse_vision_all(reply).into_iter().next() }

/// Units said as words become their symbols, with what they measure when nothing else says.
const SPOKEN_UNITS: &[(&str, &str, &str)] = &[
    ("millivolts?", "mV", "Voltage"), ("volts?", "V", "Voltage"), ("milliamp(?:ere)?s?", "mA", "Current"), ("amp(?:ere)?s?", "A", "Current"),
    ("kilo-?ohms?", "kΩ", "Resistance"), ("ohms?", "Ω", "Resistance"), ("watts?", "W", "Power"), ("kilohertz", "kHz", "Frequency"), ("hertz", "Hz", "Frequency"),
    ("rpm", "rpm", "Speed"), ("percent", "%", ""), ("degrees? celsius|degrees? c|celsius", "°C", "Temperature"), ("degrees? fahrenheit", "°F", "Temperature"),
    ("psi", "psi", "Pressure"), ("bar", "bar", "Pressure"), ("kilograms?", "kg", "Weight"), ("grams?", "g", "Weight"), ("millilit(?:re|er)s?", "mL", "Volume"), ("lit(?:re|er)s?", "L", "Volume"),
];

/// Readings said aloud in one line of the transcript: "pH 7.2", "14.3 volts", "twelve point five"-style words are
/// not understood (the transcriber writes digits). A bare number with no unit word is not a reading.
pub fn spoken_readings(text: &str) -> Vec<(String, f64, String)> {
    let num = r"([-−]?\d+(?:[.,]\d+)?)";
    let mut found: Vec<(usize, (String, f64, String))> = vec![];
    let n = |s: &str| s.replace('−', "-").replace(',', ".").parse::<f64>().ok();
    for c in regex::Regex::new(&format!(r"(?i)\bph\s*(?:is|of|at|was)?\s*{num}")).unwrap().captures_iter(text) {
        if let Some(v) = n(&c[1]) { found.push((c.get(0).unwrap().start(), ("pH".into(), v, String::new()))); }
    }
    for (words, sym, label) in SPOKEN_UNITS {
        for c in regex::Regex::new(&format!(r"(?i)(?:^|[^\w.,]){num}\s*(?:{words})\b")).unwrap().captures_iter(text) {
            if let Some(v) = n(&c[1]) { found.push((c.get(1).unwrap().start(), (label.to_string(), v, sym.to_string()))); }
        }
    }
    found.sort_by_key(|f| f.0);
    found.into_iter().map(|f| f.1).collect()
}

/// The readings said in the transcript, each at the moment of its line (ids `say-…`, so a new transcript replaces them).
pub fn spoken_entries(segs: &[Seg], now: i64) -> Vec<Entry> {
    segs.iter().flat_map(|s| spoken_readings(&s.text).into_iter().enumerate().map(move |(i, (label, v, unit))| {
        let mut e = Entry { id: format!("say-{}-{i}", s.start), at: now, ms: Some(s.start), photo: false, label, value: Some(v), unit, text: String::new(), state: "ok".into(), note: Some("said aloud".into()), said: None };
        e.text = e.reading();
        e
    })).collect()
}

/// The moment (ms into the recording) a photo taken at `taken_at` (ms since 1970) falls at, when it was taken
/// during the recording that began at `rec_started_at` and lasted `audio_ms`; none otherwise.
pub fn moment_taken(taken_at: i64, rec_started_at: Option<i64>, audio_ms: Option<i64>) -> Option<i64> {
    let ms = taken_at - rec_started_at?;
    (ms >= 0 && audio_ms.is_none_or(|a| ms <= a + 2000)).then_some(ms)
}

/// Where something added at `now` falls in the recording: where the caller says, else, while recording, the
/// time since it began; none when nothing is recording.
pub fn stamp(now: i64, rec_started_at: Option<i64>, recording: bool, given: Option<i64>) -> Option<i64> {
    given.map(|g| g.max(0)).or_else(|| rec_started_at.filter(|_| recording).map(|s| (now - s).max(0)))
}

#[derive(Debug, PartialEq)]
pub enum Moment<'a> {
    Line(&'a Seg),
    Entry(&'a Entry),
}

/// The transcript's lines with the photos and readings at their moment: by time into the recording, a line before
/// what was added at the same moment; what has no moment (added with nothing recording) after them, in the order added.
pub fn timeline<'a>(lines: &'a [Seg], entries: &'a [Entry]) -> Vec<Moment<'a>> {
    let mut all: Vec<((bool, i64, u8), Moment<'a>)> = lines.iter().map(|l| ((false, l.start, 0), Moment::Line(l))).collect();
    all.extend(entries.iter().map(|e| (e.ms.map_or((true, e.at, 1), |ms| (false, ms, 1)), Moment::Entry(e))));
    all.sort_by_key(|(k, _)| *k); // stable: lines keep their order, entries theirs
    all.into_iter().map(|(_, m)| m).collect()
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
/// `photos`: each photo's data URL, width and height, by entry id.
#[allow(clippy::too_many_arguments)]
pub fn board_items(id: &str, tag: &str, title: &str, created_at: i64, segs: &[Seg], summary: Option<&Value>, names: &Value, entries: &[Entry], photos: &HashMap<String, (String, u32, u32)>, recordings: &[Recording]) -> Vec<Value> {
    let (sp, tp) = (&*format!("{SUMMARY_PAGE}{tag}"), &*format!("{TRANSCRIPT_PAGE}{tag}"));
    let mut items = vec![];
    let mut extra: Vec<Value> = vec![];
    let shape = |k: &str, c: &str, w: f64, (x1, y1, x2, y2): (f64, f64, f64, f64)| json!({ "t": "shape", "nb": id, "pg": sp, "k": k, "c": c, "w": w, "x1": x1, "y1": y1, "x2": x2, "y2": y2 });
    let mut text = |pg: &str, x: f64, y: f64, s: String, size: f64| items.push(json!({ "t": "text", "nb": id, "pg": pg, "x": x, "y": y, "s": s, "c": "ink", "size": size }));
    let when = chrono::DateTime::from_timestamp_millis(created_at).map(|t| t.with_timezone(&chrono::Local).format("%a %-d %b %Y, %H:%M").to_string()).unwrap_or_default();
    text(sp, 0.0, 0.0, title.to_string(), 30.0);
    text(sp, 0.0, 44.0, when, 15.0);
    let mut y = 90.0;
    let mut notes: Vec<Value> = vec![];
    if let Some(s) = summary.map(|s| named_value(s, names)) {
        let body = wrap(s["summary"].as_str().unwrap_or(""), 90);
        if !body.is_empty() {
            let n = body.lines().count() as f64;
            text(sp, 0.0, y, body, 17.0);
            y += n * 24.0 + 30.0;
        }
        for (heading, key, bg) in [("Decisions", "decisions", "#bbf7d0"), ("To-dos", "todos", "#fed7aa")] {
            let list = s[key].as_array().cloned().unwrap_or_default();
            if list.is_empty() { continue; }
            text(sp, 0.0, y, heading.into(), 22.0);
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
                notes.push(json!({ "t": "note", "nb": id, "pg": sp, "x": x, "y": y, "w": 270, "h": h, "s": s, "bg": bg }));
            }
            y += row_h + 40.0;
        }
    }
    // Readings: a table in time order, then a chart for each thing read more than once.
    let readings: Vec<&Entry> = timeline(&[], entries).into_iter().filter_map(|m| match m { Moment::Entry(e) if e.is_reading() => Some(e), _ => None }).collect();
    if !readings.is_empty() {
        text(sp, 0.0, y, "Readings".into(), 22.0);
        y += 40.0;
        let rows = std::iter::once(["Time".to_string(), "What".into(), "Reading".into()])
            .chain(readings.iter().map(|e| [when_added(e), if e.label.is_empty() { "-".into() } else { e.label.clone() }, format!("{} {}", e.value.unwrap_or_default(), e.unit).trim().to_string()]));
        for row in rows {
            for (x, cell) in [0.0, 110.0, 330.0].into_iter().zip(row) { text(sp, x, y, cell, 16.0); }
            y += 26.0;
        }
        y += 24.0;
        let mut kinds: Vec<(&str, &str)> = vec![];
        for e in &readings { if !kinds.contains(&(e.label.as_str(), e.unit.as_str())) { kinds.push((e.label.as_str(), e.unit.as_str())); } }
        for (lab, unit) in kinds.into_iter().take(6) {
            let group: Vec<&&Entry> = readings.iter().filter(|e| e.label == lab && e.unit == unit).collect();
            if group.len() < 2 { continue; }
            // Along the recording when every point has a moment in it, else along the clock.
            let by_ms = group.iter().all(|e| e.ms.is_some());
            let pts: Vec<(f64, f64)> = group.iter().map(|e| ((if by_ms { e.ms.unwrap_or(0) } else { e.at }) as f64, e.value.unwrap_or_default())).collect();
            let (t0, t1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
            let (mut v0, mut v1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
            if v1 - v0 < 1e-9 { v0 -= 1.0; v1 += 1.0; } else { let pad = (v1 - v0) * 0.1; v0 -= pad; v1 += pad; }
            let (fx, fy, fw, fh) = (70.0, y + 34.0, 520.0, 200.0);
            let at = |(t, v): (f64, f64)| (fx + if t1 > t0 { (t - t0) / (t1 - t0) * fw } else { fw / 2.0 }, fy + fh - (v - v0) / (v1 - v0) * fh);
            let name = if lab.is_empty() { "Readings" } else { lab };
            text(sp, fx, y, if unit.is_empty() { name.to_string() } else { format!("{name} ({unit})") }, 17.0);
            extra.push(shape("rect", "ink", 1.5, (fx, fy, fx + fw, fy + fh)));
            let xy: Vec<(f64, f64)> = pts.iter().map(|p| at(*p)).collect();
            let mut line = shape("line", "#2563eb", 2.5, (xy[0].0, xy[0].1, xy[xy.len() - 1].0, xy[xy.len() - 1].1));
            line["pts"] = json!(xy.iter().flat_map(|p| [p.0, p.1]).collect::<Vec<_>>());
            extra.push(line);
            for p in &xy {
                let mut dot = shape("ellipse", "#2563eb", 1.0, (p.0 - 4.0, p.1 - 4.0, p.0 + 4.0, p.1 + 4.0));
                dot["f"] = json!("#2563eb");
                extra.push(dot);
            }
            let num = |v: f64| format!("{:.3}", v).trim_end_matches('0').trim_end_matches('.').to_string();
            let tick = |t: f64| if by_ms { clock(t as i64) } else { local_hm(t as i64) };
            text(sp, 0.0, fy - 8.0, num(v1), 13.0);
            text(sp, 0.0, fy + fh - 10.0, num(v0), 13.0);
            text(sp, fx, fy + fh + 6.0, tick(t0), 13.0);
            text(sp, fx + fw - 40.0, fy + fh + 6.0, tick(t1), 13.0);
            y = fy + fh + 50.0;
        }
    }
    // Several recordings on the board: each summary page lists them all.
    if recordings.len() > 1 {
        text(sp, 0.0, y, "Recordings on this board".into(), 22.0);
        y += 40.0;
        for r in recordings {
            let line = format!("{}{} · {} · {}", if r.id == id { "> " } else { "- " }, r.title, local_day(r.created_at), if r.audio_ms > 0 { clock(r.audio_ms) } else { "no audio".into() });
            text(sp, 0.0, y, line, 16.0);
            y += 26.0;
        }
    }
    let noted: Vec<&Entry> = timeline(&[], entries).into_iter().filter_map(|m| match m { Moment::Entry(e) if e.is_note() => Some(e), _ => None }).collect();
    if !noted.is_empty() {
        text(sp, 0.0, y, "Notes".into(), 22.0);
        y += 40.0;
        for e in noted {
            let line = wrap(&format!("{} {}", when_added(e), e.text), 90);
            let n = line.lines().count() as f64;
            text(sp, 0.0, y, line, 16.0);
            y += n * 22.0 + 4.0;
        }
    }
    let mut ty = 0.0;
    text(tp, 0.0, ty, format!("Transcript · {title}"), 24.0);
    ty += 50.0;
    let read = lines(segs);
    for m in timeline(&read, entries) {
        match m {
            Moment::Line(l) => {
                let s = wrap(&format!("{} {}: {}", clock(l.start), label(l.speaker, names), l.text), 100);
                let n = s.lines().count() as f64;
                text(tp, 0.0, ty, s, 16.0);
                ty += n * 22.0 + 12.0;
            }
            Moment::Entry(e) => {
                let what = match (e.photo, e.is_reading()) {
                    (true, true) => format!("Photo: {}", e.reading()),
                    (false, _) if e.is_note() => format!("Note: {}", e.text),
                    (false, _) => format!("Reading: {}", e.reading()),
                    (true, false) => "Photo".into(),
                };
                text(tp, 0.0, ty, format!("{} {what}", when_added(e)), 16.0);
                ty += 30.0;
                if let Some((src, w, h)) = photos.get(&e.id).filter(|_| e.photo) {
                    let (iw, ih) = (240.0, 240.0 * *h as f64 / (*w).max(1) as f64);
                    extra.push(json!({ "t": "image", "nb": id, "pg": tp, "x": 0.0, "y": ty, "w": iw, "h": ih, "src": src }));
                    ty += ih + 16.0;
                }
            }
        }
    }
    items.extend(notes);
    items.extend(extra);
    // Ids, so an Everything hit (it cites an item id) opens at the line, not the board's top.
    for (n, it) in items.iter_mut().enumerate() {
        it["id"] = json!(format!("{id}-{n}"));
        // Clear of the board's tool rail and the notebook panel, which sit over the view's top-left corner.
        for (k, d) in [("x", ORIGIN.0), ("x1", ORIGIN.0), ("x2", ORIGIN.0), ("y", ORIGIN.1), ("y1", ORIGIN.1), ("y2", ORIGIN.1)] {
            if let Some(v) = it.get(k).and_then(Value::as_f64) { it[k] = json!(v + d); }
        }
        if let Some(p) = it.get("pts").and_then(Value::as_array) {
            it["pts"] = json!(p.iter().enumerate().map(|(i, v)| v.as_f64().unwrap_or(0.0) + if i % 2 == 0 { ORIGIN.0 } else { ORIGIN.1 }).collect::<Vec<_>>());
        }
    }
    items
}

/// One recording on a board, for the list on each summary page.
#[derive(Debug, Clone)]
pub struct Recording { pub id: String, pub title: String, pub created_at: i64, pub audio_ms: i64 }

fn local_day(at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at).map(|t| t.with_timezone(&chrono::Local).format("%-d %b %H:%M").to_string()).unwrap_or_default()
}

/// When an entry was added: its moment in the recording, else the clock time.
fn when_added(e: &Entry) -> String { e.ms.map_or_else(|| local_hm(e.at), clock) }

fn local_hm(at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at).map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string()).unwrap_or_default()
}

/// Where the write-up and transcript start on their pages (board units = px at 100%).
const ORIGIN: (f64, f64) = (80.0, 180.0);

// ─── Store ───────────────────────────────────────────────────────────────────

const COLS: &str = "id, board_id, title, status, progress, error, has_audio, audio_ms, segments, speakers, summary, entries, rec_started_at, page_tag, carded, created_at, updated_at";

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Notebook> {
    let r: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM notebooks WHERE id = ?")).bind(id).fetch_optional(db).await?;
    r.map(view).ok_or_else(|| AppError::NotFound(format!("notebook {id}")))
}

pub async fn list(db: &SqlitePool, board_id: Option<&str>) -> AppResult<Vec<Notebook>> { listed(db, board_id, COLS).await }
/// The same without the words said and what was added at the bench (`brief`): a list of names and states, not of transcripts.
pub async fn list_brief(db: &SqlitePool, board_id: Option<&str>) -> AppResult<Vec<Notebook>> {
    listed(db, board_id, &COLS.replace("segments", "'[]' AS segments").replace("entries", "'[]' AS entries")).await
}
async fn listed(db: &SqlitePool, board_id: Option<&str>, cols: &str) -> AppResult<Vec<Notebook>> {
    let rows: Vec<Row> = sqlx::query_as(&format!("SELECT {cols} FROM notebooks WHERE ?1 IS NULL OR board_id = ?1 ORDER BY created_at DESC, id")).bind(board_id).fetch_all(db).await?;
    Ok(rows.into_iter().map(view).collect())
}

fn audio_path(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join("notebooks").join(format!("{id}.wav"))
}

fn announce(app: &AppHandle, nb: &Notebook) {
    let _ = app.emit("notebooks-changed", json!({ "id": nb.id, "boardId": nb.board_id, "status": nb.status }));
}

/// A recording being made on this computer, as it grows: 16 kHz mono 16-bit samples, no header. Gone once the WAV is kept.
fn rec_path(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join("notebooks").join(format!("{id}.rec"))
}

fn append_rec(path: &Path, samples: &[f32]) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(path.parent().unwrap())?;
    let bytes: Vec<u8> = samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes()).collect();
    std::fs::File::options().create(true).append(true).open(path)?.write_all(&bytes)
}

fn read_rec(path: &Path) -> Option<Vec<f32>> {
    let bytes = std::fs::read(path).ok()?;
    Some(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / i16::MAX as f32).collect())
}

/// Recordings whose audio could not be kept (a full disk), until the next Stop, a quit or the notebook's delete.
static UNSAVED: Mutex<std::collections::BTreeMap<String, Vec<f32>>> = Mutex::new(std::collections::BTreeMap::new());

/// One recording is stopped or replaced at a time: a second Stop while the first is saving found nothing to save, and showed
/// the notebook as ready without its words.
static SAVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn nothing_held(id: &str) -> AppResult<()> {
    if UNSAVED.lock().unwrap().contains_key(id) { return Err(AppError::Conflict("the last recording is not saved yet: press Stop to try again".into())); }
    Ok(())
}

/// Keep a recording's audio, or hold it for the next Stop. Returns how many samples it has.
fn save_recording(data_dir: &Path, id: &str, samples: Vec<f32>) -> AppResult<usize> {
    let path = audio_path(data_dir, id);
    let kept = std::fs::create_dir_all(path.parent().unwrap())
        .map_err(AppError::from)
        .and_then(|()| Ok(crate::util::atomic::write(&path, &crate::commands::voice::encode_wav(&samples)?)?));
    let n = samples.len();
    if let Err(e) = kept {
        UNSAVED.lock().unwrap().insert(id.to_string(), samples);
        return Err(e);
    }
    UNSAVED.lock().unwrap().remove(id);
    Ok(n)
}

/// A recording whose audio was never kept: cut off by a close, or by a save that failed.
fn cut_off(data_dir: &Path, id: &str) -> Option<Vec<f32>> {
    let held = UNSAVED.lock().unwrap().remove(id);
    held.or_else(|| read_rec(&rec_path(data_dir, id))).filter(|s| s.len() >= RATE / 2)
}

/// Was the notebook deleted, or its board? A read that fails doesn't say so.
async fn gone(db: &SqlitePool, id: &str) -> bool {
    matches!(sqlx::query_scalar::<_, i64>("SELECT 1 FROM notebooks WHERE id = ?").bind(id).fetch_optional(db).await, Ok(None))
}

/// Write a recording on this computer down as it is made: it was only in memory until Stop, so a crash or a quit lost the
/// whole meeting.
fn keep_safe(app: &AppHandle, id: &str) {
    let (app, id) = (app.clone(), id.to_string());
    tauri::async_runtime::spawn(async move {
        let st = app.state::<AppState>();
        let (path, mut from) = (rec_path(&st.app_data_dir, &id), 0);
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            // Nobody can stop it any more, and it grows by 115 MB an hour.
            if gone(&st.db, &id).await {
                if let Some(h) = st.voice_sessions.lock().await.remove(&rec_key(&id)) {
                    let _ = tokio::task::spawn_blocking(move || crate::audio::cancel_capture(h)).await;
                }
                let _ = std::fs::remove_file(&path);
                break;
            }
            let Some((samples, total)) = st.voice_sessions.lock().await.get(&rec_key(&id)).map(|h| h.tail(from)) else { break };
            match append_rec(&path, &samples) {
                Ok(()) => from = total,
                Err(e) => tracing::warn!("notebook {id}: this recording is not being kept on disk: {e}"),
            }
        }
    });
}

async fn set_status(app: &AppHandle, id: &str, status: &str, progress: &str, error: Option<&str>) -> AppResult<Notebook> {
    let db = &app.state::<AppState>().db;
    sqlx::query("UPDATE notebooks SET status = ?1, progress = ?2, error = ?3, updated_at = ?4 WHERE id = ?5").bind(status).bind(progress).bind(error).bind(now_ts()).bind(id).execute(db).await?;
    let nb = get(db, id).await?;
    announce(app, &nb);
    Ok(nb)
}

/// The notebook's two pages on its board, added after any it has; a second recording's pages carry its title.
fn with_pages(pages: &Value, tag: &str, title: &str) -> Value {
    let mut p = pages.as_array().cloned().unwrap_or_default();
    if p.is_empty() { p.push(json!({ "id": "p1", "name": "" })); }
    let short = crate::util::names::cut(&title, 24);
    for (id, name) in [(SUMMARY_PAGE, "Summary"), (TRANSCRIPT_PAGE, "Transcript")] {
        let (id, name) = (format!("{id}{tag}"), if tag.is_empty() { name.to_string() } else { format!("{name}: {short}") });
        match p.iter_mut().find(|x| x["id"] == id.as_str()) {
            Some(x) => { if !tag.is_empty() { x["name"] = json!(name); } }
            None => p.push(json!({ "id": id, "name": name })),
        }
    }
    Value::Array(p)
}

/// Whether a write-up is also laid out on two pages of the board (`notebookPages`, off unless the user turns it on).
async fn wants_pages(db: &SqlitePool) -> bool {
    crate::limit_resume::app_setting(db, "notebookPages").await.as_bool().unwrap_or(false)
}

/// `{title?, boardId?, projectId?, new?, card?}`: a notebook on that board (asking again answers the one it has, unless
/// `new: true`, which adds another recording), or on a new board of its own. It gets a card on the board, in the next
/// free place or where `card` ({x, y, w, h, page, tab}) says; `card: false` leaves that to the caller.
pub async fn create(app: &AppHandle, v: &Value) -> AppResult<Notebook> {
    let db = &app.state::<AppState>().db;
    let title = v["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
        .unwrap_or_else(|| format!("Notebook {}", chrono::Local::now().format("%-d %b %H:%M")));
    let id = new_id();
    let mut at = v["card"].clone();
    let (board, tag) = match v["boardId"].as_str().filter(|b| !b.is_empty()) {
        Some(b) => {
            let have = list(db, Some(b)).await?;
            if v["new"].as_bool() != Some(true) { if let Some(nb) = have.last() { return Ok(nb.clone()); } } // the earliest
            // The first recording's pages are the plain ones; a later one's carry its id.
            let tag = if have.iter().any(|n| n.page_tag.is_empty()) { format!("-{}", &id[..8.min(id.len())]) } else { String::new() };
            (boards::get(db, b).await?, tag)
        }
        None => {
            let pages = if wants_pages(db).await { json!([{ "id": SUMMARY_PAGE, "name": "Summary" }, { "id": TRANSCRIPT_PAGE, "name": "Transcript" }]) } else { json!([{ "id": "p1", "name": "" }]) };
            if !at.is_object() && at != false { at = json!({ "x": 80, "y": 140 }); } // clear of the board's own buttons
            (boards::create(db, &json!({ "title": title, "projectId": v["projectId"], "pages": pages })).await?, String::new())
        }
    };
    let now = now_ts();
    sqlx::query("INSERT INTO notebooks (id, board_id, title, page_tag, carded, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, 1, ?5, ?5)").bind(&id).bind(&board.id).bind(&title).bind(&tag).bind(now).execute(db).await?;
    if at != false {
        put_card(db, &get(db, &id).await?, &at).await?;
        boards::announce(app, &board.id, false, None);
    }
    render(app, &id).await;
    render_others(app, &board.id, &id).await;
    let nb = get(db, &id).await?;
    announce(app, &nb);
    Ok(nb)
}

// ─── The card on the board ({t: "notebook", notebook, tab?, keep, x, y, w, h}) ──

/// What a card can have open.
pub const TABS: &[&str] = &["transcript", "notes", "todos", "readings"];
/// A new card's size (src/lib/notebookCard.ts FRESH).
const CARD: (f64, f64) = (300.0, 128.0);
/// How finely `keep` says who spoke when.
const STRIP: usize = 96;

/// Who spoke in each of `n` equal parts of the recording (-1: nobody).
pub fn strip(lines: &[(i64, i64, usize)], ms: i64, n: usize) -> Vec<i64> {
    let mut heard: Vec<HashMap<usize, i64>> = vec![HashMap::new(); n];
    let part = (ms.max(1) as f64 / n as f64).max(1.0);
    for &(a, b, who) in lines {
        let (from, to) = ((a as f64 / part) as usize, (b as f64 / part) as usize);
        for i in from..=to.min(n - 1) {
            let (lo, hi) = ((i as f64 * part) as i64, ((i + 1) as f64 * part) as i64);
            *heard[i].entry(who).or_default() += (b.min(hi) - a.max(lo)).max(1);
        }
    }
    heard.iter().map(|h| h.iter().max_by_key(|(who, t)| (**t, std::cmp::Reverse(**who))).map_or(-1, |(who, _)| *who as i64)).collect()
}

/// What the card itself carries: enough to show the write-up where the notebook is not (another device: boards sync,
/// recordings stay on theirs), and for a board's text. The words said stay in the notebook.
fn keep(nb: &Notebook) -> Value {
    let clip = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    let ms = nb.segments.iter().map(|s| s.end).max().unwrap_or(0).max(nb.audio_ms);
    let mut k = json!({ "title": nb.title, "at": nb.created_at });
    if ms > 0 { k["ms"] = json!(ms); }
    if !nb.segments.is_empty() {
        k["strip"] = json!(strip(&nb.segments.iter().map(|s| (s.start, s.end, s.speaker)).collect::<Vec<_>>(), ms, STRIP));
        k["names"] = (0..nb.speaker_count).map(|i| label(i, &nb.speakers)).collect();
    }
    if let Some(s) = &nb.summary {
        k["summary"] = json!(clip(s["summary"].as_str().unwrap_or(""), 2000));
        for key in ["decisions", "todos"] { k[key] = s[key].as_array().into_iter().flatten().take(20).cloned().collect(); }
    }
    k
}

/// What its card says to an agent of the owner's (`board_read`).
pub fn in_words(nb: &Notebook) -> String {
    let k = keep(nb);
    let list = |key: &str, name: &str| {
        let l: Vec<String> = k[key].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string).or_else(|| {
            let who: Vec<&str> = [x["who"].as_str(), x["due"].as_str()].into_iter().flatten().collect();
            Some(format!("{}{}", x["text"].as_str()?, if who.is_empty() { String::new() } else { format!(" ({})", who.join(", ")) }))
        })).collect();
        if l.is_empty() { String::new() } else { format!(" {name}: {}.", l.join("; ")) }
    };
    let words = k["summary"].as_str().unwrap_or("").replace('\n', " ");
    format!("{:?} (id {}, {}, {}) {words}{}{} Its transcript: GET /api/notebooks/{}", nb.title, nb.id, k["ms"].as_i64().map_or_else(|| "nothing recorded".into(), clock), nb.status, list("decisions", "Decisions"), list("todos", "To-dos"), nb.id)
}

fn is_card_of(i: &Value, id: &str) -> bool { i["t"] == "notebook" && i["notebook"] == id }

/// Puts the notebook's card on its board (or `boardId`), or changes the one it has there: `{x?, y?, w?, h?, tab?, page?}`.
/// Answers {board, item}.
async fn put_card(db: &SqlitePool, nb: &Notebook, v: &Value) -> AppResult<Value> {
    tab_ok(v)?;
    let board = v["boardId"].as_str().filter(|b| !b.is_empty()).unwrap_or(&nb.board_id);
    for _ in 0..12 {
        let b = boards::get(db, board).await?;
        let mut items: Vec<Value> = b.items.clone().and_then(|i| i.as_array().cloned()).unwrap_or_default();
        let Some(it) = items.iter_mut().find(|i| is_card_of(i, &nb.id)) else {
            let mut item = json!({ "t": "notebook", "id": crate::tools::boards::new_id(), "notebook": nb.id, "keep": keep(nb) });
            if v["tab"].is_string() { item["tab"] = v["tab"].clone(); }
            return boards::add_box(db, board, item, v, CARD).await;
        };
        for k in ["x", "y", "w", "h"] {
            if let Some(n) = v[k].as_f64().filter(|n| n.is_finite() && n.abs() <= 1e7 && (matches!(k, "x" | "y") || (40.0..=10_000.0).contains(n))) { it[k] = json!(n); }
        }
        if v["tab"].is_string() { it["tab"] = v["tab"].clone(); }
        let item = it.clone();
        if b.items.as_ref().and_then(Value::as_array).is_some_and(|was| *was == items) { return Ok(json!({ "board": b, "item": item })); }
        match boards::update(db, board, &json!({ "items": items, "baseRev": b.updated_at, "knows": boards::GRID_KINDS })).await {
            Err(AppError::Conflict(_)) => continue,
            r => return Ok(json!({ "board": r?, "item": item })),
        }
    }
    Err(AppError::Conflict(boards::STALE.into()))
}

/// Refuses a card (`{notebook, tab?}`) that `put_card` could not put on a board.
pub async fn placeable(db: &SqlitePool, v: &Value) -> AppResult<()> {
    tab_ok(v)?;
    get(db, v["notebook"].as_str().unwrap_or("")).await.map(|_| ())
}

fn tab_ok(v: &Value) -> AppResult<()> {
    match v["tab"].as_str().filter(|t| !TABS.contains(t)) {
        Some(t) => Err(AppError::Invalid(format!("{t} is not one of a notebook's tabs: {}", TABS.join(", ")))),
        None => Ok(()),
    }
}

/// The notebook's card: put on the board, moved, sized, or given a tab (see `put_card`). With `once`, only if it never had
/// one (a notebook from before cards): a card the user took off stays off. Answers {board, item}, both null when not done.
pub async fn card(app: &AppHandle, id: &str, v: &Value) -> AppResult<Value> {
    let out = card_in(&app.state::<AppState>().db, id, v).await?;
    if let Some(b) = out["board"]["id"].as_str() { boards::announce(app, b, false, None); }
    Ok(out)
}

pub async fn card_in(db: &SqlitePool, id: &str, v: &Value) -> AppResult<Value> {
    let nb = get(db, id).await?;
    let first = sqlx::query("UPDATE notebooks SET carded = 1 WHERE id = ? AND carded = 0").bind(id).execute(db).await?.rows_affected() > 0;
    if v["once"] == true && !first { return Ok(json!({ "board": null, "item": null })); }
    let drawn = boards::get(db, v["boardId"].as_str().filter(|b| !b.is_empty()).unwrap_or(&nb.board_id)).await.map(|b| b.drawn_at);
    let mut r = put_card(db, &nb, v).await;
    // Given by the app when an old board opens, not drawn: the board keeps its place in the lists.
    if let (true, Ok(out), Ok(at)) = (v["once"] == true, &mut r, drawn) {
        if let Some(b) = out["board"]["id"].as_str().map(str::to_string) {
            sqlx::query("UPDATE boards SET drawn_at = ? WHERE id = ?").bind(at).bind(b).execute(db).await?;
            out["board"]["drawnAt"] = json!(at);
        }
    }
    if r.is_err() && first { sqlx::query("UPDATE notebooks SET carded = 0 WHERE id = ?").bind(id).execute(db).await?; } // the next opening tries again
    r
}

/// Lays the write-up and transcript out on two pages of the board, which are kept up to date from then on.
pub async fn lay_out(app: &AppHandle, id: &str) -> AppResult<Notebook> {
    for b in draw(&app.state::<AppState>().db, id, true).await? { boards::announce(app, &b, false, None); }
    let nb = get(&app.state::<AppState>().db, id).await?;
    announce(app, &nb);
    Ok(nb)
}

/// The boards that may hold something of this notebook: its own, and any its card was copied to.
async fn boards_of(db: &SqlitePool, id: &str) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT id FROM boards WHERE (id = (SELECT board_id FROM notebooks WHERE id = ?1) OR instr(items, ?1) > 0) AND id NOT IN (SELECT board_id FROM joined_boards)").bind(id).fetch_all(db).await?)
}

/// Redraw the board's other notebooks (their lists of the recordings on it changed).
async fn render_others(app: &AppHandle, board_id: &str, except: &str) {
    let Ok(all) = list(&app.state::<AppState>().db, Some(board_id)).await else { return };
    for n in all.into_iter().filter(|n| n.id != except) {
        render(app, &n.id).await;
    }
}

/// Bring what boards show of the notebook up to date: what its cards carry, and its pages where it has them.
/// What it shows is saved already: a board that can't take it (one that is full) is no failure of what was done to the notebook.
async fn render(app: &AppHandle, id: &str) {
    let db = &app.state::<AppState>().db;
    match draw(db, id, wants_pages(db).await).await {
        Ok(changed) => for b in changed { boards::announce(app, &b, false, None); },
        Err(e) => tracing::warn!("notebook {id}: redraw: {e}"),
    }
}

/// `lay_out`: give it its pages; without, only pages it has already are redrawn. Everything else on the boards stays.
/// Answers the boards it changed. One that can't take it doesn't stop the others; it is an error for the board asked to be laid out.
async fn draw(db: &SqlitePool, id: &str, lay_out: bool) -> AppResult<Vec<String>> {
    let nb = get(db, id).await?;
    let kept = keep(&nb);
    let (mut changed, mut failed) = (vec![], None);
    for b in boards_of(db, id).await? {
        match draw_on(db, &nb, &kept, &b, lay_out).await {
            Ok(true) => changed.push(b),
            Ok(false) => {}
            Err(e) if lay_out && b == nb.board_id => failed = Some(e),
            Err(e) => tracing::warn!("notebook {id} on board {b}: {e}"),
        }
    }
    failed.map_or(Ok(changed), Err)
}

/// Whether board `b` changed.
async fn draw_on(db: &SqlitePool, nb: &Notebook, kept: &Value, b: &str, lay_out: bool) -> AppResult<bool> {
    let mut tries = 0;
    loop {
        let board = boards::get(db, b).await?;
        let had: Vec<Value> = board.items.and_then(|i| i.as_array().cloned()).unwrap_or_default();
        let mut items = had.clone();
        for i in items.iter_mut().filter(|i| is_card_of(i, &nb.id)) { i["keep"] = kept.clone(); }
        let mut pages = board.pages.clone();
        if b == nb.board_id && (lay_out || has_pages(&board.pages, &had, nb)) {
            items.retain(|i| !drawn_by(i, &nb.id));
            items.extend(page_items(db, nb).await?);
            pages = with_pages(&board.pages, &nb.page_tag, &nb.title);
        }
        if items == had && pages == board.pages { return Ok(false); }
        match boards::update(db, b, &json!({ "items": items, "pages": pages, "baseRev": board.updated_at, "knows": boards::GRID_KINDS })).await {
            Err(AppError::Conflict(_)) if tries < 12 => tries += 1, // someone is drawing: again, on what they drew
            r => return r.map(|_| true),
        }
    }
}

/// The notebook has pages of its own on the board: from before cards, or put there.
fn has_pages(pages: &Value, items: &[Value], nb: &Notebook) -> bool {
    let own = [format!("{SUMMARY_PAGE}{}", nb.page_tag), format!("{TRANSCRIPT_PAGE}{}", nb.page_tag)];
    pages.as_array().into_iter().flatten().any(|p| own.iter().any(|o| p["id"] == o.as_str())) || items.iter().any(|i| drawn_by(i, &nb.id))
}

async fn page_items(db: &SqlitePool, nb: &Notebook) -> AppResult<Vec<Value>> {
    let raw: Option<String> = sqlx::query_scalar("SELECT summary FROM notebooks WHERE id = ?").bind(&nb.id).fetch_one(db).await?;
    let summary = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, src FROM notebook_photos WHERE notebook_id = ?").bind(&nb.id).fetch_all(db).await?;
    let photos = rows.into_iter().filter_map(|(e, src)| photo_size(&src).map(|(w, h)| (e, (board_picture(&src), w, h)))).collect();
    let mut recs: Vec<Recording> = list(db, Some(&nb.board_id)).await?.into_iter().map(|n| Recording { id: n.id, title: n.title, created_at: n.created_at, audio_ms: n.audio_ms }).collect();
    recs.sort_by_key(|r| r.created_at);
    Ok(board_items(&nb.id, &nb.page_tag, &nb.title, nb.created_at, &nb.segments, summary.as_ref(), &nb.speakers, &nb.entries, &photos, &recs))
}

/// The board a notebook made carries its name until someone renames the board. True when it was renamed.
async fn board_follows(db: &SqlitePool, board: &str, old: &str, new: &str) -> AppResult<bool> {
    // The board may be gone while its notebook stays.
    if !boards::get(db, board).await.is_ok_and(|b| b.title == old) { return Ok(false); }
    boards::update(db, board, &json!({ "title": new })).await?;
    Ok(true)
}

/// Any of `{title, speakers: {"0": "Ana"}}`. A name applies to every line, the write-up, the
/// board and the reminders; an empty name gives "Speaker N" back.
pub async fn update(app: &AppHandle, id: &str, v: &Value) -> AppResult<Notebook> {
    let db = &app.state::<AppState>().db;
    let before = get(db, id).await?;
    if let Some(t) = v.get("title").and_then(Value::as_str) {
        let t = t.trim();
        if t.is_empty() { return Err(AppError::Invalid("a notebook needs a title".into())); }
        let t = crate::util::names::cut(t, 200);
        sqlx::query("UPDATE notebooks SET title = ? WHERE id = ?").bind(&t).bind(id).execute(db).await?;
        // The notebook is renamed either way: a board that can't be (a share that ended) doesn't fail it.
        if matches!(board_follows(db, &before.board_id, &before.title, &t).await, Ok(true)) { boards::announce(app, &before.board_id, false, None); }
    }
    if let Some(given) = v.get("speakers").filter(|s| !s.is_null()) {
        let given = given.as_object().ok_or_else(|| AppError::Invalid("speakers must be {\"0\": \"a name\"}, by speaker number from 0".into()))?;
        // As they are now: two people may be naming different speakers.
        let _one = EDITING.lock().await;
        let was = get(db, id).await?.speakers;
        let mut names = was.as_object().cloned().unwrap_or_default();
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
            let (old, new) = (label(i, &was), label(i, &names));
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
    render(app, id).await;
    if v.get("title").is_some() { render_others(app, &before.board_id, id).await; }
    let nb = get(db, id).await?;
    announce(app, &nb);
    Ok(nb)
}

/// What boards show of the notebook goes: its cards (with the write-up they carry), and what was drawn on its pages. Everything
/// else stays, also what is drawn meanwhile. Answers the boards it changed.
async fn off_boards(db: &SqlitePool, nb: &Notebook) -> AppResult<Vec<String>> {
    let mut changed = vec![];
    for b in boards_of(db, &nb.id).await? {
        let own = b == nb.board_id;
        let done = boards::edit(db, &b, |_, items| {
            let n = items.len();
            items.retain(|i| !is_card_of(i, &nb.id) && !(own && i["nb"] == *nb.id));
            Ok(items.len() < n)
        }).await?;
        if done.is_some() { changed.push(b); }
    }
    Ok(changed)
}

/// The notebook and its audio go; its board (with the notes) and done reminders stay.
pub async fn delete(app: &AppHandle, id: &str) -> AppResult<()> {
    let st = app.state::<AppState>();
    let nb = get(&st.db, id).await?;
    for b in off_boards(&st.db, &nb).await? { boards::announce(app, &b, false, None); }
    let mut tx = st.db.begin_with(crate::db::WRITE).await?;
    sqlx::query("DELETE FROM reminders WHERE notebook_id = ? AND done = 0").bind(id).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM notebooks WHERE id = ?").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    // Last: a delete that stops before this has lost no recording.
    let _ = std::fs::remove_file(audio_path(&st.app_data_dir, id));
    UNSAVED.lock().unwrap().remove(id);
    let _ = app.emit("notebooks-changed", json!({ "id": id, "boardId": nb.board_id, "deleted": true }));
    render_others(app, &nb.board_id, id).await;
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
async fn keep_audio(app: &AppHandle, id: &str, samples: Vec<f32>) -> AppResult<Notebook> {
    if samples.len() < RATE / 2 { return Err(AppError::Invalid("the recording is shorter than half a second".into())); }
    let st = app.state::<AppState>();
    let ms = (save_recording(&st.app_data_dir, id, samples)? * 1000 / RATE) as i64;
    sqlx::query("UPDATE notebooks SET has_audio = 1, audio_ms = ?1, segments = '[]', summary = NULL, updated_at = ?2 WHERE id = ?3").bind(ms).bind(now_ts()).bind(id).execute(&st.db).await?;
    let _ = std::fs::remove_file(rec_path(&st.app_data_dir, id));
    // New audio is a new transcript: what was said in the old one (and any mark on it) goes with it.
    edit_entries(&st.db, id, |es| { forget_said(es); Ok(()) }).await?;
    start_processing(app, id, false).await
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
    let _saving = SAVING.lock().await;
    nothing_held(id)?;
    // Not held: the sender still has this one, and there is no Stop to press.
    keep_audio(app, id, samples).await.inspect_err(|_| { UNSAVED.lock().unwrap().remove(id); })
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

/// At start: a notebook the last close found recording or being written up goes on from there (it said "Recording" or
/// "Transcribing" for good), and audio files whose notebook is gone (its board was deleted) are removed.
pub fn sweep(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let st = app.state::<AppState>();
        let left: Vec<(String, String)> = sqlx::query_as("SELECT id, status FROM notebooks WHERE status IN ('recording', 'transcribing', 'summarising')").fetch_all(&st.db).await.unwrap_or_default();
        for (id, status) in left {
            let r = if status == "recording" { record_stop(&app, &id).await } else { start_processing(&app, &id, status == "summarising").await };
            if let Err(e) = r {
                tracing::warn!("notebook {id}, left {status}: {e}");
                // Still on disk (no room to keep it, say): it stays "Recording", and Stop tries again.
                if rec_path(&st.app_data_dir, &id).exists() { continue; }
                let _ = set_status(&app, &id, "failed", "", Some(&plain_reason(&e))).await;
            }
        }
        if crate::db::damaged::kept(&st.app_data_dir) { return; }
        let Ok(dir) = std::fs::read_dir(st.app_data_dir.join("notebooks")) else { return };
        // Not known is not gone: a read that fails removes nothing.
        let Ok(all) = sqlx::query_as::<_, (String, bool)>("SELECT id, has_audio FROM notebooks").fetch_all(&st.db).await else { return };
        for f in dir.flatten() {
            let p = f.path();
            let (Some(id), Some(ext)) = (p.file_stem().and_then(|s| s.to_str()), p.extension().and_then(|e| e.to_str())) else { continue };
            let wanted = all.iter().any(|(n, has_audio)| n == id && (*has_audio || ext == "rec"));
            if matches!(ext, "wav" | "rec") && !wanted {
                let _ = std::fs::remove_file(&p);
            }
        }
    });
}

// ─── Bench mode: photos and readings ─────────────────────────────────────────

/// The biggest photo taken (as a data URL); the panel sends them at most 1600 px across.
const MAX_PHOTO_CHARS: usize = 16 * 1024 * 1024;
const VISION_PROMPT: &str = "You read the number shown on an instrument's display in a photo (a multimeter, a gauge, a scale, a screen). \
Answer with ONLY a JSON object: {\"label\": \"what it measures, e.g. Voltage, Current, pH, Temperature\", \"value\": the number exactly as shown, \
\"unit\": \"its unit as shown, e.g. V, mA, °C, or empty\"}. If the display shows several numbers, answer a JSON list of those objects, one for each. \
If the display shows no number you can read, answer {\"value\": null}. [notebook-vision]";

/// The confirmed readings and the typed notes for the write-up, one a line, at their moment.
fn readings_for_prompt(entries: &[Entry]) -> String {
    let list = |heading: &str, keep: fn(&Entry) -> bool, say: fn(&Entry) -> String| {
        let rows: Vec<String> = timeline(&[], entries).into_iter().filter_map(|m| match m { Moment::Entry(e) if keep(e) => Some(format!("[{}] {}", when_added(e), say(e))), _ => None }).collect();
        if rows.is_empty() { String::new() } else { format!("\n\n{heading}:\n{}", rows.join("\n")) }
    };
    list("Readings (time into the recording, or the clock time)", Entry::is_reading, Entry::reading)
        + &list("Notes typed during the meeting", Entry::is_note, |e| e.text.clone())
}

/// A photo's width and height, from its data URL; none when it is not a picture this app reads.
fn photo_size(src: &str) -> Option<(u32, u32)> {
    let (head, data) = src.split_once(',')?;
    if !head.starts_with("data:image/") { return None; }
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).ok()?;
    image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()
}

/// A picture over this many characters is shrunk for the board (the original stays in `notebook_photos`,
/// served by `GET …/entries/:id/photo`): two 16 MB photos would push a board past the 32 MB a browser or guest page saves.
const BOARD_PICTURE_CHARS: usize = 600 * 1024;
const BOARD_PICTURE_PX: u32 = 1200;

/// The picture as the board holds it: as it is when small, else at most 1200 px across as a JPEG; as it
/// is also when it can't be read or the shrunk one isn't smaller.
fn board_picture(src: &str) -> String {
    if src.len() <= BOARD_PICTURE_CHARS {
        return src.to_string();
    }
    let shrunk = || -> Option<String> {
        let (_, data) = src.split_once(',')?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.thumbnail(BOARD_PICTURE_PX, BOARD_PICTURE_PX).to_rgb8();
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 78).encode_image(&img).ok()?;
        Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(out)))
    };
    shrunk().filter(|s| s.len() < src.len()).unwrap_or_else(|| src.to_string())
}

/// Whether a board item is what the notebook's redraw wrote (`nb` and an id `{notebook}-{n}`); a copy a
/// user pasted keeps `nb` in an older page but has an id of its own, and stays.
fn drawn_by(item: &Value, id: &str) -> bool {
    item["nb"] == id && item["id"].as_str().is_none_or(|x| x.starts_with(&format!("{id}-")))
}
/// New audio: every reading said aloud in the old one goes, kept marks too (their ids belong to the old lines).
pub fn forget_said(es: &mut Vec<Entry>) { es.retain(|e| !e.id.starts_with("say-")); }

/// A new transcript replaces the readings said aloud, except those the user deleted (kept as state `gone`, so
/// they stay deleted) or edited (note no longer "said aloud"): those stay, and no unedited twin is added.
pub fn merge_said(es: &mut Vec<Entry>, said: Vec<Entry>) {
    es.retain(|e| !e.id.starts_with("say-") || e.state == "gone" || e.note.as_deref() != Some("said aloud"));
    let mut kept: Vec<Entry> = es.iter().filter(|e| e.id.starts_with("say-")).cloned().collect();
    let heard = |k: &Entry| k.said.clone().unwrap_or_else(|| k.text.clone());
    // `say-{ms}-{i}` holds when it was said, wherever the user has moved it since.
    let at = |k: &Entry| k.id.split(['-', '+']).nth(1).and_then(|t| t.parse::<i64>().ok()).or(k.ms).unwrap_or(0);
    // First by the words heard, within 2 s (the segments may shift); each kept one answers for one reading only.
    let mut rest = vec![];
    for n in said {
        match kept.iter().position(|k| heard(k) == n.text && (at(k) - n.ms.unwrap_or(0)).abs() <= 2000) {
            Some(i) => { kept.remove(i); }
            None => rest.push(n),
        }
    }
    // Then an edited one heard differently this time: same id (so the same moment) and the same kind of reading.
    // Other words on a deleted one's line are a different reading: they get an id of their own.
    for mut n in rest {
        if let Some(i) = kept.iter().position(|k| k.state != "gone" && k.id.trim_end_matches('+') == n.id && heard(k).starts_with(&n.label)) {
            kept.remove(i);
            continue;
        }
        while es.iter().any(|k| k.id == n.id) { n.id.push('+'); }
        es.push(n);
    }
}

/// Held from reading a notebook's entries or speakers to writing them back.
static EDITING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Change a notebook's entries in one step (the vision model answers while the user edits).
async fn edit_entries<R>(db: &SqlitePool, id: &str, f: impl FnOnce(&mut Vec<Entry>) -> AppResult<R>) -> AppResult<R> {
    let _one = EDITING.lock().await;
    let raw: Option<String> = sqlx::query_scalar("SELECT entries FROM notebooks WHERE id = ?").bind(id).fetch_optional(db).await?;
    let mut es: Vec<Entry> = serde_json::from_str(&raw.ok_or_else(|| AppError::NotFound(format!("notebook {id}")))?).unwrap_or_default();
    let r = f(&mut es)?;
    sqlx::query("UPDATE notebooks SET entries = ?, updated_at = ? WHERE id = ?").bind(serde_json::to_string(&es)?).bind(now_ts()).bind(id).execute(db).await?;
    Ok(r)
}

/// Redraw and tell the windows, answering the notebook.
async fn changed(app: &AppHandle, id: &str) -> AppResult<Notebook> {
    render(app, id).await;
    let nb = get(&app.state::<AppState>().db, id).await?;
    announce(app, &nb);
    Ok(nb)
}

/// `{id?, text?: "pH 7.2", photo?: a data URL, label?, value?, unit?, ms?, takenAt?, read?}`: a reading, a photo, or both,
/// stamped now (and with its moment while recording, or at `ms`). A photo without a number is read by the
/// vision model (unless `read: false`), and the number waits for the user to confirm it. `id?`: the id it is kept under;
/// sent again with the same one, because the answer was lost, it is the same entry, with the words as they are now.
pub async fn add_entry(app: &AppHandle, id: &str, v: &Value) -> AppResult<Notebook> {
    let db = &app.state::<AppState>().db;
    let nb = get(db, id).await?;
    let photo = v["photo"].as_str().filter(|p| !p.is_empty());
    if let Some(p) = photo {
        if p.len() > MAX_PHOTO_CHARS { return Err(AppError::Invalid(format!("the photo is over {} MB", MAX_PHOTO_CHARS >> 20))); }
        if photo_size(p).is_none() { return Err(AppError::Invalid("photo must be a picture as a data URL (data:image/jpeg;base64,…)".into())); }
    }
    let text = v["text"].as_str().unwrap_or("").trim().chars().take(200).collect::<String>();
    if photo.is_none() && text.is_empty() && v["value"].as_f64().is_none() {
        return Err(AppError::Invalid("give a reading as {text: \"pH 7.2\"}, a photo as {photo: a data URL}, or both".into()));
    }
    let now = now_ts();
    let taken = v["takenAt"].as_i64().filter(|t| *t > 0 && *t <= now);
    let eid = match v["id"].as_str() {
        None => new_id(),
        Some(i) if (8..=64).contains(&i.len()) && !i.starts_with("say-") && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') => i.to_string(),
        Some(_) => return Err(AppError::Invalid("id must be 8 to 64 letters, digits or dashes, and not start with say-".into())),
    };
    let mut e = Entry { id: eid.clone(), at: taken.unwrap_or(now), ms: stamp(now, nb.rec_started_at, nb.status == "recording", v["ms"].as_i64().or_else(|| taken.and_then(|t| moment_taken(t, nb.rec_started_at, (nb.status != "recording").then_some(nb.audio_ms).filter(|a| *a > 0))))), photo: photo.is_some(), label: String::new(), value: None, unit: String::new(), text: text.clone(), state: "ok".into(), note: None, said: None };
    if !text.is_empty() {
        match parse_reading(&text) {
            Some((l, n, u)) => { e.label = l; e.value = Some(n); e.unit = u; }
            None => {} // a plain note (or a photo's caption)
        }
    }
    set_fields(&mut e, v);
    let read = photo.is_some() && e.value.is_none() && v["read"].as_bool() != Some(false);
    if read { e.state = "reading".into(); }
    if let Some(p) = photo {
        sqlx::query("INSERT INTO notebook_photos (id, notebook_id, src) VALUES (?, ?, ?) ON CONFLICT(id) DO NOTHING").bind(&e.id).bind(id).bind(p).execute(db).await?;
    }
    let new = edit_entries(db, id, |es| Ok(put_entry(es, e))).await?;
    if read && new { start_reading(app, id, &eid); }
    changed(app, id).await
}

/// Adds `e`; false when it is there already, which then takes only words that are not the same any more. (A photo's own words
/// may be what was read off it since: those give way to a number typed here, nothing else.)
fn put_entry(es: &mut Vec<Entry>, e: Entry) -> bool {
    let Some(was) = es.iter_mut().find(|x| x.id == e.id) else { es.push(e); return true };
    if was.text != e.text && (!was.photo || e.value.is_some()) {
        (was.text, was.label, was.value, was.unit, was.state) = (e.text, e.label, e.value, e.unit, e.state);
    }
    false
}

/// `label`, `unit` and `value` (a number, or null) from the request, where given.
fn set_fields(e: &mut Entry, v: &Value) {
    if let Some(l) = v["label"].as_str() { e.label = l.trim().chars().take(60).collect(); }
    if let Some(u) = v["unit"].as_str() { e.unit = u.trim().chars().take(20).collect(); }
    if v.get("value").is_some() { e.value = v["value"].as_f64().filter(|n| n.is_finite()); }
}

/// The moment asked for in an edit: none (leave it), `Some(None)` (take it out of the recording: `ms: null` over
/// HTTP, or `clearMs: true` from the window, whose command can't tell null from absent) or `Some(Some(ms))`.
fn moment_patch(v: &Value) -> Option<Option<i64>> {
    if v["clearMs"].as_bool() == Some(true) { return Some(None); }
    v.get("ms").map(|m| m.as_i64().map(|m| m.max(0)))
}

/// What [`update_entry`] does to the entry.
fn apply_edit(e: &mut Entry, v: &Value) -> AppResult<()> {
    if v["read"].as_bool() == Some(true) {
        if !e.photo { return Err(AppError::Invalid("only a photo can be read".into())); }
        e.state = "reading".into();
        e.note = None;
        return Ok(());
    }
    if e.id.starts_with("say-") && e.said.is_none() { e.said = Some(e.text.clone()); }
    if let Some(t) = v["text"].as_str().filter(|t| e.is_note() && !t.trim().is_empty() && parse_reading(t).is_none()) {
        e.text = t.trim().chars().take(200).collect();
    } else if let Some(t) = v["text"].as_str() {
        let (l, n, u) = parse_reading(t).ok_or_else(|| AppError::Invalid(format!("no number in \"{}\": write a reading like \"pH 7.2\" or \"14.3 V\"", t.trim())))?;
        (e.text, e.label, e.value, e.unit) = (t.trim().chars().take(200).collect(), l, Some(n), u);
    }
    set_fields(e, v);
    // `ms: null` over HTTP, or `clearMs: true` from the window (a command can't tell null from absent), takes it out of the recording.
    let moved = moment_patch(v);
    if let Some(ms) = moved { e.ms = ms; }
    if moved.is_some() && e.note.as_deref() == Some("said aloud") { e.note = Some("said aloud, moved".into()); } // moved by hand: a new transcript keeps it
    let edited = ["text", "label", "value", "unit"].iter().any(|k| v.get(*k).is_some());
    if edited || v["confirm"].as_bool() == Some(true) {
        if e.value.is_none() && !e.photo && !e.is_note() { return Err(AppError::Invalid("a reading needs a number".into())); }
        e.state = "ok".into();
        e.note = None;
    }
    Ok(())
}

/// `{text?, label?, value?, unit?, ms?, confirm?, read?}`. Any edit (or `confirm: true`) takes a number read
/// off the photo into the readings; `read: true` reads the photo again; `ms` (or null) moves it in the recording.
pub async fn update_entry(app: &AppHandle, id: &str, eid: &str, v: &Value) -> AppResult<Notebook> {
    let db = &app.state::<AppState>().db;
    let read = v["read"].as_bool() == Some(true);
    edit_entries(db, id, |es| {
        let e = es.iter_mut().find(|e| e.id == eid && e.state != "gone").ok_or_else(|| AppError::NotFound(format!("entry {eid} in notebook {id}")))?;
        apply_edit(e, v)
    }).await?;
    if read { start_reading(app, id, eid); }
    changed(app, id).await
}

pub async fn delete_entry(app: &AppHandle, id: &str, eid: &str) -> AppResult<Notebook> {
    let db = &app.state::<AppState>().db;
    edit_entries(db, id, |es| {
        let at = es.iter().position(|e| e.id == eid && e.state != "gone").ok_or_else(|| AppError::NotFound(format!("entry {eid} in notebook {id}")))?;
        // A reading said aloud stays as a hidden mark, or the next transcript would bring it back.
        if eid.starts_with("say-") { es[at].state = "gone".into(); } else { es.remove(at); }
        Ok(())
    }).await?;
    sqlx::query("DELETE FROM notebook_photos WHERE id = ? AND notebook_id = ?").bind(eid).bind(id).execute(db).await?;
    changed(app, id).await
}

/// An entry's photo as `{src (a data URL)}`.
pub async fn get_photo(db: &SqlitePool, id: &str, eid: &str) -> AppResult<Value> {
    let src: Option<String> = sqlx::query_scalar("SELECT src FROM notebook_photos WHERE id = ? AND notebook_id = ?").bind(eid).bind(id).fetch_optional(db).await?;
    Ok(json!({ "src": src.ok_or_else(|| AppError::NotFound(format!("a photo for entry {eid}")))? }))
}

/// The model that reads photos: `notebookVisionProviderId` with `notebookVisionModel` (or its default), else the base zone's.
async fn vision_model(st: &AppState) -> AppResult<(String, String)> {
    let set = |k: &'static str| async move { crate::limit_resume::app_setting(&st.db, k).await.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string) };
    if let Some(pid) = set("notebookVisionProviderId").await {
        let p = crate::knowledge::load_provider(&st.db, &pid).await?;
        let model = set("notebookVisionModel").await.or(p.default_model).ok_or_else(|| AppError::Invalid("pick the model that reads photos (notebookVisionModel)".into()))?;
        return Ok((pid, model));
    }
    let (zone, provider) = crate::commands::messages::base_zone_and_provider(&st.db).await?;
    Ok((provider.id, zone.model))
}

/// Read the number off an entry's photo in the background; it waits as `check` for the user.
fn start_reading(app: &AppHandle, id: &str, eid: &str) {
    let (app, id, eid) = (app.clone(), id.to_string(), eid.to_string());
    tauri::async_runtime::spawn(async move {
        let st = app.state::<AppState>();
        let got = async {
            let src = get_photo(&st.db, &id, &eid).await?["src"].as_str().unwrap_or("").to_string();
            let (pid, model) = vision_model(&st).await?;
            let parts = crate::llm::types::MessageContent::Parts(vec![
                crate::llm::types::ContentPart::Text { text: "What does the display read?".into() },
                crate::llm::types::ContentPart::ImageUrl { image_url: crate::llm::types::ImageUrl { url: src, detail: None } },
            ]);
            crate::brain::complete(&st.db, &st.http, &pid, &model, VISION_PROMPT, parts).await
        }.await;
        let r = edit_entries(&st.db, &id, |es| {
            let Some(e) = es.iter_mut().find(|e| e.id == eid && e.state == "reading") else { return Ok(()) }; // deleted or edited meanwhile
            match got.as_deref().map(parse_vision_all) {
                Ok(all) if !all.is_empty() => {
                    let mut all = all.into_iter();
                    let (l, n, u) = all.next().unwrap();
                    (e.label, e.value, e.unit, e.state) = (l, Some(n), u, "check".into());
                    e.text = e.reading();
                    let (at, ms) = (e.at, e.ms);
                    // The rest of the numbers on the display: one entry each, at the photo's moment, to check.
                    let more: Vec<Entry> = all.map(|(label, n, unit)| { let mut x = Entry { id: new_id(), at, ms, photo: false, label, value: Some(n), unit, text: String::new(), state: "check".into(), note: Some("read off the same photo".into()), said: None }; x.text = x.reading(); x }).collect();
                    let pos = es.iter().position(|x| x.id == eid).unwrap() + 1;
                    es.splice(pos..pos, more);
                }
                Ok(_) => { e.state = "failed".into(); e.note = Some("no number could be read off the photo: type it".into()); }
                Err(err) => { e.state = "failed".into(); e.note = Some(format!("couldn't read the photo: {err}")); }
            }
            Ok(())
        }).await;
        if let Err(e) = r.and(changed(&app, &id).await.map(|_| ())) { tracing::warn!("notebook {id}: reading a photo: {e}"); }
    });
}

// ─── Recording on this computer ──────────────────────────────────────────────

fn rec_key(id: &str) -> String { format!("notebook:{id}") }

/// Record from the computer's microphone (as dictation does) until `record_stop`; or, `in_page`, mark that a
/// phone or browser page has started recording (it sends the audio with PUT …/audio when it stops), so photos
/// and readings added meanwhile are stamped with their moment. Earlier entries lose their moment in the old recording.
pub async fn record_start(app: &AppHandle, id: &str, device: Option<String>, in_page: bool) -> AppResult<Notebook> {
    let st = app.state::<AppState>();
    get(&st.db, id).await?;
    let _saving = SAVING.lock().await;
    nothing_held(id)?;
    if !in_page {
        let mut sessions = st.voice_sessions.lock().await;
        if !sessions.is_empty() { return Err(AppError::Invalid("the microphone is already recording (dictation or another notebook)".into())); }
        let handle = tokio::task::spawn_blocking(move || crate::audio::start_capture(device)).await.map_err(|e| AppError::Other(format!("couldn't start recording: {e}")))??;
        let _ = std::fs::remove_file(rec_path(&st.app_data_dir, id));
        sessions.insert(rec_key(id), handle);
        drop(sessions);
        keep_safe(app, id);
        live_words(app, id);
    }
    edit_entries(&st.db, id, |es| { for e in es.iter_mut() { e.ms = None; } Ok(()) }).await?;
    sqlx::query("UPDATE notebooks SET rec_started_at = ? WHERE id = ?").bind(now_ts()).bind(id).execute(&st.db).await?;
    set_status(app, id, "recording", "", None).await
}

/// Stop recording, keep the audio, and transcribe it.
pub async fn record_stop(app: &AppHandle, id: &str) -> AppResult<Notebook> {
    let _saving = SAVING.lock().await;
    let st = app.state::<AppState>();
    let Some(handle) = st.voice_sessions.lock().await.remove(&rec_key(id)) else {
        // A page's recording that ended without its audio (the page failed or went away): stop showing it as recording.
        let nb = get(&st.db, id).await?;
        if nb.status != "recording" { return Err(AppError::NotFound(format!("notebook {id} is not recording"))); }
        // One made on this computer that a close, or a save that failed, cut off: what is on disk.
        if let Some(samples) = cut_off(&st.app_data_dir, id) {
            return keep_audio(app, id, samples).await;
        }
        return set_status(app, id, if nb.segments.is_empty() { "new" } else { "ready" }, "", None).await;
    };
    live_clear(id);
    let samples = tokio::task::spawn_blocking(move || crate::audio::stop_capture(handle)).await.map_err(|e| AppError::Other(format!("couldn't stop recording: {e}")))??;
    keep_audio(app, id, samples).await
}

/// Seconds recorded so far and the input level, while recording.
pub async fn record_level(app: &AppHandle, id: &str) -> f32 {
    app.state::<AppState>().voice_sessions.lock().await.get(&rec_key(id)).map_or(0.0, |h| h.level())
}

// ─── Live words while recording on this computer ─────────────────────────────

/// What the live preview shows for each recording: (words, a quiet note).
static LIVE: Mutex<Option<std::collections::HashMap<String, (String, Option<String>)>>> = Mutex::new(None);
fn live_get(id: &str) -> (String, Option<String>) { LIVE.lock().unwrap().as_ref().and_then(|m| m.get(id).cloned()).unwrap_or_default() }
fn live_set(id: &str, words: &str, note: Option<&str>) {
    LIVE.lock().unwrap().get_or_insert_with(Default::default).insert(id.to_string(), (words.to_string(), note.map(str::to_string)));
}
fn live_clear(id: &str) { if let Some(m) = LIVE.lock().unwrap().as_mut() { m.remove(id); } }

/// How often the newest audio is read, and how much is read in one go. Each pass transcribes at most
/// `LIVE_CHUNK` of audio (never the hour so far), so the cost stays flat however long the recording runs.
const LIVE_EVERY: std::time::Duration = std::time::Duration::from_secs(3);
const LIVE_CHUNK: usize = RATE * 10;
/// The preview keeps this many characters: it is a glance, the transcript has the rest.
const LIVE_SHOWN: usize = 600;

/// Where to close a chunk: once the audio since the last one reaches `LIVE_CHUNK`, at the quietest 100 ms between 6 s and
/// the end, so a word is not cut in half. None while it is shorter.
pub fn live_cut(window: &[f32]) -> Option<usize> {
    if window.len() < LIVE_CHUNK { return None; }
    let win = RATE / 10;
    let energy = |s: usize| window[s..s + win].iter().map(|v| v * v).sum::<f32>();
    let at = (RATE * 6..=window.len() - win).step_by(win / 2).min_by(|a, b| energy(*a).total_cmp(&energy(*b)))?;
    Some(at + win / 2)
}

/// Words so far: what was settled, then the newest guess, with the markers whisper writes for silence left out.
pub fn live_join(settled: &str, next: &str) -> String {
    let noise = regex::Regex::new(r"^[\[(][^\])]*[\])]$").unwrap();
    let next = next.trim();
    if next.is_empty() || noise.is_match(next) { return settled.trim().to_string(); }
    if settled.trim().is_empty() { next.to_string() } else { format!("{} {next}", settled.trim()) }
}

/// The last `max` characters, starting at a whole word.
pub fn live_last(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max { return text.to_string(); }
    let cut: String = text.chars().skip(n - max).collect();
    format!("…{}", cut.split_once(' ').map_or(cut.as_str(), |(_, rest)| rest))
}

/// Read the newest audio of a recording on this computer every few seconds and show the words as a preview. It only
/// ever reads: Stop's transcript stays the truth and replaces it. Off by default (`notebookLiveWords`); with no speech
/// model it says so once, quietly.
fn live_words(app: &AppHandle, id: &str) {
    let (app, id) = (app.clone(), id.to_string());
    tauri::async_runtime::spawn(async move {
        let st = app.state::<AppState>();
        if !crate::limit_resume::app_setting(&st.db, "notebookLiveWords").await.as_bool().unwrap_or(false) { return; }
        let (url, key, model, lang) = match transcriber(&st).await {
            Ok(t) => t,
            Err(_) => { live_set(&id, "", Some("Live words need a speech model: Settings, Dictation, On this computer.")); changed_quiet(&app, &id).await; return; }
        };
        let (mut cursor, mut settled, mut failed) = (0usize, String::new(), 0);
        loop {
            tokio::time::sleep(LIVE_EVERY).await;
            let (window, total) = match st.voice_sessions.lock().await.get(&rec_key(&id)) { Some(h) => h.tail(cursor), None => break };
            let src_per_sample = if window.is_empty() { 1.0 } else { (total - cursor) as f64 / window.len() as f64 };
            let mut rest = &window[..];
            let result: AppResult<String> = async {
                while let Some(cut) = live_cut(rest) {
                    settled = live_join(&settled, &live_say(&st, &url, &key, &model, &lang, &rest[..cut]).await?);
                    cursor += (cut as f64 * src_per_sample) as usize;
                    rest = &rest[cut..];
                }
                if rest.len() < RATE { return Ok(live_join(&settled, "")); }
                Ok(live_join(&settled, &live_say(&st, &url, &key, &model, &lang, rest).await?))
            }.await;
            match result {
                Ok(text) => { failed = 0; live_set(&id, &live_last(&text, LIVE_SHOWN), None); changed_quiet(&app, &id).await; }
                Err(e) => { failed += 1; tracing::debug!("notebook {id}: live words: {e}"); if failed >= 3 { break; } }
            }
        }
        live_clear(&id);
        changed_quiet(&app, &id).await;
    });
}

async fn live_say(st: &AppState, url: &str, key: &Option<String>, model: &str, lang: &Option<String>, part: &[f32]) -> AppResult<String> {
    let wav = crate::commands::voice::encode_wav(part)?;
    Ok(crate::stt_api::transcribe_via_provider(&st.http, url, key.as_deref(), model, wav, "live.wav", lang.as_deref(), false).await?.text)
}

async fn changed_quiet(app: &AppHandle, id: &str) {
    if let Ok(nb) = get(&app.state::<AppState>().db, id).await { announce(app, &nb); }
}

// ─── Transcribe, tell speakers apart, write up ───────────────────────────────

static RUNNING: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Transcribe (again) in the background, or with `write_up_only` only write it up again (after confirming
/// readings, say); the notebook's status says how far it is.
pub async fn start_processing(app: &AppHandle, id: &str, write_up_only: bool) -> AppResult<Notebook> {
    let st = app.state::<AppState>();
    let nb = get(&st.db, id).await?;
    if write_up_only && nb.segments.is_empty() && !nb.entries.iter().any(|e| e.is_reading() || e.is_note()) {
        return Err(AppError::Invalid("there is nothing to write up yet: record, or add a reading".into()));
    }
    if !write_up_only && !nb.has_audio { return Err(AppError::Invalid("there is no audio to transcribe: record or import some first".into())); }
    if !RUNNING.lock().unwrap().get_or_insert_with(HashSet::new).insert(id.to_string()) {
        return Ok(nb);
    }
    let nb = set_status(app, id, if write_up_only { "summarising" } else { "transcribing" }, "", None).await?;
    let (app, id) = (app.clone(), id.to_string());
    tauri::async_runtime::spawn(async move {
        let done = if write_up_only { write_up(&app, &id).await } else { process(&app, &id).await };
        if let Err(e) = done {
            tracing::warn!("notebook {id} failed: {e}");
            let _ = set_status(&app, &id, "failed", "", Some(&plain_reason(&e))).await;
        }
        RUNNING.lock().unwrap().get_or_insert_with(HashSet::new).remove(&id);
    });
    Ok(nb)
}

/// What the notebook panel says when processing failed: the reason, without the "invalid input: " prefix.
fn plain_reason(e: &AppError) -> String {
    let s = e.to_string();
    s.strip_prefix("invalid input: ").unwrap_or(&s).to_string()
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
        "download a speech model first: Settings → Dictation → Dictation on your computer".into()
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

/// How long to wait for one 30-second part, and for the write-up: far more than a slow computer needs. Without an
/// end, a server that takes the audio and never answers leaves the notebook "Transcribing" with every button off.
const PART_MINUTES: u64 = 10;
const WRITE_UP_MINUTES: u64 = 30;

async fn in_time<T>(minutes: u64, who: &str, work: impl std::future::Future<Output = T>) -> AppResult<T> {
    tokio::time::timeout(std::time::Duration::from_secs(minutes * 60), work).await
        .map_err(|_| AppError::Other(format!("{who} did not answer in {minutes} minutes: the audio and the transcript so far are kept, try again")))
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
            let part = crate::stt_api::transcribe_via_provider(&st.http, &url, key.as_deref(), &model, wav.clone(), "notebook.wav", lang.as_deref(), true);
            match in_time(PART_MINUTES, "the transcriber", part).await? {
                Ok(t) => break t,
                Err(e) if tries < 2 => { tries += 1; tracing::warn!("notebook {id} part {} failed, trying again: {e}", i + 1); }
                Err(e) => return Err(AppError::Other(format!("couldn't transcribe part {} of {n}: {e}", i + 1))),
            }
        };
        let mut placed = place_segments(&t.segments, offset, len);
        if placed.is_empty() && t.segments.is_empty() && !t.text.trim().is_empty() {
            placed.push(Seg { start: offset, end: offset + len, speaker: 0, text: t.text.trim().to_string(), label: None });
        }
        segs.extend(placed);
        save_segments(db, id, &segs).await?; // words appear part by part
    }
    let by_provider = crate::limit_resume::app_setting(db, "notebookProviderSpeakers").await.as_bool().unwrap_or(true)
        .then(|| provider_speakers(&segs.iter().map(|s| s.label.as_deref()).collect::<Vec<_>>())).flatten();
    if let Some(who) = by_provider {
        for (s, w) in segs.iter_mut().zip(who) { s.speaker = w; }
    } else {
        set_status(app, id, "transcribing", "telling speakers apart", None).await?;
        let prints: Vec<Option<Vec<f64>>> = segs.iter().map(|s| {
            let (a, b) = ((s.start as usize * RATE / 1000).min(samples.len()), (s.end as usize * RATE / 1000).min(samples.len()));
            diarise::voice_print(&samples[a..b])
        }).collect();
        for (s, who) in segs.iter_mut().zip(diarise::speakers_for(&prints)) { s.speaker = who; }
    }
    save_segments(db, id, &segs).await?;
    let said = spoken_entries(&segs, now_ts());
    edit_entries(db, id, |es| { merge_said(es, said); Ok(()) }).await?;
    render(app, id).await;
    write_up(app, id).await
}

/// The write-up from the transcript and the readings, onto the board, and its to-dos as reminders.
async fn write_up(app: &AppHandle, id: &str) -> AppResult<()> {
    let st = app.state::<AppState>();
    let db = &st.db;
    let nb = get(db, id).await?;
    let segs = nb.segments.clone();
    if segs.is_empty() && !nb.entries.iter().any(|e| e.is_reading() || e.is_note()) {
        set_status(app, id, "ready", "", Some("no speech was heard")).await?;
        return Ok(());
    }
    set_status(app, id, "summarising", "writing up", None).await?;
    let note = match summarise(&st, &nb.title, &segs, &nb.entries).await {
        Ok(s) => {
            sqlx::query("UPDATE notebooks SET summary = ? WHERE id = ?").bind(s.to_string()).bind(id).execute(db).await?;
            let mut nb = nb.clone();
            // The title as it is now: the write-up can take a while, and a rename meanwhile is the user's.
            let current = get(db, id).await?.title;
            if let Some(t) = title_from_write_up(&s).filter(|_| is_default_title(&current)) {
                sqlx::query("UPDATE notebooks SET title = ? WHERE id = ? AND title = ?").bind(&t).bind(id).bind(&current).execute(db).await?;
                if board_follows(db, &nb.board_id, &current, &t).await? { boards::announce(app, &nb.board_id, false, None); }
            }
            // The speakers too: they may have been named while it was written.
            (nb.title, nb.speakers) = { let now = get(db, id).await?; (now.title, now.speakers) };
            let todos: Vec<Value> = named_value(&s, &nb.speakers)["todos"].as_array().cloned().unwrap_or_default();
            crate::reminders::from_todos(db, id, &nb.board_id, &nb.title, &todos).await?;
            let _ = app.emit("reminders-changed", json!({ "id": id })); // the open panel lists them without a reload
            None
        }
        Err(e) => Some(format!("the transcript is done, but the write-up couldn't be made: {e}")),
    };
    render(app, id).await;
    render_others(app, &nb.board_id, id).await; // their list of the recordings shows this one's length
    set_status(app, id, "ready", "", note.as_deref()).await?;
    Ok(())
}

/// The write-up, from the base zone's model.
async fn summarise(st: &AppState, title: &str, segs: &[Seg], entries: &[Entry]) -> AppResult<Value> {
    let mut transcript = lines(segs).iter().map(|l| format!("[{}] Speaker {}: {}", clock(l.start), l.speaker + 1, l.text)).collect::<Vec<_>>().join("\n");
    let readings = readings_for_prompt(entries);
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
{{\"title\": \"a title of 2 to 6 words for this meeting\", \"summary\": \"3 to 6 sentences: what it was about and where it ended up\",\n \"decisions\": [\"each thing that was decided, one short sentence each\"],\n \
\"todos\": [{{\"text\": \"the action, starting with a verb\", \"who\": \"Speaker N or a name, or null\", \"due\": \"YYYY-MM-DD or YYYY-MM-DDTHH:MM if a day or time was said (work out words like Friday from today), else null\"}}]}}\n\
Use empty lists when there are none. Refer to people as the transcript does. Speaker numbers can be wrong when two voices are alike, so when the talk shows who someone is (\"Karen, can you…\" then an answer, \"I'm Samantha\", \"thanks, Daniel\"), use that name for \"who\" and in the summary instead of \"Speaker N\".{}\n\nTranscript:\n{transcript}{readings}",
        if readings.is_empty() { "" } else { " The summary also gives the readings taken (below the transcript): what was read, the values, and how they changed." }
    );
    let reply = in_time(WRITE_UP_MINUTES, "the model", crate::project_setup::complete(&st.db, &st.http, None, prompt, 2048)).await??;
    parse_summary(&reply).ok_or_else(|| AppError::Other(format!("the model's answer was not the write-up asked for: {}", reply.chars().take(200).collect::<String>())))
}

// ─── Commands (the window); the same bodies as the HTTP routes ───────────────

fn obj(pairs: &[(&str, Value)]) -> Value {
    Value::Object(pairs.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.to_string(), v.clone())).collect())
}

#[tauri::command(root = "crate")]
pub async fn list_notebooks(state: tauri::State<'_, AppState>, board_id: Option<String>, brief: Option<bool>) -> AppResult<Vec<Notebook>> {
    if brief == Some(true) { return list_brief(&state.db, board_id.as_deref()).await; }
    list(&state.db, board_id.as_deref()).await
}

#[tauri::command(root = "crate")]
pub async fn get_notebook(state: tauri::State<'_, AppState>, notebook_id: String) -> AppResult<Notebook> {
    get(&state.db, &notebook_id).await
}

#[tauri::command(root = "crate")]
pub async fn create_notebook(app: AppHandle, title: Option<String>, board_id: Option<String>, project_id: Option<String>, new: Option<bool>, card: Option<Value>) -> AppResult<Notebook> {
    create(&app, &obj(&[("title", json!(title)), ("boardId", json!(board_id)), ("projectId", json!(project_id)), ("new", json!(new)), ("card", card.unwrap_or(Value::Null))])).await
}

#[tauri::command(root = "crate")]
pub async fn place_notebook_card(app: AppHandle, notebook_id: String, board_id: Option<String>, x: Option<f64>, y: Option<f64>, w: Option<f64>, h: Option<f64>, page: Option<u64>, tab: Option<String>, once: Option<bool>) -> AppResult<Value> {
    card(&app, &notebook_id, &json!({ "boardId": board_id, "x": x, "y": y, "w": w, "h": h, "page": page, "tab": tab, "once": once })).await
}

#[tauri::command(root = "crate")]
pub async fn lay_out_notebook(app: AppHandle, notebook_id: String) -> AppResult<Notebook> {
    lay_out(&app, &notebook_id).await
}

#[tauri::command(root = "crate")]
pub async fn update_notebook(app: AppHandle, notebook_id: String, title: Option<String>, speakers: Option<Value>) -> AppResult<Notebook> {
    update(&app, &notebook_id, &obj(&[("title", json!(title)), ("speakers", speakers.unwrap_or(Value::Null))])).await
}

#[tauri::command(root = "crate")]
pub async fn delete_notebook(app: AppHandle, notebook_id: String) -> AppResult<()> {
    delete(&app, &notebook_id).await
}

#[tauri::command(root = "crate")]
pub async fn set_notebook_audio(app: AppHandle, notebook_id: String, path: Option<String>, src: Option<String>, name: Option<String>) -> AppResult<Notebook> {
    set_audio(&app, &notebook_id, &obj(&[("path", json!(path)), ("src", json!(src)), ("name", json!(name))])).await
}

#[tauri::command(root = "crate")]
pub async fn get_notebook_audio(app: AppHandle, notebook_id: String) -> AppResult<Value> {
    get_audio(&app, &notebook_id).await
}

#[tauri::command(root = "crate")]
pub async fn delete_notebook_audio(app: AppHandle, notebook_id: String) -> AppResult<Notebook> {
    delete_audio(&app, &notebook_id).await
}

#[tauri::command(root = "crate")]
pub async fn process_notebook(app: AppHandle, notebook_id: String, write_up: Option<bool>) -> AppResult<Notebook> {
    start_processing(&app, &notebook_id, write_up.unwrap_or(false)).await
}

#[tauri::command(root = "crate")]
pub async fn start_notebook_recording(app: AppHandle, notebook_id: String, device_name: Option<String>, in_page: Option<bool>) -> AppResult<Notebook> {
    record_start(&app, &notebook_id, device_name, in_page.unwrap_or(false)).await
}

#[tauri::command(root = "crate")]
#[allow(clippy::too_many_arguments)]
pub async fn add_notebook_entry(app: AppHandle, notebook_id: String, id: Option<String>, text: Option<String>, photo: Option<String>, label: Option<String>, value: Option<f64>, unit: Option<String>, ms: Option<i64>, taken_at: Option<i64>, read: Option<bool>) -> AppResult<Notebook> {
    add_entry(&app, &notebook_id, &obj(&[("id", json!(id)), ("text", json!(text)), ("photo", json!(photo)), ("label", json!(label)), ("value", json!(value)), ("unit", json!(unit)), ("ms", json!(ms)), ("takenAt", json!(taken_at)), ("read", json!(read))])).await
}

/// From the window a null `value` or `ms` reads as not given; `clearMs: true` takes the moment out. The HTTP route takes null.
#[tauri::command(root = "crate")]
#[allow(clippy::too_many_arguments)]
pub async fn update_notebook_entry(app: AppHandle, notebook_id: String, entry_id: String, text: Option<String>, label: Option<String>, value: Option<f64>, unit: Option<String>, ms: Option<i64>, clear_ms: Option<bool>, confirm: Option<bool>, read: Option<bool>) -> AppResult<Notebook> {
    update_entry(&app, &notebook_id, &entry_id, &obj(&[("text", json!(text)), ("label", json!(label)), ("value", json!(value)), ("unit", json!(unit)), ("ms", json!(ms)), ("clearMs", json!(clear_ms)), ("confirm", json!(confirm)), ("read", json!(read))])).await
}

#[tauri::command(root = "crate")]
pub async fn delete_notebook_entry(app: AppHandle, notebook_id: String, entry_id: String) -> AppResult<Notebook> {
    delete_entry(&app, &notebook_id, &entry_id).await
}

#[tauri::command(root = "crate")]
pub async fn get_notebook_photo(state: tauri::State<'_, AppState>, notebook_id: String, entry_id: String) -> AppResult<Value> {
    get_photo(&state.db, &notebook_id, &entry_id).await
}

#[tauri::command(root = "crate")]
pub async fn stop_notebook_recording(app: AppHandle, notebook_id: String) -> AppResult<Notebook> {
    record_stop(&app, &notebook_id).await
}

#[tauri::command(root = "crate")]
pub async fn notebook_recording_level(app: AppHandle, notebook_id: String) -> AppResult<f32> {
    Ok(record_level(&app, &notebook_id).await)
}

#[tauri::command(root = "crate")]
pub async fn list_reminders(state: tauri::State<'_, AppState>, notebook_id: Option<String>, pending: Option<bool>) -> AppResult<Vec<crate::reminders::Reminder>> {
    crate::reminders::list(&state.db, notebook_id.as_deref(), pending.unwrap_or(false)).await
}

#[tauri::command(root = "crate")]
pub async fn create_reminder(app: AppHandle, state: tauri::State<'_, AppState>, title: String, body: Option<String>, due_at: i64, board_id: Option<String>, notebook_id: Option<String>) -> AppResult<crate::reminders::Reminder> {
    let r = crate::reminders::create(&state.db, &obj(&[("title", json!(title)), ("body", json!(body)), ("dueAt", json!(due_at)), ("boardId", json!(board_id)), ("notebookId", json!(notebook_id))])).await?;
    let _ = app.emit("reminders-changed", json!({ "id": r.id }));
    Ok(r)
}

#[tauri::command(root = "crate")]
pub async fn update_reminder(app: AppHandle, state: tauri::State<'_, AppState>, reminder_id: String, title: Option<String>, body: Option<String>, due_at: Option<i64>, done: Option<bool>) -> AppResult<crate::reminders::Reminder> {
    let r = crate::reminders::update(&state.db, &reminder_id, &obj(&[("title", json!(title)), ("body", json!(body)), ("dueAt", json!(due_at)), ("done", json!(done))])).await?;
    let _ = app.emit("reminders-changed", json!({ "id": r.id }));
    Ok(r)
}

/// "Make this a schedule": `{zoneId?, projectId?, name?, repeat?, runAt?, intervalMinutes?, timeOfDay?, weekdays?}`.
#[tauri::command(root = "crate")]
#[allow(clippy::too_many_arguments)]
pub async fn schedule_reminder(app: AppHandle, reminder_id: String, zone_id: Option<String>, project_id: Option<String>, name: Option<String>, repeat: Option<String>, run_at: Option<i64>, interval_minutes: Option<i64>, time_of_day: Option<String>, weekdays: Option<Vec<u32>>) -> AppResult<Value> {
    crate::reminders::make_schedule(&app, &reminder_id, &obj(&[("zoneId", json!(zone_id)), ("projectId", json!(project_id)), ("name", json!(name)), ("repeat", json!(repeat)), ("runAt", json!(run_at)), ("intervalMinutes", json!(interval_minutes)), ("timeOfDay", json!(time_of_day)), ("weekdays", json!(weekdays))]), None).await
}

/// "Run an automation": `{automationId, event?}`.
#[tauri::command(root = "crate")]
pub async fn run_reminder_automation(app: AppHandle, reminder_id: String, automation_id: String, event: Option<Value>) -> AppResult<Value> {
    crate::reminders::run_automation(&app, &reminder_id, &obj(&[("automationId", json!(automation_id)), ("event", json!(event))])).await
}

#[tauri::command(root = "crate")]
pub async fn delete_reminder(app: AppHandle, state: tauri::State<'_, AppState>, reminder_id: String) -> AppResult<()> {
    crate::reminders::delete(&state.db, &reminder_id).await?;
    let _ = app.emit("reminders-changed", json!({ "id": reminder_id }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stt_api::TranscriptSegment;

    fn seg(start: i64, end: i64, speaker: usize, text: &str) -> Seg { Seg { start, end, speaker, text: text.into(), label: None } }
    fn ts(start: f64, end: f64, text: &str) -> TranscriptSegment { serde_json::from_value(json!({"start": start, "end": end, "text": text})).unwrap() }

    #[tokio::test]
    async fn a_transcriber_that_never_answers_is_given_up_on() {
        let e = in_time(0, "the transcriber", std::future::pending::<()>()).await.unwrap_err();
        assert!(plain_reason(&e).starts_with("the transcriber did not answer"), "{e}");
    }

    /// What the recorder writes down as it goes reads back as the recording, in order.
    #[test]
    fn a_line_with_no_number_is_a_note_in_the_write_up_not_the_table() {
        let e: Entry = serde_json::from_value(serde_json::json!({ "id": "n", "at": 0, "ms": 5000, "text": "Ask Sam for the lab slides", "state": "ok" })).unwrap();
        assert!(e.is_note() && !e.is_reading());
        let got = readings_for_prompt(std::slice::from_ref(&e));
        assert!(got.contains("Notes typed") && got.contains("Ask Sam") && !got.contains("Readings ("));
        let page = serde_json::to_string(&board_items("nb", "", "t", 0, &[], None, &serde_json::json!({}), &[e], &HashMap::new(), &[])).unwrap();
        assert!(page.contains("Notes") && page.contains("Note: Ask Sam") && !page.contains("Readings"));
    }

    #[test]
    fn a_recording_is_on_disk_as_it_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let path = rec_path(dir.path(), "n");
        assert!(read_rec(&path).is_none());
        append_rec(&path, &[0.0, 0.5]).unwrap();
        append_rec(&path, &[-1.0, 2.0]).unwrap();
        let back = read_rec(&path).unwrap();
        assert!(back.iter().zip([0.0, 0.5, -1.0, 1.0]).all(|(a, b)| (a - b).abs() < 1e-3) && back.len() == 4, "{back:?}");
    }

    /// With the disk full, Stop could not keep the audio and dropped it: only what had reached the disk before was left.
    #[test]
    fn a_recording_that_could_not_be_saved_is_still_there_for_the_next_stop() {
        let dir = tempfile::tempdir().unwrap();
        append_rec(&rec_path(dir.path(), "full"), &vec![0.1; RATE]).unwrap();
        std::fs::write(dir.path().join("shut"), "").unwrap(); // a file where a folder must be: every write under it fails
        assert!(save_recording(&dir.path().join("shut"), "full", vec![0.1; RATE * 3]).is_err());
        assert!(matches!(nothing_held("full"), Err(AppError::Conflict(_))), "other audio put in its place would drop it");
        assert_eq!(cut_off(dir.path(), "full").unwrap().len(), RATE * 3, "all of it, not the part on disk");
        assert_eq!(cut_off(dir.path(), "full").unwrap().len(), RATE, "handed over once");
        assert!(nothing_held("full").is_ok());
        assert_eq!(save_recording(dir.path(), "full", vec![0.1; RATE * 3]).unwrap(), RATE * 3);
        assert!(audio_path(dir.path(), "full").exists());
        assert!(cut_off(dir.path(), "none").is_none());
    }

    #[test]
    fn a_failed_notebook_shows_the_reason_not_the_error_type() {
        assert_eq!(plain_reason(&AppError::Invalid("download a speech model first".into())), "download a speech model first");
        assert!(!plain_reason(&AppError::Other("boom".into())).starts_with("invalid input"));
    }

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
        // "Speaker 12" has no name: it is not "Speaker 1" with a 2 after it. A name is put in once.
        assert_eq!(named("Speaker 1, Speaker 12, Speaker 3x", &json!({"0": "明子", "2": "Speaker 1"})), "明子, Speaker 12, Speaker 1x");
        let s = named_value(&json!({"todos": [{"text": "Call", "who": "Speaker 1", "due": null}]}), &names);
        assert_eq!(s["todos"][0]["who"], "Ana");
        assert_eq!(s["todos"][0]["due"], Value::Null);
    }

    #[test]
    fn a_providers_labels_are_numbered_in_the_order_heard() {
        let who = |l: &[Option<&str>]| provider_speakers(l);
        assert_eq!(who(&[Some("A"), Some("B"), Some("a "), Some("C"), Some("b")]), Some(vec![0, 1, 0, 2, 1]));
        assert_eq!(who(&[Some("SPEAKER_01"), Some("Speaker_00"), Some(" speaker_01 ")]), Some(vec![0, 1, 0]));
        // A segment with no label takes the one before; leading ones take the first label heard.
        assert_eq!(who(&[None, Some("Ana"), None, Some("Tom"), Some("")]), Some(vec![0, 0, 0, 1, 1]));
        // Nothing labelled: the voice-print splitter decides.
        assert_eq!(who(&[None, Some("  ")]), None);
        assert_eq!(who(&[]), None);
    }

    #[test]
    fn a_label_travels_with_its_segment() {
        let t: TranscriptSegment = serde_json::from_value(json!({"start": 0.0, "end": 2.0, "text": " Hi.", "speaker": "B"})).unwrap();
        assert_eq!(place_segments(&[t], 5_000, 30_000)[0].label.as_deref(), Some("B"));
    }

    #[test]
    fn a_second_recording_has_pages_of_its_own_and_the_board_lists_them() {
        let pages = with_pages(&with_pages(&json!([]), "", "First"), "-ab12cd34", "Lab visit, Tuesday afternoon");
        let ids: Vec<&str> = pages.as_array().unwrap().iter().filter_map(|p| p["id"].as_str()).collect();
        assert_eq!(ids, ["p1", "nb-summary", "nb-transcript", "nb-summary-ab12cd34", "nb-transcript-ab12cd34"]);
        assert_eq!(pages[3]["name"], "Summary: Lab visit, Tuesday after");
        assert_eq!(with_pages(&pages, "", "First").as_array().unwrap().len(), 5, "no page twice");
        let recs = [Recording { id: "a".into(), title: "First".into(), created_at: 0, audio_ms: 65_000 }, Recording { id: "b".into(), title: "Second".into(), created_at: 1, audio_ms: 0 }];
        let items = board_items("b", "-x", "Second", 1, &[seg(0, 1000, 0, "Hi.")], None, &json!({}), &[], &HashMap::new(), &recs);
        let texts: Vec<&str> = items.iter().filter_map(|i| i["s"].as_str()).collect();
        assert!(texts.iter().any(|t| t.starts_with("- First") && t.ends_with("1:05")), "{texts:?}");
        assert!(texts.iter().any(|t| t.starts_with("> Second") && t.ends_with("no audio")));
        assert!(items.iter().all(|i| i["pg"].as_str().unwrap().ends_with("-x")), "every item on this recording's own pages");
        let alone = board_items("a", "", "First", 0, &[], None, &json!({}), &[], &HashMap::new(), &recs[..1]);
        assert!(!alone.iter().any(|i| i["s"] == "Recordings on this board"), "one recording lists nothing");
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
    fn a_notebook_is_named_from_its_write_up_unless_someone_named_it() {
        assert!(is_default_title("Notebook 14 Dec 01:56"));
        assert!(!is_default_title("Notebook for Ana"));
        assert!(!is_default_title("Weekly sync"));
        assert_eq!(title_from_write_up(&json!({"title": " \"Launch plan\" ", "summary": "x"})).unwrap(), "Launch plan");
        assert_eq!(title_from_write_up(&json!({"summary": "We planned the launch. Then lunch."})).unwrap(), "We planned the launch");
        assert!(title_from_write_up(&json!({"summary": ""})).is_none());
        assert_eq!(parse_summary("{\"title\": \"Launch\", \"summary\": \"s\"}").unwrap()["title"], "Launch");
    }

    #[test]
    fn the_board_shows_names_and_marks_its_own_items() {
        let segs = [seg(0, 2000, 0, "Hi."), seg(65_000, 66_000, 1, "Bye.")];
        let summary = json!({"summary": "Short.", "decisions": ["Go"], "todos": [{"text": "Write it", "who": "Speaker 1", "due": "2026-12-15"}]});
        let items = board_items("nb1", "", "Standup", 0, &segs, Some(&summary), &json!({"0": "Ana"}), &[], &HashMap::new(), &[]);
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

    fn entry(id: &str, at: i64, ms: Option<i64>, text: &str) -> Entry {
        let (label, value, unit) = parse_reading(text).map_or((String::new(), None, String::new()), |(l, v, u)| (l, Some(v), u));
        Entry { id: id.into(), at, ms, photo: text.is_empty(), label, value, unit, text: text.into(), state: "ok".into(), note: None, said: None }
    }

    #[test]
    fn readings_are_read_from_how_people_write_them() {
        let r = |t: &str| parse_reading(t).map(|(l, v, u)| (l, v, u));
        let p = |l: &str, v: f64, u: &str| Some((l.to_string(), v, u.to_string()));
        assert_eq!(r("pH 7.2"), p("pH", 7.2, ""));
        assert_eq!(r("14.3 V"), p("", 14.3, "V"));
        assert_eq!(r("Voltage: 14.3V"), p("Voltage", 14.3, "V"));
        assert_eq!(r("pH 7.2 at 14:05"), p("pH", 7.2, ""));
        assert_eq!(r("14:05 temp 23.5 °C"), p("temp", 23.5, "°C"));
        assert_eq!(r("CH2 3.3V"), p("CH2", 3.3, "V"));
        assert_eq!(r("speed 1,234.5 rpm"), p("speed", 1234.5, "rpm"));
        assert_eq!(r("pH 7,2"), p("pH", 7.2, ""));
        assert_eq!(r("Current = −0.5 mA,"), p("Current", -0.5, "mA"));
        assert_eq!(r("flow 3.2 L/min"), p("flow", 3.2, "L/min"));
        assert_eq!(r("12"), p("", 12.0, ""));
        assert_eq!(r("pH is fine"), None);
        assert_eq!(r("at 14:05"), None);
    }

    #[test]
    fn the_vision_models_answer_is_read_as_json_or_words() {
        assert_eq!(parse_vision("```json\n{\"label\": \"Voltage\", \"value\": 12.31, \"unit\": \"V\"}\n```"), Some(("Voltage".into(), 12.31, "V".into())));
        assert_eq!(parse_vision("{\"label\": \"pH\", \"value\": \"7.20\", \"unit\": \"\"}"), Some(("pH".into(), 7.2, "".into())));
        assert_eq!(parse_vision("{\"value\": null}"), None);
        assert_eq!(parse_vision("<think>hm</think>The display reads 4.98 V"), Some(("The display reads".into(), 4.98, "V".into())));
        assert_eq!(parse_vision("I can't read it."), None);
    }

    #[test]
    fn an_entry_sent_again_is_the_same_one() {
        let mut es = vec![entry("other", 1, None, "pH 7.0")];
        assert!(put_entry(&mut es, entry("mine-1234", 2, Some(5), "pH 7.2")));
        assert!(!put_entry(&mut es, entry("mine-1234", 9, Some(9), "pH 7.2")));
        assert_eq!((es.len(), es[1].at, es[1].ms), (2, 2, Some(5)), "at the moment it was first typed");
        assert!(!put_entry(&mut es, entry("mine-1234", 9, None, "pH 7.3 after stirring")), "put right before it was sent again");
        assert_eq!((es.len(), es[1].at, es[1].text.as_str(), es[1].value), (2, 2, "pH 7.3 after stirring", Some(7.3)));
        // A photo read meanwhile keeps what was read off it.
        let photo = || Entry { state: "reading".into(), ..entry("photo-1234", 3, None, "") };
        put_entry(&mut es, photo());
        (es[2].text, es[2].value, es[2].state) = ("12.3 V".into(), Some(12.3), "check".into());
        put_entry(&mut es, photo());
        assert_eq!((es.len(), es[2].text.as_str(), es[2].state.as_str()), (3, "12.3 V", "check"));
    }

    #[test]
    fn readings_said_aloud_become_readings_with_symbols() {
        let r = |t: &str| spoken_readings(t).into_iter().map(|(l, v, u)| format!("{l}|{v}|{u}")).collect::<Vec<_>>();
        assert_eq!(r("The pH is 7.2 now."), ["pH|7.2|"]);
        assert_eq!(r("Okay, 14.3 volts across it"), ["Voltage|14.3|V"]);
        assert_eq!(r("pH 7,2 and then 23.5 degrees Celsius"), ["pH|7.2|", "Temperature|23.5|°C"]);
        assert_eq!(r("about 20 milliamps and 3 percent"), ["Current|20|mA", "|3|%"]);
        assert!(r("we met 3 people at 5 o'clock, phase 2").is_empty(), "a number with no unit word is not a reading");
        assert!(r("version 1.4 volts").len() == 1 && r("a 12 grammar book").is_empty(), "whole words only");
        let segs = [Seg { start: 4000, end: 6000, speaker: 0, text: "pH 7.2 and 14.3 volts".into(), label: None }];
        let es = spoken_entries(&segs, 9);
        assert_eq!((es.len(), es[0].ms, es[1].id.as_str(), es[1].reading()), (2, Some(4000), "say-4000-1", "Voltage 14.3 V".to_string()));
        assert!(es.iter().all(Entry::is_reading));
    }

    #[test]
    fn a_new_transcript_keeps_what_the_user_deleted_or_edited_of_the_readings_said_aloud() {
        let segs = [Seg { start: 4000, end: 6000, speaker: 0, text: "pH 7.2 and 14.3 volts and 3 amps".into(), label: None }];
        let mut es = vec![entry("a-photo", 1, None, "pH 7")];
        es.extend(spoken_entries(&segs, 1));
        es[2].state = "gone".into(); // the user deleted "Voltage 14.3 V"
        es[3].value = Some(3.5); es[3].note = None; // and edited the amps
        let ids = |es: &[Entry]| es.iter().map(|e| format!("{}:{}", e.id, e.state)).collect::<Vec<_>>();
        merge_said(&mut es, spoken_entries(&segs, 2));
        es.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(ids(&es), ["a-photo:ok", "say-4000-0:ok", "say-4000-1:gone", "say-4000-2:ok"].map(String::from));
        assert_eq!(es[3].value, Some(3.5), "the edit survives");
        // the same line a little later: the deleted one is still the deleted one
        let shifted = [Seg { start: 5000, ..segs[0].clone() }];
        merge_said(&mut es, spoken_entries(&shifted, 3));
        assert!(!es.iter().any(|e| e.id == "say-5000-1"), "no twin of the deleted reading");
        assert_eq!(es.iter().filter(|e| e.state == "ok" && e.reading() == "Voltage 14.3 V").count(), 0);
    }

    #[test]
    fn a_corrected_reading_does_not_come_back_beside_its_correction() {
        let segs = [Seg { start: 4000, end: 6000, speaker: 0, text: "pH 7.2 and 14.3 volts".into(), label: None }];
        let ok = |es: &[Entry]| es.iter().filter(|e| e.state == "ok").map(Entry::reading).collect::<Vec<_>>();
        let mut es = spoken_entries(&segs, 1);
        apply_edit(&mut es[0], &json!({ "text": "pH 7.4" })).unwrap(); // corrected by typing
        apply_edit(&mut es[1], &json!({ "value": 14.8, "ms": 60000 })).unwrap(); // corrected and moved
        let fixed = ok(&es);
        // the next transcript times the line a little differently
        let shifted = [Seg { start: 4800, ..segs[0].clone() }];
        merge_said(&mut es, spoken_entries(&shifted, 2));
        assert_eq!(ok(&es), fixed);
        merge_said(&mut es, spoken_entries(&segs, 3));
        assert_eq!(ok(&es), fixed);
        // and deleting a corrected one keeps the words first heard away too
        es[0].state = "gone".into();
        merge_said(&mut es, spoken_entries(&shifted, 4));
        assert_eq!(ok(&es), fixed[1..]);
    }

    #[test]
    fn a_corrected_reading_hides_no_other_reading() {
        let line = |start, t: &str| Seg { start, end: start + 2000, speaker: 0, text: t.into(), label: None };
        let mut es = spoken_entries(&[line(4000, "pH 7.2")], 1);
        apply_edit(&mut es[0], &json!({ "value": 7.4 })).unwrap();
        // the pH is missed and the volts take its place (and its id)
        merge_said(&mut es, spoken_entries(&[line(4000, "14.3 volts")], 2));
        assert_eq!(es.iter().map(Entry::reading).collect::<Vec<_>>(), ["pH 7.4", "Voltage 14.3 V"]);
        // said twice close together: one correction answers for one of them
        let mut es = spoken_entries(&[line(4000, "pH 7.2")], 1);
        apply_edit(&mut es[0], &json!({ "value": 7.4 })).unwrap();
        merge_said(&mut es, spoken_entries(&[line(4000, "pH 7.2"), line(5500, "pH 7.2")], 2));
        assert_eq!(es.len(), 2);
    }

    #[test]
    fn other_words_on_a_deleted_readings_line_are_a_new_reading() {
        let line = |t: &str| [Seg { start: 4000, end: 6000, speaker: 0, text: t.into(), label: None }];
        let mut es = spoken_entries(&line("pH 72"), 1);
        es[0].state = "gone".into();
        merge_said(&mut es, spoken_entries(&line("pH 7.2"), 2));
        let seen: Vec<_> = es.iter().filter(|e| e.state == "ok").map(|e| (e.id.as_str(), e.text.as_str())).collect();
        assert_eq!(seen, [("say-4000-0+", "pH 7.2")]);
        merge_said(&mut es, spoken_entries(&line("pH 7.2"), 3)); // and it stays one, under the same id
        assert_eq!(es.iter().filter(|e| e.state == "ok").map(|e| e.id.as_str()).collect::<Vec<_>>(), ["say-4000-0+"]);
        assert_eq!(es.len(), 2);
    }

    #[test]
    fn new_audio_drops_every_reading_said_in_the_old_one() {
        let segs = [Seg { start: 0, end: 2000, speaker: 0, text: "pH 7.2 and 14.3 volts".into(), label: None }];
        let mut es = vec![entry("p", 1, None, "pH 7")];
        es.extend(spoken_entries(&segs, 1));
        es[1].state = "gone".into(); es[2].note = None; // one deleted, one edited
        forget_said(&mut es);
        assert_eq!(es.len(), 1);
        merge_said(&mut es, spoken_entries(&segs, 2));
        assert_eq!(es.iter().filter(|e| e.state == "ok" && e.id.starts_with("say-")).count(), 2, "the new recording's readings appear");
    }

    #[test]
    fn an_edit_can_move_a_moment_or_take_it_out_of_the_recording() {
        assert_eq!(moment_patch(&json!({"value": 1})), None, "not mentioned: left alone");
        assert_eq!(moment_patch(&json!({"ms": 4000})), Some(Some(4000)));
        assert_eq!(moment_patch(&json!({"ms": -5})), Some(Some(0)));
        assert_eq!(moment_patch(&json!({"ms": null})), Some(None), "HTTP");
        assert_eq!(moment_patch(&json!({"clearMs": true})), Some(None), "the window");
        assert_eq!(moment_patch(&json!({"clearMs": false})), None);
    }

    #[test]
    fn a_photo_taken_during_the_recording_lands_at_its_taken_time() {
        assert_eq!(moment_taken(15_000, Some(10_000), Some(60_000)), Some(5_000));
        assert_eq!(moment_taken(15_000, Some(10_000), None), Some(5_000));
        assert_eq!(moment_taken(9_000, Some(10_000), Some(60_000)), None, "before it began");
        assert_eq!(moment_taken(80_000, Some(10_000), Some(60_000)), None, "after it ended");
        assert_eq!(moment_taken(15_000, None, None), None);
    }

    #[test]
    fn several_numbers_on_one_display_are_all_read() {
        let all = parse_vision_all("[{\"label\":\"Voltage\",\"value\":12.3,\"unit\":\"V\"},{\"label\":\"Current\",\"value\":\"1.5\",\"unit\":\"A\"},{\"value\":null}]");
        assert_eq!(all, vec![("Voltage".to_string(), 12.3, "V".to_string()), ("Current".to_string(), 1.5, "A".to_string())]);
        assert_eq!(parse_vision_all("{\"readings\":[{\"value\":1},{\"value\":2}]}").len(), 2);
        assert_eq!(parse_vision_all("{\"value\": null}").len(), 0);
        assert_eq!(parse_vision_all("reads 4.98 V").len(), 1);
    }

    #[test]
    fn what_is_added_while_recording_gets_its_moment() {
        assert_eq!(stamp(10_500, Some(4_000), true, None), Some(6_500));
        assert_eq!(stamp(10_500, Some(4_000), false, None), None, "nothing recording: no moment");
        assert_eq!(stamp(10_500, None, false, Some(2_000)), Some(2_000), "the caller's moment wins");
        assert_eq!(stamp(10_500, Some(4_000), true, Some(-5)), Some(0));
        assert_eq!(stamp(3_000, Some(4_000), true, None), Some(0), "a clock that went back is the start");
    }

    #[test]
    fn a_pasted_copy_of_a_notebook_item_survives_the_redraw() {
        assert!(drawn_by(&json!({ "nb": "n1", "id": "n1-4" }), "n1"));
        assert!(!drawn_by(&json!({ "nb": "n1", "id": "k3x9" }), "n1"), "a copy with its own id stays");
        assert!(!drawn_by(&json!({ "nb": "n2", "id": "n2-0" }), "n1"));
        assert!(!drawn_by(&json!({ "t": "note" }), "n1"));
    }

    #[test]
    fn a_big_photo_is_shrunk_for_the_board_and_a_small_one_is_not() {
        use base64::Engine;
        // A noisy 3000x2000 PNG is several MB; the board gets a 1200 px JPEG far under it.
        let img = image::RgbImage::from_fn(3000, 2000, |x, y| image::Rgb([(x * 7 ^ y * 13) as u8, (x ^ y) as u8, (x * y) as u8]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let big = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&png));
        assert!(big.len() > BOARD_PICTURE_CHARS);
        let small = board_picture(&big);
        assert!(small.starts_with("data:image/jpeg;base64,") && small.len() < big.len() / 3, "{} vs {}", small.len(), big.len());
        assert_eq!(photo_size(&small), Some((1200, 800)));
        let tiny = "data:image/png;base64,AAAA";
        assert_eq!(board_picture(tiny), tiny);
    }

    #[test]
    fn photos_and_readings_land_among_the_lines_at_their_moment() {
        let ls = [seg(0, 4000, 0, "Starting."), seg(5000, 8000, 1, "Reading now."), seg(12_000, 14_000, 0, "Done.")];
        let es = [entry("late", 900, None, "pH 7"), entry("b", 500, Some(5000), "12.3 V"), entry("a", 400, Some(1000), ""), entry("c", 600, Some(20_000), "12.5 V")];
        let order: Vec<String> = timeline(&ls, &es).iter().map(|m| match m { Moment::Line(l) => l.text.clone(), Moment::Entry(e) => e.id.clone() }).collect();
        assert_eq!(order, ["Starting.", "a", "Reading now.", "b", "Done.", "c", "late"], "a line before what was added at its moment; no moment last");
        // Without a recording, entries in the order added.
        let es = [entry("y", 2, None, "1 V"), entry("x", 1, None, "2 V")];
        assert_eq!(timeline(&[], &es).iter().map(|m| match m { Moment::Entry(e) => e.id.as_str(), _ => "" }).collect::<Vec<_>>(), ["x", "y"]);
    }

    #[test]
    fn the_board_has_the_readings_table_a_chart_and_the_photos_in_the_transcript() {
        let segs = [seg(0, 2000, 0, "Measuring."), seg(9000, 10_000, 0, "Higher now.")];
        let mut check = entry("p2", 3, Some(9500), "");
        check.state = "check".into();
        check.value = Some(9.9);
        let es = [entry("r1", 1, Some(1000), "Voltage 12.3 V"), entry("p1", 2, Some(5000), ""), check, entry("r2", 4, Some(9800), "Voltage 12.6 V"), entry("r3", 5, Some(9900), "pH 7.1")];
        let mut ph = HashMap::new();
        ph.insert("p1".to_string(), ("data:image/png;base64,AAAA".to_string(), 400u32, 300u32));
        let items = board_items("nb1", "", "Bench", 0, &segs, None, &json!({}), &es, &ph, &[]);
        let texts: Vec<&str> = items.iter().filter_map(|i| i["s"].as_str()).collect();
        for t in ["Readings", "Time", "0:01", "12.3 V", "12.6 V", "pH", "7.1", "Voltage (V)", "0:05 Photo", "0:01 Reading: Voltage 12.3 V"] {
            assert!(texts.contains(&t), "{t} on the board: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t.contains("9.9")), "a number not yet confirmed stays off the table");
        assert!(texts.contains(&"0:09 Photo"), "an unconfirmed photo still shows at its moment");
        let line = items.iter().find(|i| i["t"] == "shape" && i["k"] == "line").expect("a chart line for Voltage");
        assert_eq!(line["pts"].as_array().unwrap().len(), 4, "two Voltage points; pH read once has no chart");
        let img = items.iter().find(|i| i["t"] == "image").unwrap();
        assert_eq!((img["pg"].as_str(), img["w"].as_f64(), img["h"].as_f64()), (Some(TRANSCRIPT_PAGE), Some(240.0), Some(180.0)));
        let y = |s: &str| items.iter().find(|i| i["s"] == s).and_then(|i| i["y"].as_f64()).unwrap();
        assert!(y("0:00 Speaker 1: Measuring.") < y("0:01 Reading: Voltage 12.3 V") && y("0:05 Photo") < img["y"].as_f64().unwrap() && img["y"].as_f64().unwrap() < y("0:09 Speaker 1: Higher now."));
        assert!(items.iter().all(|i| i.get("x").or(i.get("x1")).and_then(Value::as_f64).unwrap() >= 80.0), "everything clear of the rail");
    }

    #[test]
    fn live_chunks_close_in_the_quiet_and_not_before_ten_seconds() {
        assert_eq!(live_cut(&vec![0.5; LIVE_CHUNK - 1]), None);
        let mut a = vec![0.5f32; RATE * 12];
        for v in &mut a[RATE * 8..RATE * 8 + RATE / 5] { *v = 0.0; } // a pause at 8 s
        let c = live_cut(&a).unwrap();
        assert!((RATE * 8..RATE * 8 + RATE / 5).contains(&c), "cut at {c}");
    }


    #[tokio::test]
    async fn a_renamed_notebook_takes_along_only_a_board_that_still_has_its_name() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('b', 'Old', 0, 0), ('mine', 'My own', 0, 0)").execute(&db).await.unwrap();
        assert!(board_follows(&db, "b", "Old", "New").await.unwrap());
        assert!(!board_follows(&db, "mine", "Old", "New").await.unwrap());
        assert!(!board_follows(&db, "deleted", "Old", "New").await.unwrap());
        assert_eq!((boards::get(&db, "b").await.unwrap().title, boards::get(&db, "mine").await.unwrap().title), ("New".into(), "My own".into()));
    }

    #[tokio::test]
    async fn a_recording_ends_with_its_notebook() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('b', 'B', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO notebooks (id, board_id, title, created_at, updated_at) VALUES ('n', 'b', 'N', 0, 0)").execute(&db).await.unwrap();
        assert!(!gone(&db, "n").await);
        sqlx::query("DELETE FROM boards").execute(&db).await.unwrap();
        assert!(gone(&db, "n").await, "its board was deleted");
        db.close().await;
        assert!(!gone(&db, "n").await, "not readable is not gone");
    }

    #[test]
    fn the_strip_says_who_spoke_most_in_each_part() {
        assert_eq!(strip(&[(0, 4000, 0), (4000, 5000, 1), (8000, 10_000, 1)], 10_000, 5), [0, 0, 1, -1, 1]);
        assert_eq!(strip(&[(0, 9000, 2)], 0, 3), [2, 2, 2], "a length nobody knows breaks nothing");
        assert_eq!(strip(&[], 1000, 2), [-1, -1]);
    }

    /// One connection: two at once would each open a memory database of their own.
    async fn with_board() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, items, pages, created_at, updated_at) VALUES ('b', 'B', '[{\"t\":\"text\",\"x\":0,\"y\":0,\"s\":\"mine\",\"c\":\"ink\",\"size\":16}]', '[{\"id\":\"p1\",\"name\":\"\"}]', 0, 0)").execute(&db).await.unwrap();
        let segs = serde_json::to_string(&[seg(0, 4000, 0, "The seals leak."), seg(6000, 9000, 1, "Friday then.")]).unwrap();
        let sum = json!({ "summary": "The seals.", "decisions": [], "todos": [{ "text": "Order", "who": "Speaker 2", "due": null }] }).to_string();
        sqlx::query("INSERT INTO notebooks (id, board_id, title, segments, speakers, summary, created_at, updated_at) VALUES ('nbook', 'b', 'Pump', ?1, '{\"1\":\"Ana\"}', ?2, 0, 0)").bind(segs).bind(sum).execute(&db).await.unwrap();
        db
    }
    async fn items(db: &SqlitePool) -> Vec<Value> { boards::get(db, "b").await.unwrap().items.unwrap().as_array().unwrap().clone() }

    #[tokio::test]
    async fn an_older_notebook_gets_its_card_once_and_one_taken_off_stays_off() {
        let db = with_board().await;
        let once = json!({ "once": true, "x": 500, "y": 40 });
        sqlx::query("UPDATE boards SET updated_at = 10 WHERE id = 'b'").execute(&db).await.unwrap();
        let out = card_in(&db, "nbook", &once).await.unwrap();
        // The app's own tidying is no drawing: opening an old meeting leaves its board where it was in the lists.
        assert_eq!((boards::get(&db, "b").await.unwrap().drawn_at, out["board"]["drawnAt"].as_i64()), (10, Some(10)));
        assert_eq!((out["item"]["x"].as_f64(), out["item"]["w"].as_f64()), (Some(500.0), Some(CARD.0)));
        assert_eq!(out["item"]["keep"]["todos"][0]["who"], "Ana");
        assert!(card_in(&db, "nbook", &once).await.unwrap()["item"].is_null(), "a second window opening the board adds none");
        let kinds: Vec<Value> = items(&db).await.iter().map(|i| i["t"].clone()).collect();
        assert_eq!(kinds, ["text", "notebook"]);
        // Moved and given a tab, not added again.
        card_in(&db, "nbook", &json!({ "x": 9, "tab": "todos" })).await.unwrap();
        assert!(card_in(&db, "nbook", &json!({ "tab": "songs" })).await.is_err());
        let all = items(&db).await;
        assert_eq!((all.len(), all[1]["x"].as_f64(), all[1]["y"].as_f64(), all[1]["tab"].as_str()), (2, Some(9.0), Some(40.0), Some("todos")));
        // Off the board by hand: the recording stays, and only being asked puts it back.
        boards::update(&db, "b", &json!({ "items": [all[0]], "knows": boards::GRID_KINDS })).await.unwrap();
        assert!(card_in(&db, "nbook", &once).await.unwrap()["item"].is_null());
        assert_eq!(get(&db, "nbook").await.unwrap().lines.len(), 2);
        let brief = list_brief(&db, Some("b")).await.unwrap();
        assert!(brief[0].title == "Pump" && brief[0].segments.is_empty() && brief[0].summary.is_some());
        card_in(&db, "nbook", &json!({})).await.unwrap();
        assert_eq!(items(&db).await.len(), 2);
        // An app from before this kind saves the board without it: kept.
        boards::update(&db, "b", &json!({ "items": [all[0]], "knows": ["chat", "goal", "widget", "window", "auto"] })).await.unwrap();
        assert_eq!(items(&db).await[1]["notebook"], "nbook");
    }

    #[tokio::test]
    async fn what_is_drawn_while_a_notebook_writes_to_the_board_stays() {
        let db = with_board().await;
        card_in(&db, "nbook", &json!({})).await.unwrap();
        draw(&db, "nbook", true).await.unwrap();
        let drawing = async {
            for n in 0..40 {
                boards::edit(&db, "b", |_, items| { items.push(json!({ "t": "note", "x": 0, "y": 0, "w": 9, "h": 9, "s": format!("line {n}"), "bg": "x" })); Ok(true) }).await.unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        };
        let writing = async {
            for n in 0..8 {
                sqlx::query("UPDATE notebooks SET title = 'Take ' || ?1 WHERE id = 'nbook'").bind(n).execute(&db).await.unwrap();
                draw(&db, "nbook", false).await.unwrap();
                card_in(&db, "nbook", &json!({ "x": n })).await.unwrap();
            }
            off_boards(&db, &get(&db, "nbook").await.unwrap()).await.unwrap()
        };
        let (_, off) = tokio::join!(drawing, writing);
        assert_eq!(off, ["b"]);
        let all = items(&db).await;
        assert_eq!(all.iter().filter(|i| i["s"].as_str().is_some_and(|s| s.starts_with("line"))).count(), 40);
        assert!(all[0]["s"] == "mine" && !all.iter().any(|i| i["t"] == "notebook" || i["nb"] == "nbook"), "and nothing of the notebook");
        assert!(off_boards(&db, &get(&db, "nbook").await.unwrap()).await.unwrap().is_empty(), "nothing to take off: nothing written");
    }

    #[tokio::test]
    async fn a_board_with_no_room_for_its_copy_of_the_card_does_not_stop_the_others() {
        let db = with_board().await;
        card_in(&db, "nbook", &json!({})).await.unwrap();
        // A copy of the card on a shared board that is full.
        let card = items(&db).await[1].clone();
        let full = boards::create(&db, &json!({ "title": "A full one", "items": [card] })).await.unwrap().id;
        crate::remote::share::start_board(&db, &full, None, None).await.unwrap();
        sqlx::query("UPDATE boards SET items = '[{\"t\":\"text\",\"u\":\"big\",\"x\":0,\"y\":0,\"s\":\"' || replace(hex(zeroblob(4200000)), '0', 'a') || '\",\"c\":\"ink\",\"size\":16},' || substr(items, 2) WHERE id = ?").bind(&full).execute(&db).await.unwrap();
        sqlx::query("UPDATE notebooks SET title = 'Pumps and seals' WHERE id = 'nbook'").execute(&db).await.unwrap();
        assert_eq!(draw(&db, "nbook", false).await.unwrap(), ["b"]);
        assert_eq!(items(&db).await[1]["keep"]["title"], "Pumps and seals");
    }

    #[tokio::test]
    async fn pages_are_drawn_when_asked_for_and_then_kept_up_to_date() {
        let db = with_board().await;
        card_in(&db, "nbook", &json!({})).await.unwrap();
        assert!(draw(&db, "nbook", false).await.unwrap().is_empty(), "nothing new to say, nothing written");
        sqlx::query("UPDATE notebooks SET title = 'Pumps' WHERE id = 'nbook'").execute(&db).await.unwrap();
        assert_eq!(draw(&db, "nbook", false).await.unwrap(), ["b"]);
        let all = items(&db).await;
        assert_eq!((all.len(), all[1]["keep"]["title"].as_str()), (2, Some("Pumps")), "the card alone");
        // Asked for: laid out, and from then on redrawn without asking.
        draw(&db, "nbook", true).await.unwrap();
        let n = items(&db).await.len();
        assert!(n > 5);
        sqlx::query("UPDATE notebooks SET title = 'Seals' WHERE id = 'nbook'").execute(&db).await.unwrap();
        draw(&db, "nbook", false).await.unwrap();
        let all = items(&db).await;
        assert!(all.len() == n && all.iter().any(|i| i["nb"] == "nbook" && i["s"] == "Seals") && all[0]["s"] == "mine");
        assert_eq!(boards::get(&db, "b").await.unwrap().pages.as_array().unwrap().len(), 3);
    }

    #[test]
    fn live_words_join_what_was_settled_with_the_newest_guess() {
        assert_eq!(live_join("", "hello there"), "hello there");
        assert_eq!(live_join("hello there", " how are you "), "hello there how are you");
        assert_eq!(live_join("hello", "[BLANK_AUDIO]"), "hello");
        assert_eq!(live_join("hello", ""), "hello");
        let long = "one two three four five six";
        assert_eq!(live_last(long, 100), long);
        assert_eq!(live_last(long, 12), "…five six");
    }

    /// Run with `cargo test --lib live_cost -- --ignored --nocapture`: the app's own work for one pass (cut, WAV, joins), not whisper's.
    #[test]
    #[ignore]
    fn live_cost() {
        let audio: Vec<f32> = (0..RATE * 600).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect();
        let t = std::time::Instant::now();
        let mut n = 0;
        for w in audio.chunks(RATE * 10) { let _ = live_cut(w); let _ = crate::commands::voice::encode_wav(w).unwrap(); n += 1; }
        let per = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("app-side work per live pass: {per:.2} ms ({:.3}% of one core at one pass per 3 s)", per / 30.0);
    }
}
