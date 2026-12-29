use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::rc::Rc;
use crate::checkpoints::step;
use crate::commands::messages::StreamSink;
use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
/// A PDF travels to the frontend renderer base64-encoded over the IPC boundary,
/// so the ceiling is about what that costs rather than what a page image costs.
const MAX_PDF_BYTES: usize = 50 * 1024 * 1024;

/// Lines returned by `read` when the call does not say (0.14.1). Roughly
/// 15k tokens of source at typical line lengths — big enough that most files
/// arrive whole and nothing about ordinary use changes, small enough that a
/// 40,000-line log cannot end a turn by itself.
const DEFAULT_LINE_LIMIT: usize = 1200;
/// The most a single call can ask for, however large a `limit` it passes. A
/// model that wants more can page; a model that asked for a million lines has
/// made a mistake that should not cost the whole context window.
const MAX_LINE_LIMIT: usize = 5000;
/// Longer lines are clipped with a marker. This is for minified bundles and
/// single-line JSON, where one "line" can be megabytes — the window would be
/// honoured and the context blown anyway.
const MAX_LINE_CHARS: usize = 2000;

/// The result of applying an offset/limit window to a file's text.
#[derive(Debug, PartialEq)]
struct LineWindow {
    text: String,
    /// Lines in the whole file.
    total: usize,
    /// 1-based inclusive range actually returned. `from > to` means empty.
    from: usize,
    to: usize,
    /// Whether anything was left out — either side of the window.
    truncated: bool,
    /// How many returned lines were clipped at [`MAX_LINE_CHARS`].
    clipped_lines: usize,
}

/// Take the `offset`/`limit` window of `text`, 1-based and inclusive.
///
/// Split out as a pure function because every interesting case here is an
/// off-by-one: an offset past the end of the file, a `limit` of zero, a file
/// with no trailing newline. Reading a large file is also the one place where
/// getting the arithmetic wrong is invisible — the model receives *some* code,
/// with no way to tell it is the wrong region.
fn window_lines(text: &str, offset: Option<usize>, limit: Option<usize>) -> LineWindow {
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    // `offset` is a line number, so 0 and 1 both mean "from the start" — models
    // write both, and refusing one of them teaches nothing.
    let from = offset.unwrap_or(1).max(1);
    let limit = limit.unwrap_or(DEFAULT_LINE_LIMIT).min(MAX_LINE_LIMIT);

    if from > total || limit == 0 {
        return LineWindow {
            text: String::new(),
            total,
            from,
            to: from.saturating_sub(1),
            truncated: total > 0,
            clipped_lines: 0,
        };
    }

    let start = from - 1;
    let end = (start + limit).min(total);
    let mut clipped_lines = 0;
    let selected: Vec<String> = lines[start..end]
        .iter()
        .map(|line| {
            // Chars, not bytes: clipping mid-codepoint would corrupt the text
            // the model then quotes back as an edit anchor.
            if line.chars().count() > MAX_LINE_CHARS {
                clipped_lines += 1;
                let head: String = line.chars().take(MAX_LINE_CHARS).collect();
                format!("{head}… [line clipped]")
            } else {
                (*line).to_string()
            }
        })
        .collect();

    LineWindow {
        text: selected.join("\n"),
        total,
        from,
        to: end,
        truncated: start > 0 || end < total,
        clipped_lines,
    }
}

/// The sentence the model reads when it did not get the whole file. It has to
/// say the exact next call to make: "truncated" alone produces either a model
/// that answers from a fragment as though it were the file, or one that re-reads
/// the same window and loops.
fn window_note(w: &LineWindow, path: &str) -> Option<String> {
    if !w.truncated && w.clipped_lines == 0 {
        return None;
    }
    let mut note = if w.from > w.to {
        format!(
            "No lines returned: the window starts at line {} but {path} has {} line(s).",
            w.from, w.total
        )
    } else {
        format!(
            "Showing lines {}-{} of {}.",
            w.from, w.to, w.total
        )
    };
    if w.to < w.total {
        note.push_str(&format!(
            " Read the next window with offset {} (and a limit if you want more or fewer than \
             {DEFAULT_LINE_LIMIT} lines). Do not answer as though you have seen the whole file.",
            w.to + 1
        ));
    }
    if w.clipped_lines > 0 {
        note.push_str(&format!(
            " {} line(s) were longer than {MAX_LINE_CHARS} characters and were clipped — quoting \
             one as an edit anchor will not match.",
            w.clipped_lines
        ));
    }
    Some(note)
}

/// What each chat last read or wrote of a file — the basis of read-before-edit
/// (0.18, opencode's rule) and, since 0.23.3, of rebasing a stale edit.
///
/// The version is the sha256 of the bytes the chat saw, not the mtime: a coarse
/// clock or a tool that keeps the mtime can't hide a change, and a `touch` that
/// changes nothing isn't one. Files up to [`MAX_BASE_BYTES`] keep the bytes too,
/// so an edit made against an older version can be applied on top of the newer
/// one when the two don't touch the same lines. The model never sees any of it.
///
/// In memory only. After a restart the model's context may still hold a file it
/// read, but the file may not be what it was; one extra read is the cheap side
/// of that trade.
struct Seen {
    hash: [u8; 32],
    base: Option<std::sync::Arc<Vec<u8>>>,
    at: Instant,
}

const MAX_BASE_BYTES: usize = 256 * 1024;
/// All the kept text together: every file every chat reads would otherwise stay until the app quits. Past it the text read
/// longest ago goes, its hash stays: an edit to that file still needs no new read, and only one made stale asks for it.
const MAX_BASES_BYTES: usize = 32 << 20;

type SeenMap = std::collections::HashMap<String, std::collections::HashMap<PathBuf, Seen>>;
static SEEN: std::sync::OnceLock<std::sync::Mutex<SeenMap>> = std::sync::OnceLock::new();

/// The chats that last changed each file through `write`/`edit`, and when,
/// newest last: a conflict says whose change it was, and a turn's diff tells
/// its own session's writes from another's.
static WRITER: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Vec<(String, Instant)>>>> =
    std::sync::OnceLock::new();
/// How many writes per file [`WRITER`] keeps.
const WRITES_KEPT: usize = 16;

fn writer_map() -> std::sync::MutexGuard<'static, std::collections::HashMap<PathBuf, Vec<(String, Instant)>>> {
    WRITER.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn seen_map() -> std::sync::MutexGuard<'static, SeenMap> {
    SEEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
}

/// Record that `chat_id` has seen `bytes` as the contents of `path`.
fn remember(chat_id: &str, path: &Path, bytes: &[u8]) {
    let base = (bytes.len() <= MAX_BASE_BYTES).then(|| std::sync::Arc::new(bytes.to_vec()));
    let key = seen_key(path);
    let mut map = seen_map();
    map.entry(chat_id.to_string()).or_default().insert(key, Seen { hash: sha(bytes), base, at: Instant::now() });
    trim_bases(&mut map, MAX_BASES_BYTES);
}

/// Lets go of the text read longest ago until what is kept fits well inside `most`.
fn trim_bases(map: &mut SeenMap, most: usize) {
    let mut kept: usize = map.values().flat_map(|m| m.values()).filter_map(|s| s.base.as_ref()).map(|b| b.len()).sum();
    if kept <= most {
        return;
    }
    let mut old: Vec<&mut Seen> = map.values_mut().flat_map(|m| m.values_mut()).filter(|s| s.base.is_some()).collect();
    old.sort_unstable_by_key(|s| s.at);
    for s in old {
        if kept <= most / 4 * 3 {
            break;
        }
        kept -= s.base.take().map_or(0, |b| b.len());
    }
}

/// The key a file is remembered under: its real path when it exists, so a
/// name in another case (or through a symlink) on a case-insensitive volume
/// is the same file. Paths shown to agents are left as they wrote them.
fn seen_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Record that `chat_id` has seen `path` as it is on disk right now.
#[cfg(test)]
pub(crate) fn note_seen(chat_id: &str, path: &Path) {
    if let Ok(bytes) = std::fs::read(path) {
        remember(chat_id, path, &bytes);
    }
}

/// `chat_id` has just written `bytes` to `path`.
pub(crate) fn note_written(chat_id: &str, path: &Path, bytes: &[u8]) {
    remember(chat_id, path, bytes);
    let mut map = writer_map();
    let log = map.entry(seen_key(path)).or_default();
    log.push((chat_id.to_string(), Instant::now()));
    if log.len() > WRITES_KEPT {
        log.remove(0);
    }
}

/// The other chat that last wrote `path` through the file tools, if any.
fn last_writer(path: &Path, not: &str) -> Option<String> {
    writer_map().get(&seen_key(path))?.last().map(|(c, _)| c.clone()).filter(|c| c != not)
}

/// The chats that wrote `path` through the file tools at or after `since`.
pub(crate) fn writers_since(path: &Path, since: Instant) -> Vec<String> {
    let map = writer_map();
    let log = map.get(&seen_key(path)).map(Vec::as_slice).unwrap_or_default();
    log.iter().filter(|(_, t)| *t >= since).map(|(c, _)| c.clone()).collect()
}

/// Did another chat, or another zone of this one, write `path` through the file tools since `since`? A call writes a file once.
pub(crate) fn others_wrote(path: &Path, chat_id: &str, since: Instant) -> bool {
    let by = writers_since(path, since);
    by.len() > 1 || by.iter().any(|c| c != chat_id)
}

/// The other chat whose `write`/`edit` since `since` put `path`'s current bytes
/// there, if any: a turn's diff that saw it changed is seeing that chat's work,
/// not its own. A write from before the turn began can't be what the turn saw
/// change, so bytes a command of this turn restored to it stay this turn's.
pub(crate) fn foreign_writer(path: &Path, chat_id: &str, since: Instant) -> Option<String> {
    let (w, at) = writer_map().get(&seen_key(path))?.last().cloned()?;
    if w == chat_id || at < since {
        return None;
    }
    let now = std::fs::read(path).ok()?;
    let theirs = seen_map().get(&w)?.get(&seen_key(path))?.hash == sha(&now);
    theirs.then_some(w)
}

/// How a file on disk compares with what the chat last saw of it.
enum Fresh {
    /// Nothing there yet, or exactly what the chat saw.
    Same,
    /// Changed since, with the bytes the chat saw when it still has them.
    Changed(Option<std::sync::Arc<Vec<u8>>>),
}

/// Whether `chat_id` may change `path`, whose bytes are `current` (`None` when
/// it does not exist). `Err` is the tool's JSON refusal for an unread file.
fn check_seen(chat_id: &str, path: &Path, current: Option<&[u8]>) -> Result<Fresh, String> {
    let Some(current) = current else { return Ok(Fresh::Same) };
    let map = seen_map();
    match map.get(chat_id).and_then(|m| m.get(&seen_key(path))) {
        None => Err(json!({
            "error": format!("Read {} before changing it.", path.to_string_lossy()),
            "error_kind": "unread",
            "next": "Call `read` on the file, then make the edit against what it actually contains.",
        })
        .to_string()),
        Some(s) if s.hash == sha(current) => Ok(Fresh::Same),
        Some(s) => Ok(Fresh::Changed(s.base.clone())),
    }
}

/// The refusal for a changed file whose earlier version is no longer held (too
/// big, or the app restarted), so nothing can be rebased.
fn stale_refusal(path: &Path, region: Option<String>) -> String {
    let mut out = json!({
        "error": format!(
            "{} has changed since you read it — possibly by another agent. Read it again \
             and redo the change against the current contents.",
            path.to_string_lossy()
        ),
        "error_kind": "stale",
    });
    if let Some(r) = region {
        out["current"] = json!(r);
    }
    out.to_string()
}

/// One lock per file, held from the version check to the write — milliseconds —
/// so two agents can't both pass the check and lose one edit. Several files are
/// locked in sorted order, so two multi-file edits cannot deadlock.
// shortcut: entries are never removed (one per file ever written); prune if that grows.
static LEASES: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
> = std::sync::OnceLock::new();

pub(crate) async fn lease(paths: &[PathBuf]) -> Vec<tokio::sync::OwnedMutexGuard<()>> {
    let mut keys: Vec<String> = paths.iter().map(|p| lease_key(p)).collect();
    keys.sort();
    keys.dedup();
    let locks: Vec<_> = {
        let mut map = LEASES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        keys.into_iter().map(|k| map.entry(k).or_default().clone()).collect()
    };
    let mut guards = Vec::with_capacity(locks.len());
    for l in locks {
        guards.push(l.lock_owned().await);
    }
    guards
}

/// The key a path is locked under: separators and (on Windows and macOS,
/// whose volumes are case-insensitive by default) case folded. Folding on a
/// case-sensitive volume only makes two files share a lock for milliseconds.
fn lease_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    if cfg!(any(windows, target_os = "macos")) { s.to_lowercase() } else { s }
}

fn image_mime(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => Some("image/png"),
        Some("jpg") | Some("jpeg") => Some("image/jpeg"),
        Some("gif") => Some("image/gif"),
        Some("webp") => Some("image/webp"),
        Some("bmp") => Some("image/bmp"),
        _ => None,
    }
}

/// The read/write `file_system` group. Where paths resolve is stated once, in
/// the system prompt's environment block (`commands::messages::env_block`),
/// not in every tool description; the scope error repeats it for a path that
/// missed.
pub fn definitions(_project_dir: Option<&str>, vision_capable: bool) -> Vec<Tool> {
    vec![
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "read".into(),
                // A text-only model is never offered the image options. Their
                // presence in the schema reads as a capability, and taking one up
                // used to end the turn on a provider error about image content it
                // could not accept — so `as_image` and the page-render choice are
                // simply absent, and the PDF sentence describes what it will
                // actually get back.
                description: if vision_capable {
                    format!(
                        "Read a file, or list a directory as a nested tree. Use before editing, and whenever the answer depends on what \
                         a file actually contains. Text is returned as a string, and a long file \
                         arrives a window at a time: the result always reports the file's total \
                         line count and the range you got, so continue with `offset` rather than \
                         answering from a fragment; when you know which lines you need, read just \
                         those. No need to re-read a file to check an edit: its result is the diff \
                         that landed. Set `as_image` \
                         for an image file to put it in your visual context. A `.pdf` is returned \
                         as page images (so you see tables, figures and scans) — page 1 plus the \
                         document's page count unless you ask for more via `pages`."
                    )
                } else {
                    format!(
                        "Read a file, or list a directory as a nested tree. Use before editing, and whenever the answer depends on what \
                         a file actually contains. Text is returned as a string, and a long file \
                         arrives a window at a time: the result always reports the file's total \
                         line count and the range you got, so continue with `offset` rather than \
                         answering from a fragment; when you know which lines you need, read just \
                         those. No need to re-read a file to check an edit: its result is the diff \
                         that landed. A `.pdf` is \
                         returned as extracted text — page 1 plus the document's page count \
                         unless you ask for more via `pages`."
                    )
                },
                parameters: if vision_capable {
                    json!({
                        "type": "object",
                        "properties": {
                            "path": { "type": "string", "description": "File or directory, relative to the working directory or absolute." },
                            "as_image": {
                                "type": "boolean",
                                "description": "Read png/jpg/gif/webp/bmp as an image instead of text. On a `.pdf` it renders the selected `pages` as images (the default anyway).",
                                "default": false
                            },
                            "pages": {
                                "type": "string",
                                "description": "PDF pages to read: \"3\", \"1-4,9\", or \"all\" (capped at 30 per call).",
                                "default": "1"
                            },
                            "as_text": {
                                "type": "boolean",
                                "description": "Extract a PDF's text instead of rendering pages. Cheaper for long text-only documents; loses layout, figures and scans.",
                                "default": false
                            },
                            "offset": {
                                "type": "integer",
                                "description": "Text files: first line to read, 1-based. Use the `lines.to` of the previous read plus one to continue.",
                                "default": 1
                            },
                            "depth": {
                                "type": "integer",
                                "description": "Directories: levels to recurse (1 = immediate children).",
                                "default": 1
                            },
                            "limit": {
                                "type": "integer",
                                "description": "Text files: how many lines to read (default 1200, maximum 5000)."
                            }
                        },
                        "required": ["path"]
                    })
                } else {
                    json!({
                        "type": "object",
                        "properties": {
                            "path": { "type": "string", "description": "File or directory, relative to the working directory or absolute." },
                            "pages": {
                                "type": "string",
                                "description": "PDF pages to read: \"3\", \"1-4,9\", or \"all\" (capped at 30 per call).",
                                "default": "1"
                            },
                            "offset": {
                                "type": "integer",
                                "description": "Text files: first line to read, 1-based. Use the `lines.to` of the previous read plus one to continue.",
                                "default": 1
                            },
                            "depth": {
                                "type": "integer",
                                "description": "Directories: levels to recurse (1 = immediate children).",
                                "default": 1
                            },
                            "limit": {
                                "type": "integer",
                                "description": "Text files: how many lines to read (default 1200, maximum 5000)."
                            }
                        },
                        "required": ["path"]
                    })
                },
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "write".into(),
                description: format!(
                    "Write a whole file, creating it or overwriting it. Use for new files; use \
                     `edit` to change part of an existing one. Overwriting requires that you \
                     `read` the file first in this chat. Missing parent directories are created. \
                     Never create documentation or README files unless asked."
                ),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string", "description": "Full text to write." }
                    },
                    "required": ["path", "content"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "edit".into(),
                description: format!(
                    "Change part of an existing file by replacing a block of text. You must have \
                     `read` the file in this chat first. If the file changed since you read it, your \
                     edit is applied on top when it touches different lines; otherwise you get the \
                     change to redo it against. `old_text` must identify exactly one place in the file: if it appears \
                     more than once the edit is refused with the count, so include enough \
                     surrounding lines to make it unique (or set `replace_all` when you really do \
                     mean every occurrence). Indentation and trailing whitespace are matched \
                     leniently. To \
                     change several places in one file, pass them all in `edits` (search/replace \
                     blocks) in one call rather than calling once per place: they apply in order, \
                     and if any block fails nothing is written. Put `path` on each block to change \
                     several files at once; all apply or none do. The result is the diff that landed."
                ),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "The file to change. Required unless every `edits` block has its own." },
                        "old_text": { "type": "string", "description": "Text to replace. Must be unique in the file unless replace_all is set." },
                        "new_text": { "type": "string", "description": "Text to replace it with." },
                        "replace_all": {
                            "type": "boolean",
                            "description": "Replace every occurrence instead of refusing an ambiguous match. Default false."
                        },
                        "edits": {
                            "type": "array",
                            "description": "Several replacements in one call, applied in order, instead of old_text/new_text. If any one fails nothing is written.",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "path": { "type": "string", "description": "This block's file; defaults to the top-level `path`." },
                                    "old_text": { "type": "string" },
                                    "new_text": { "type": "string" }
                                },
                                "required": ["old_text", "new_text"]
                            }
                        }
                    },
                    // Not required: a multi-file edit carries `path` on each block instead.
                    "required": []
                }),
            },
        },
    ]
}

/// Whether a zone is offered `edit` in its flat form only: the zone's
/// `edit_form` in its tool config, `flat`, `multi` (the default) or `auto`.
/// Small models break nested `edits` JSON arrays far more often than flat args.
pub fn edit_is_flat(tool_config: &str, model: &str) -> bool {
    let form = serde_json::from_str::<Value>(tool_config).ok().and_then(|c| c["edit_form"].as_str().map(String::from));
    match form.as_deref() {
        Some("flat") => true,
        Some("auto") => is_small_model(model),
        _ => false,
    }
}

/// Small by explicit parameter count (`<= 14B` total) or small-tier name token.
fn is_small_model(model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    let leaf = m.rsplit('/').next().unwrap_or(&m);
    let tokens: Vec<&str> = leaf
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .filter(|t| !t.is_empty())
        .collect();
    // Explicit total parameter count (e.g. `8b`, `14b`, `3.8b`, `32b`) decides when present.
    let mut param_sizes = tokens.iter().filter_map(|t| {
        let num = t.strip_suffix('b')?;
        if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return None;
        }
        num.parse::<f32>().ok()
    });
    if let Some(first) = param_sizes.next() {
        let max_b = param_sizes.fold(first, f32::max);
        return max_b <= 14.0;
    }
    const SMALL_TIERS: &[&str] = &[
        "haiku", "mini", "nano", "micro", "tiny", "lite", "small", "ministral",
    ];
    tokens.iter().any(|t| SMALL_TIERS.contains(t))
}

/// The line-number option: the zone's `file_system.line_numbers` when it sets one, else the app default.
pub fn line_numbers_on(tool_config: &str, app_default: bool) -> bool {
    serde_json::from_str::<Value>(tool_config).ok().and_then(|c| c["file_system"]["line_numbers"].as_bool()).unwrap_or(app_default)
}

/// Said in `read`'s description only when the option is on, so a model never copies the numbers into `edit`.
pub const LINE_NUMBERS_NOTE: &str = " Each line of text is returned prefixed with its line number and a tab; the number is not part of the file, so never include it in `edit`'s old_text or new_text.";

/// `edit` with the `edits` array taken out: one `path`/`old_text`/`new_text` change per call.
pub fn flatten_edit(tool: &mut Tool) {
    let f = &mut tool.function;
    if let Some(p) = f.parameters["properties"].as_object_mut() {
        p.remove("edits");
    }
    f.parameters["required"] = json!(["path", "old_text", "new_text"]);
    if let (Some(i), Some(j)) = (f.description.find("To change several places"), f.description.find("The result is")) {
        f.description.replace_range(i..j, "One change per call: for several places, call it once for each. ");
    }
}

/// Definition for the standalone `present_file` tool. Kept separate from the
/// read/write/edit `file_system` group so a presentation-focused zone (e.g. the
/// HTML report writer) can offer file presentation without full filesystem
/// access.
pub fn present_file_definitions(_project_dir: Option<&str>) -> Vec<Tool> {
    vec![Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "present_file".into(),
            description: format!(
                "Show a file you already wrote to the user — call this instead of pasting the \
                 file's contents into your reply. It opens in the workspace panel beside the chat: \
                 `.html` as a live page with its scripts and animations running, `.md` rendered, \
                 anything else as text in a small editor. The chat also gets a card that opens it \
                 in its default app. `show` picks where: `tab` (default) beside what is open, \
                 `beside` in a pane of its own next to the chat, or `window` floating over \
                 whatever the user is looking at — only for something that needs them now, such \
                 as a decision to make or the result they are waiting on."
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "format": {
                        "type": "string",
                        "enum": ["html", "md", "csv", "json", "txt"],
                        "description": "Override the presentation; inferred from the extension when omitted."
                    },
                    "show": {
                        "type": "string",
                        "enum": ["tab", "beside", "window"],
                        "description": "Where it opens. Default `tab`."
                    }
                },
                "required": ["path"]
            }),
        },
    }]
}

/// Definitions for the `file_manage` group (0.9.1): rename/move, copy, delete,
/// create folder. Split from the read/write `file_system` group so a zone can be
/// given the ability to produce files without the ability to destroy them —
/// `delete_file` is classed dangerous and always prompts for approval.
pub fn manage_definitions(_project_dir: Option<&str>) -> Vec<Tool> {
    vec![
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "move_file".into(),
                description: format!(
                    "Move or rename a file or folder. To rename in place, keep the parent \
                     directory and change only the last path segment. Missing destination parents \
                     are created; an existing file there fails unless `overwrite`, an existing folder always. \
                     A folder with a project's git history is not moved."
                ),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "from": { "type": "string", "description": "Existing path." },
                        "to":   { "type": "string", "description": "Destination path, including the new filename when renaming." },
                        "overwrite": { "type": "boolean", "description": "Replace the file at the destination if there is one.", "default": false }
                    },
                    "required": ["from", "to"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "copy_file".into(),
                description: format!(
                    "Copy a single file (not a directory) to a new path. Missing destination \
                     parents are created; an existing destination fails unless `overwrite`."
                ),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "from": { "type": "string", "description": "File to copy." },
                        "to":   { "type": "string", "description": "Destination path for the copy." },
                        "overwrite": { "type": "boolean", "description": "Replace the destination if it exists.", "default": false }
                    },
                    "required": ["from", "to"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "delete_file".into(),
                description: format!(
                    "Delete a file. Destructive and not undoable — the user approves every call. A \
                     directory path is refused unless `recursive` is set, or if it holds a project's git history."
                ),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "recursive": {
                            "type": "boolean",
                            "description": "Required to delete a directory and everything in it. No effect on a file.",
                            "default": false
                        }
                    },
                    "required": ["path"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "create_folder".into(),
                description: format!(
                    "Create a directory and any missing parents. Succeeds quietly if it already \
                     exists."
                ),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" }
                    },
                    "required": ["path"]
                }),
            },
        },
    ]
}

/// Definitions for the `file_search` group (0.9.1): exact/pattern search over
/// files. Read-only (safety 0). Complements semantic search (`search_local_files`):
/// embeddings answer "what is this about", these answer "where is this string".
pub fn search_definitions(_project_dir: Option<&str>) -> Vec<Tool> {
    vec![
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "glob".into(),
                description: format!(
                    "Call this when you know roughly what a file is *called* — use \
                     `grep` when you know what is *inside* it. Returns paths only, so \
                     it is cheap."
                ),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string", "description": "Glob matched against the file path, e.g. \"**/*.rs\", \"src/**/*.ts\", \"*config*\"." },
                        "path": { "type": "string", "description": "Directory to search under. Defaults to the working directory." },
                        "max_results": { "type": "integer", "description": "Cap on paths returned.", "default": 100 },
                        "include_ignored": { "type": "boolean" }
                    },
                    "required": ["pattern"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "grep".into(),
                description: format!(
                    "Call this to find where a specific name, string, or symbol appears — exact \
                     search, not semantic (that is `search_local_files`). Returns each match with \
                     its path and line number. Narrow with `glob` when you can. No matches is an \
                     answer: change the pattern or `path` rather than running the same search again."
                ),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "A regex unless `literal` is true; alternatives are `a|b`, not `a\\|b`." },
                        "literal": { "type": "boolean", "description": "Match `query` as plain text.", "default": false },
                        "case_sensitive": { "type": "boolean", "default": false },
                        "glob": { "type": "string", "description": "Only search paths matching this glob, e.g. \"**/*.rs\"." },
                        "path": { "type": "string", "description": "Directory to search under, or one file to search. Defaults to the working directory." },
                        "max_results": { "type": "integer", "description": "Cap on matching lines returned.", "default": 50 },
                        "include_ignored": { "type": "boolean" }
                    },
                    "required": ["query"]
                }),
            },
        },
    ]
}

/// Zone config:
/// {
///   "file_system": {
///     "allowed_roots": ["C:\\Users\\me\\project"]
///   }
/// }
pub(crate) fn allowed_roots(zone_config: &Value, project_dir: Option<&str>) -> Vec<PathBuf> {
    let mut roots = given_roots(zone_config, project_dir);
    // Output `bash` had to cut is parked here and the model is handed the path.
    roots.extend(super::outputs::roots(zone_config));
    roots.push(super::shell::old_spill_dir());
    roots
}

/// The folders the user gave: the zone's, the chat's and the project's.
pub(crate) fn given_roots(zone_config: &Value, project_dir: Option<&str>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = zone_config
        .get("file_system")
        .and_then(|v| v.get("allowed_roots"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(PathBuf::from))
                .collect()
        })
        .unwrap_or_default();
    // Paths the user handed this chat (0.19.3, `grants`). A separate key from
    // the zone's own `allowed_roots`, and written per turn rather than stored,
    // so a zone config that is exported or copied never carries one chat's
    // grants into another.
    roots.extend(crate::grants::handed(zone_config));
    if let Some(dir) = project_dir {
        if !dir.trim().is_empty() {
            roots.push(PathBuf::from(dir));
        }
    }
    roots
}

/// `pub(crate)` so the multi-agent claim keys (`tools::teamwork`) are built with
/// the same rule the file tools resolve by. Two path rules would mean a claim on
/// `src/a.ts` and a write to `src/a.ts` disagreeing about whether they are the
/// same file, which is the one thing an advisory lock must never do.
pub(crate) fn resolve_path(path: &str, project_dir: Option<&str>) -> PathBuf {
    let p = PathBuf::from(path.trim());
    if p.is_absolute() {
        return p;
    }
    match project_dir {
        Some(dir) if !dir.trim().is_empty() => PathBuf::from(dir.trim()).join(p),
        _ => p,
    }
}

/// One plausible reading of a model-supplied path. `guess` marks a reading that
/// is genuinely ambiguous: it is taken only when it points at something that
/// exists and the literal reading does not, so a guess can never quietly put a
/// file somewhere the caller didn't name.
struct Candidate {
    path: PathBuf,
    guess: bool,
}

/// Every plausible reading of a model-supplied path, best first.
///
/// The literal reading is what the tools always did, and it stays authoritative
/// wherever it is unambiguous. The rest recover the forms models reach for
/// constantly and that used to come straight back as a scope error:
///   - `~/notes.md` — home-relative in the model's head, project-relative here.
///     Tried *before* the literal reading: joining a `~` on gives a directory
///     literally named `~`, which is never what was meant.
///   - `/docs/notes.md` — rooted but with no drive. On Windows `Path::join`
///     discards the project directory entirely when given one of these, which
///     is where most "outside the project directory" errors came from.
///   - `MultiZone2/docs/notes.md` — repeats the project folder's own name.
///     Ambiguous, since the project may really contain a folder of that name,
///     so it is a `guess`: it wins only when the file it names exists and the
///     literal nested path does not.
///
/// Every candidate is still scope-checked against the allowed roots, so this
/// widens what the model may *say*, never what it may reach.
fn path_candidates(path: &str, project_dir: Option<&str>) -> Vec<Candidate> {
    let raw = path.trim();
    let literal = Candidate { path: resolve_path(raw, project_dir), guess: false };
    let base = match project_dir.map(str::trim).filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => return vec![literal],
    };
    let rel = |rest: &str| Candidate { path: base.join(rest), guess: false };

    let mut out = Vec::new();

    if let Some(rest) = raw.strip_prefix('~') {
        let rest = rest.trim_start_matches(['/', '\\']);
        if !rest.is_empty() {
            out.push(rel(rest));
        }
    }

    // Guesses are ordered ahead of the literal reading; each is gated on the
    // literal not existing, so ordering only decides which recovery wins.
    if let Some(name) = base.file_name().and_then(|n| n.to_str()) {
        let stripped = raw.trim_start_matches(['/', '\\']);
        if let Some(rest) = stripped.strip_prefix(name) {
            let rest = rest.trim_start_matches(['/', '\\']);
            if !rest.is_empty() {
                out.push(Candidate { path: base.join(rest), guess: true });
            }
        }
    }

    out.push(literal);

    // Only when the path's top folder does not exist on disk. `/Users/me/x`
    // names that place: re-reading it under the project would write somewhere
    // other than the path an approval prompt just showed the user.
    let top_exists = Path::new(raw)
        .components()
        .find_map(|c| match c {
            std::path::Component::Normal(n) => Some(n),
            _ => None,
        })
        .is_some_and(|top| Path::new(std::path::MAIN_SEPARATOR_STR).join(top).exists());
    if (raw.starts_with('/') || raw.starts_with('\\')) && !top_exists {
        let rest = raw.trim_start_matches(['/', '\\']);
        if !rest.is_empty() {
            out.push(rel(rest));
        }
    }

    out
}

/// The places a path may stand for as the disk is now, best first: a file tool
/// takes the first inside its roots, so a rule about paths judges them all.
pub(crate) fn readings(path: &str, project_dir: Option<&str>) -> Vec<PathBuf> {
    let literal_exists = resolve_path(path, project_dir).exists();
    let real = |c: &Candidate| !c.guess || (!literal_exists && c.path.exists());
    path_candidates(path, project_dir).into_iter().filter(real).map(|c| c.path).collect()
}

/// How to name a resolved path to the user: as the model wrote it, or, when it was read as a file of the project
/// (`~/x`, `/x`, `project-name/x`), by its place in there.
pub(crate) fn shown(raw: &str, path: &Path, project_dir: Option<&str>) -> String {
    let inside = project_dir.and_then(|d| path.strip_prefix(d.trim()).ok()).filter(|_| resolve_path(raw, project_dir) != path);
    let slashed = |rel: &Path| if cfg!(windows) { rel.to_string_lossy().replace('\\', "/") } else { rel.to_string_lossy().into_owned() };
    inside.map_or_else(|| raw.trim().to_string(), slashed)
}

/// Resolve a model-supplied path and accept the first reading that lands inside
/// the allowed roots. `Err` is the JSON error string the tools return verbatim:
/// it names what was tried, what the roots are, and how to write the path —
/// that string is the model's only way to recover from a bad path.
fn resolve_in_roots(
    path: &str,
    roots: &[PathBuf],
    project_dir: Option<&str>,
) -> Result<PathBuf, String> {
    if let Some(p) = readings(path, project_dir).into_iter().find(|p| is_within_roots(p, roots)) {
        return Ok(p);
    }
    Err(json!({
        "error": format!("path is outside the project directory and allowed_roots: {path:?}"),
        "resolved_to": resolve_path(path, project_dir).to_string_lossy(),
        "allowed_roots": roots
            .iter()
            .map(|r| r.to_string_lossy().to_string())
            .collect::<Vec<_>>(),
        "how_to_write_the_path": path_syntax_hint(project_dir),
    })
    .to_string())
}

/// The single place that says how a path argument must be written. It goes into
/// the tool descriptions (so the model gets it right the first time) *and* into
/// the scope error (so it can fix a wrong one without guessing).
fn path_syntax_hint(project_dir: Option<&str>) -> String {
    match project_dir.map(str::trim).filter(|d| !d.is_empty()) {
        Some(dir) => {
            let dir = dir.trim_end_matches(['/', '\\']);
            let sep = if dir.contains('\\') { '\\' } else { '/' };
            format!(
                "PATHS: working directory is `{dir}`. Write paths relative to it (`notes.md`, \
                 `docs{sep}notes.md`). A leading `/` or `~` is read as relative to it too. An \
                 absolute path works only inside it; anywhere else on disk is refused."
            )
        }
        None => "PATHS: write paths relative to the working directory (`notes.md`, \
                 `docs/notes.md`), or absolute inside one of the zone's allowed roots."
            .to_string(),
    }
}

fn is_within_roots(path: &Path, roots: &[PathBuf]) -> bool {
    let canon = crate::own_data::real(path);
    roots.iter().any(|r| {
        r.canonicalize()
            .map(|cr| canon.starts_with(cr))
            .unwrap_or(false)
    })
}

/// A file's bytes as text: UTF-8 with or without its mark, any invalid part as U+FFFD, and UTF-16 with its mark, which is how
/// Windows PowerShell saves what `>` sends to a file.
fn bytes_to_string(bytes: Vec<u8>) -> String {
    if let Some((encoding, mark)) = encoding_rs::Encoding::for_bom(&bytes) {
        return encoding.decode_without_bom_handling(&bytes[mark..]).0.into_owned();
    }
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// A whole file's bytes. A named pipe or device is refused (opening one can wait for ever), and so
/// is a file too large to hold in memory.
pub(crate) fn read_whole(path: &Path) -> std::io::Result<Vec<u8>> {
    let meta = std::fs::metadata(path)?;
    if !meta.is_file() {
        return Err(std::io::Error::other("not a regular file (a folder, a pipe or a device), so it cannot be read here"));
    }
    if meta.len() > MAX_WHOLE_BYTES {
        return Err(std::io::Error::other(format!(
            "too large to open whole ({} MB; the most is {} MB). Take the part you need with `bash`, e.g. head, tail or sed -n",
            meta.len() >> 20,
            MAX_WHOLE_BYTES >> 20
        )));
    }
    std::fs::read(path)
}

async fn read_whole_async(path: &Path) -> std::io::Result<Vec<u8>> {
    let p = path.to_path_buf();
    tokio::task::spawn_blocking(move || read_whole(&p)).await.unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
}

pub async fn read_file(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
    chat_id: &str,
    sink: &StreamSink,
) -> AppResult<String> {
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let as_image = args.get("as_image").and_then(|v| v.as_bool()).unwrap_or(false);
    let p = match checked_path(path, zone_config, project_dir) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };

    // A directory reads as its tree, so there is one tool for "what is at this
    // path" rather than a second one the model has to choose between.
    if p.is_dir() {
        return list_directory(args, zone_config, project_dir).await;
    }

    let is_pdf = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false);

    // Whether the answering model can receive an image at all. A zone that can't
    // never gets image parts back from this tool — sending them ends the turn on
    // a provider error instead of an answer (see `inject_global_tool_config`).
    let can_see = zone_config
        .get("vision_capable")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    // `as_image` on a PDF is the model asking to *see* the document, which is
    // what the PDF branch below already does — page images. So only non-PDFs
    // take the single-image path; a PDF falls through and is rasterized.
    //
    // An image file reaches this path unasked when the model can't see: reading
    // a PNG's bytes as text is mojibake, and OCR is the honest answer for a
    // model whose only channel is text — the same fallback an attached image
    // gets (see `build_message_history`).
    let image_mime = image_mime(&p);
    if !is_pdf && (as_image || (!can_see && image_mime.is_some())) {
        let mime = match image_mime {
            Some(m) => m,
            None => {
                return Ok(json!({
                    "error": "as_image requires a recognized image file (png, jpg/jpeg, gif, webp, bmp)"
                })
                .to_string());
            }
        };
        let bytes = match read_whole_async(&p).await {
            Ok(b) => b,
            Err(e) => return Ok(json!({ "error": e.to_string() }).to_string()),
        };
        if bytes.len() > MAX_IMAGE_BYTES {
            return Ok(json!({
                "error": format!(
                    "Image is too large ({} MB); maximum is 20 MB",
                    bytes.len() / 1024 / 1024
                )
            })
            .to_string());
        }
        let b64 = STANDARD.encode(&bytes);
        let data_url = format!("data:{};base64,{}", mime, b64);
        if !can_see {
            let path_str = p.to_string_lossy().to_string();
            let lang = zone_config
                .get("ocr_language")
                .and_then(|v| v.as_str())
                .unwrap_or("eng")
                .to_string();
            let text = crate::ocr::ocr_data_url(data_url, lang).await;
            return Ok(json!({
                "ref": 1,
                "path": path_str,
                "source": path_str,
                "content": text.unwrap_or_default(),
                "note": "The active model can't accept images, so this image was read as \
                         OCR-extracted text. Empty content means no text was found in it — \
                         describe that limit rather than guessing at what the image shows.",
                "citation_instructions": READ_FILE_CITATION,
            })
            .to_string());
        }
        return Ok(serde_json::to_string(&json!([
            { "type": "text", "text": format!("Image file: {}", p.to_string_lossy()) },
            { "type": "image_url", "image_url": { "url": data_url } }
        ]))
        .unwrap_or_else(|_| json!({ "error": "serialization failed" }).to_string()));
    }

    if is_pdf {
        let bytes = match read_whole_async(&p).await {
            Ok(b) => b,
            Err(e) => return Ok(json!({ "error": e.to_string() }).to_string()),
        };
        if bytes.len() > MAX_PDF_BYTES {
            return Ok(json!({
                "error": format!(
                    "PDF is too large ({} MB); maximum is {} MB",
                    bytes.len() / 1024 / 1024,
                    MAX_PDF_BYTES / 1024 / 1024
                )
            })
            .to_string());
        }
        return read_pdf(&p, args, bytes, zone_config, sink).await;
    }

    match read_whole_async(&p).await {
        Ok(bytes) => {
            remember(chat_id, &p, &bytes);
            let path_str = p.to_string_lossy().to_string();
            let text = bytes_to_string(bytes);
            let numbered = zone_config["file_system"]["line_numbers"].as_bool().unwrap_or(false);
            Ok(text_read_result(&path_str, &text, args, numbered).to_string())
        }
        Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
    }
}

/// The JSON a text read returns, windowed by the call's `offset`/`limit`.
/// Separate from [`read`] so it can be tested without an `AppHandle`.
fn text_read_result(path: &str, text: &str, args: &Value, numbered: bool) -> Value {
    let mut window = window_lines(text, usize_arg(args, "offset"), usize_arg(args, "limit"));
    if numbered {
        // `cat -n`: right-aligned number, a tab, the line. Only the returned window is numbered.
        window.text = window.text.lines().enumerate().map(|(i, l)| format!("{:>6}\t{l}", window.from + i)).collect::<Vec<_>>().join("\n");
    }
    let mut out = json!({
        "ref": 1,
        "path": path,
        "source": path,
        "content": window.text,
        "lines": { "total": window.total, "from": window.from, "to": window.to },
        "citation_instructions": READ_FILE_CITATION,
    });
    if let Some(note) = window_note(&window, path) {
        out["truncated"] = json!(window.truncated);
        out["note"] = json!(note);
    }
    out
}

/// Read a whole-number argument, accepting the string form models often send.
fn usize_arg(args: &Value, key: &str) -> Option<usize> {
    match args.get(key)? {
        Value::Number(n) => n.as_u64().map(|v| v as usize),
        Value::String(s) => s.trim().parse::<usize>().ok(),
        _ => None,
    }
}

/// Read a PDF for the model (1.0). Pages are rendered to images by default —
/// a PDF is a *visual* document, and text extraction silently loses tables,
/// figures, form layout and anything scanned, which the model then answers about
/// as if it had seen it. `as_text` opts back into extraction for a long
/// text-heavy document where the layout doesn't matter.
///
/// Only the selected pages come back (`pages`, default page 1), and the result
/// always names the total page count — so the first read of an unknown document
/// is cheap and tells the model how long it is, rather than the model having to
/// choose between one page and four hundred with no way to know the difference.
///
/// Rasterizing is the frontend's job (see [`crate::pdf_bridge`]). When no window
/// answers — the headless HTTP API, or a timeout — this falls back to
/// `pdf-extract` so the turn still gets the document's text.
async fn read_pdf(
    p: &Path,
    args: &Value,
    bytes: Vec<u8>,
    zone_config: &Value,
    sink: &StreamSink,
) -> AppResult<String> {
    use crate::pdf_bridge::{read_pdf as bridge_read, PdfReadMode, MAX_PAGES_PER_CALL};

    let path_str = p.to_string_lossy().to_string();
    // An explicit `as_image` is a request to see the pages, so it wins over a
    // simultaneous `as_text` — models set both when they mean "show me this".
    let as_image = args.get("as_image").and_then(|v| v.as_bool()).unwrap_or(false);
    let as_text = !as_image && args.get("as_text").and_then(|v| v.as_bool()).unwrap_or(false);
    // The spec is passed through verbatim; the frontend resolves it against the
    // real page count (see `parsePageSpec` in lib/pdf.ts).
    let spec = args
        .get("pages")
        .and_then(|v| match v {
            // A bare number is the obvious way to write "just page 3", and models
            // write it that way whatever the schema says.
            Value::Number(n) => Some(n.to_string()),
            Value::String(s) => Some(s.to_string()),
            _ => None,
        })
        .unwrap_or_else(|| "1".to_string());
    // Page images are no use to a model that can't see them; that zone reads a
    // PDF as text whatever the call asked for (see `inject_global_tool_config`).
    let can_see = zone_config
        .get("vision_capable")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let mode = if as_text || !can_see { PdfReadMode::Text } else { PdfReadMode::Images };

    let response = match bridge_read(sink.app(), &path_str, &spec, mode, &bytes).await {
        Ok(r) => r,
        Err(why) => return Ok(pdf_text_fallback(&path_str, bytes, &why).await),
    };

    let total = response.page_count;
    let shown: Vec<u32> = response.pages.iter().map(|pg| pg.page).collect();
    if shown.is_empty() {
        return Ok(json!({
            "error": format!("no pages matched `pages: \"{spec}\"`; the document has {total} pages"),
        })
        .to_string());
    }

    // What the model is looking at, and how to see the rest. Without the second
    // half of this a model that got page 1 of 40 will answer from page 1.
    let mut note = format!(
        "PDF: {path_str}\n{total} page{} total; showing {}{}.",
        if total == 1 { "" } else { "s" },
        describe_pages(&shown),
        // Say so when the mode isn't the one that was asked for, so extracted
        // text is never mistaken for having seen the page.
        if mode == PdfReadMode::Text && !as_text {
            " as text (the active model can't accept images)"
        } else {
            ""
        },
    );
    if response.truncated {
        note.push_str(&format!(
            " The selection was capped at {MAX_PAGES_PER_CALL} pages per call."
        ));
    }
    if (shown.len() as u32) < total {
        note.push_str(
            " Read the pages you still need before answering — call read again with \
             `pages` (e.g. \"2-6\", \"all\").",
        );
    }

    if mode == PdfReadMode::Text {
        let content = response
            .pages
            .iter()
            .map(|pg| {
                format!(
                    "--- Page {} ---\n{}",
                    pg.page,
                    pg.text.as_deref().unwrap_or("").trim()
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        return Ok(json!({
            "ref": 1,
            "path": path_str,
            "source": path_str,
            "page_count": total,
            "pages_read": describe_pages(&shown),
            "content": content,
            "note": note,
            "citation_instructions": READ_FILE_CITATION,
        })
        .to_string());
    }

    // Image mode: a text part naming the document, then one image part per page.
    // Same multimodal shape `as_image` returns, so the provider layer already
    // knows how to send it.
    let mut parts = vec![json!({ "type": "text", "text": note })];
    for pg in &response.pages {
        let Some(url) = pg.image.as_deref() else { continue };
        parts.push(json!({ "type": "text", "text": format!("Page {}:", pg.page) }));
        parts.push(json!({ "type": "image_url", "image_url": { "url": url } }));
    }
    Ok(serde_json::to_string(&parts)
        .unwrap_or_else(|_| json!({ "error": "serialization failed" }).to_string()))
}

/// Text extraction in-process, for when the frontend renderer isn't reachable.
/// Reports why it fell back, so a model that asked for page images doesn't treat
/// extracted text as if it had seen the page.
async fn pdf_text_fallback(path_str: &str, bytes: Vec<u8>, why: &str) -> String {
    let extracted =
        tokio::task::spawn_blocking(move || super::web_util::pdf_pages(&bytes))
            .await;
    match extracted {
        Ok(Ok(pages)) => {
            let content = pages
                .iter()
                .enumerate()
                .map(|(i, text)| format!("--- Page {} ---\n{}", i + 1, text.trim()))
                .collect::<Vec<_>>()
                .join("\n\n");
            json!({
                "ref": 1,
                "path": path_str,
                "source": path_str,
                "page_count": pages.len(),
                "pages_read": "all",
                "content": content,
                "note": format!(
                    "Page images were unavailable ({why}), so this is extracted text for the \
                     whole document — figures, tables and any scanned pages are not in it."
                ),
                "citation_instructions": READ_FILE_CITATION,
            })
            .to_string()
        }
        Ok(Err(e)) => json!({
            "error": format!("could not read the PDF: page images unavailable ({why}) and text extraction failed ({e})"),
        })
        .to_string(),
        Err(e) => json!({ "error": format!("task join error: {e}") }).to_string(),
    }
}

/// "page 3", "pages 1-4", "pages 1-3, 7" — a compact, human reading of a page
/// selection, collapsing runs into ranges.
fn describe_pages(pages: &[u32]) -> String {
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    for &n in pages {
        match ranges.last_mut() {
            Some(last) if n == last.1 + 1 => last.1 = n,
            _ => ranges.push((n, n)),
        }
    }
    let body = ranges
        .iter()
        .map(|(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") })
        .collect::<Vec<_>>()
        .join(", ");
    let plural = pages.len() > 1 || ranges.iter().any(|(a, b)| a != b);
    format!("page{} {}", if plural { "s" } else { "" }, body)
}

/// Nudge the model to cite a file it draws on, mirroring the searches so a read
/// surfaces in the Sources list too.
///
/// The `ref` is deliberately not spelled out here (0.9.10). It used to say
/// "cite it with [1]", which was true only when `read` was the turn's only
/// citing call — a read after a search would tell the model to write `[1]` for
/// the file when `[1]` already meant the first search hit. Refs are renumbered
/// per turn now (see `tools::citations`), so the instruction has to point at
/// the field rather than repeat a number that is no longer fixed.
const READ_FILE_CITATION: &str =
    "If you use information from this file in your answer, cite it inline with its `ref` \
     number in square brackets immediately after the claim.";

pub async fn list_directory(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> AppResult<String> {
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let max_depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
    let roots = allowed_roots(zone_config, project_dir);
    let p = match checked_path(path, zone_config, project_dir) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    match dir_tree(&p, 0, max_depth, &roots).await {
        Ok(tree) => Ok(tree.to_string()),
        Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
    }
}

/// Does a directory contain at least one entry? Used at the depth limit to tell
/// a truly-empty directory apart from one whose contents simply weren't expanded.
/// Errors (e.g. permission denied) are treated as "unknown" → reported empty.
async fn has_entries(path: &std::path::Path) -> bool {
    match tokio::fs::read_dir(path).await {
        Ok(mut rd) => matches!(rd.next_entry().await, Ok(Some(_))),
        Err(_) => false,
    }
}

/// Recursively build a nested JSON object representing a directory tree.
/// Files are represented as their extension string; directories as nested objects.
/// A directory at the depth limit is `{}` when empty, or `{"…": true}` when it
/// has children that weren't expanded — so the two cases are distinguishable.
fn dir_tree<'a>(
    path: &'a std::path::Path,
    depth: usize,
    max_depth: usize,
    roots: &'a [std::path::PathBuf],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<Value>> + Send + 'a>> {
    Box::pin(async move {
        let mut rd = tokio::fs::read_dir(path).await?;
        let mut dirs: Vec<String> = Vec::new();
        let mut files: Vec<String> = Vec::new();
        while let Ok(Some(entry)) = rd.next_entry().await {
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.file_type().await.map(|t| t.is_dir()).unwrap_or(false) {
                dirs.push(name);
            } else {
                files.push(name);
            }
        }
        dirs.sort();
        files.sort();

        let mut map = serde_json::Map::new();
        for name in dirs {
            let child = path.join(&name);
            // Dependency and build folders are named, not opened; ask for one by its path to see inside.
            let subtree = if depth < max_depth && !SKIP_DIRS.contains(&name.as_str()) && is_within_roots(&child, roots) {
                dir_tree(&child, depth + 1, max_depth, roots).await.unwrap_or_else(|_| Value::Object(Default::default()))
            } else {
                // At the depth limit (or outside the allowed roots) we don't
                // recurse — but still probe so a non-empty folder reads as
                // {"…": true} rather than looking identical to an empty one.
                let mut placeholder = serde_json::Map::new();
                if has_entries(&child).await {
                    placeholder.insert("…".to_string(), Value::Bool(true));
                }
                Value::Object(placeholder)
            };
            map.insert(name, subtree);
        }
        for name in files {
            let ext = std::path::Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_string();
            map.insert(name, Value::String(ext));
        }
        Ok(Value::Object(map))
    })
}

pub async fn create_file(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
    chat_id: &str,
) -> AppResult<String> {
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let p = match checked_path(path, zone_config, project_dir) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    // Overwriting is an edit of everything: the same rule applies, held under
    // the file's lease so nothing lands between the check and the write.
    let _lease = lease(std::slice::from_ref(&p)).await;
    let current = match read_whole_async(&p).await {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        // There but unreadable (no permission, open in another program): replacing it would lose what nobody has seen.
        Err(e) => {
            return Ok(json!({ "error": format!("{} is there but could not be read: {e}. Nothing was written.", p.to_string_lossy()) }).to_string())
        }
    };
    match check_seen(chat_id, &p, current.as_deref()) {
        Err(e) => return Ok(e),
        // A whole-file write is never merged: it would overwrite the other change unseen.
        Ok(Fresh::Changed(base)) => {
            let now = current.as_deref().unwrap_or_default();
            let Some(base) = base else { return Ok(stale_refusal(&p, None)) };
            remember(chat_id, &p, now);
            return Ok(conflict_refusal(
                &p,
                &base,
                now,
                chat_id,
                "`write` replaces the whole file, so it is never applied over someone else's change. \
                 Write again with their change included, or use `edit` for just your part.",
            ));
        }
        Ok(Fresh::Same) => {}
    }
    let content = &*match current.as_deref().map(String::from_utf8_lossy) {
        Some(before) => in_its_lines(&before, content),
        None => content.into(),
    };
    if let Some(before) = current.as_deref().and_then(|b| std::str::from_utf8(b).ok()) {
        if let Some(why) = syntax_regression(&p, before.trim_start_matches('\u{feff}'), content.trim_start_matches('\u{feff}')) {
            return Ok(syntax_refusal(&p, &why));
        }
    }
    // Create parent directories if needed
    if let Some(parent) = p.parent() {
        if let Err(e) = on_disk(parent, |p| std::fs::create_dir_all(p)).await {
            return Ok(json!({ "error": format!("failed to create parent directories: {e}") }).to_string());
        }
    }
    match crate::util::atomic::write_async(p.clone(), content.as_bytes().to_vec()).await {
        Ok(_) => {
            note_written(chat_id, &p, content.as_bytes());
            let mut out = json!({
                "path": p.to_string_lossy(),
                "bytes_written": content.len(),
                "created": current.is_none(),
                "ok": true
            });
            // An overwrite is drawn as the change it made, not as a new file.
            // Text only: a binary file's bytes are no diff a model can read.
            if let Some(before) = current.as_deref().filter(|b| std::str::from_utf8(b).is_ok()) {
                out["diff"] = json!(crate::diffs::unified(&text_of(before), &text_of(content.as_bytes())));
            }
            Ok(out.to_string())
        }
        Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
    }
}

/// Text of a file's bytes as an edit sees it: BOM dropped, lossy past UTF-8.
fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes)).into_owned()
}

/// The refusal for a change made against a version of the file someone else
/// has since changed: their change as a diff, and the chat now counts as having
/// seen the current file, so it can redo the change at once without a `read`.
fn conflict_refusal(p: &Path, base: &[u8], current: &[u8], chat_id: &str, why: &str) -> String {
    json!({
        "error": format!("{} changed since you read it, and {why}", p.to_string_lossy()),
        "error_kind": "conflict",
        "path": p.to_string_lossy(),
        "their_change": crate::diffs::unified(&text_of(base), &text_of(current)),
        "changed_by_chat": last_writer(p, chat_id),
        "next": "Their change is in `their_change`, and you now hold the current version: redo your \
                 change against it. No need to read the file again.",
    })
    .to_string()
}

fn syntax_refusal(p: &Path, why: &str) -> String {
    json!({
        "error": format!("change refused — {why}. Nothing was written."),
        "error_kind": "syntax",
        "path": p.to_string_lossy(),
    })
    .to_string()
}

/// `present_file` — surface an already-existing file inline in the chat without
/// (re)writing it. Read-only: the model produces or edits the file with another
/// tool, then presents it here. Relative paths resolve against the working
/// directory; format is taken from the extension unless overridden.
pub async fn present_file(args: &Value, project_dir: Option<&str>) -> AppResult<String> {
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if path.is_empty() {
        return Ok(json!({ "error": "present_file requires a 'path'" }).to_string());
    }

    let p = match path_candidates(path, project_dir)
        .into_iter()
        .map(|c| c.path)
        .find(|c| c.is_file())
    {
        Some(p) => p,
        None => {
            return Ok(json!({
                "error": format!(
                    "file does not exist: {}",
                    resolve_path(path, project_dir).to_string_lossy()
                ),
                "how_to_write_the_path": path_syntax_hint(project_dir),
            })
            .to_string());
        }
    };

    if let Some(why) = crate::own_data::refuse(&p) {
        return Ok(json!({ "error": why }).to_string());
    }

    // Format: explicit override, else inferred from the extension. Normalize the
    // html alias so the frontend keys on a single value.
    let format = args
        .get("format")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default()
        });
    let format = if format == "htm" { "html".to_string() } else { format };
    // Anything but the two other places is a tab: a model's guess at a value
    // should still show the file.
    let show = match args.get("show").and_then(|v| v.as_str()) {
        Some(s @ ("beside" | "window")) => s,
        _ => "tab",
    };

    Ok(json!({
        "rendered": "present_file",
        "ok": true,
        "path": p.to_string_lossy(),
        "filename": p.file_name().map(|f| f.to_string_lossy().to_string()),
        "format": format,
        "show": show,
    })
    .to_string())
}

// ---------------------------------------------------------------------------
// 0.9.1 — file management: move/rename, copy, delete, create folder.
// ---------------------------------------------------------------------------

/// The scope check every tool makes, and nothing else — for tests elsewhere in
/// the crate (`grants`) that need to prove a path is or is not reachable
/// without standing up a stream sink.
#[cfg(test)]
pub(crate) async fn read_for_test(args: &Value, zone_config: &Value, project_dir: Option<&str>) -> String {
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    match checked_path(path, zone_config, project_dir) {
        Ok(p) => std::fs::read_to_string(p).unwrap_or_default(),
        Err(e) => e,
    }
}

/// Resolve a path and check it against the allowed roots, returning the error
/// JSON the tools return verbatim when it fails. Shared by every file tool so
/// the scoping rules can't drift between them.
pub(crate) fn checked_path(
    path: &str,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> Result<PathBuf, String> {
    let roots = allowed_roots(zone_config, project_dir);
    if roots.is_empty() {
        return Err(
            json!({ "error": "no project directory or allowed_roots configured for file tools" })
                .to_string(),
        );
    }
    if path.trim().is_empty() {
        return Err(json!({ "error": "a 'path' is required" }).to_string());
    }
    // Whatever roots there are: a chat's saved outputs are its own.
    if let Some(why) = readings(path, project_dir).iter().find_map(|p| super::outputs::refuse(p, zone_config)) {
        return Err(json!({ "error": why }).to_string());
    }
    let p = resolve_in_roots(path, &roots, project_dir)?;
    match crate::own_data::refuse(&p) {
        Some(why) => Err(json!({ "error": why }).to_string()),
        None => Ok(p),
    }
}

/// The path a call to `tool` would act on, for `key_guard`; none when the tool will refuse it anyway.
pub(crate) fn opens(tool: &str, path: &str, zone_config: &Value, project_dir: Option<&str>) -> Option<PathBuf> {
    if tool == "present_file" {
        return path_candidates(path, project_dir).into_iter().map(|c| c.path).find(|c| c.is_file());
    }
    checked_path(path, zone_config, project_dir).ok()
}

/// The git history in a folder (a `.git` folder, or a repository without a checkout), its own or that of one inside, or the one
/// the folder is a part of. Not a link's, nor that of a linked copy: its `.git` is a file, and the history is elsewhere.
fn git_history(dir: &Path) -> Option<PathBuf> {
    let is_one = |d: &Path| {
        let named = d.file_name().is_some_and(|n| n.eq_ignore_ascii_case(".git"));
        d.is_dir() && (named || d.join("HEAD").is_file() && d.join("objects").is_dir() && d.join("refs").is_dir())
    };
    if !dir.is_dir() || dir.is_symlink() {
        return None;
    }
    if let Some(above) = dir.ancestors().skip(1).find(|d| is_one(d)) {
        return Some(above.to_path_buf());
    }
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        if is_one(&d) {
            return Some(d);
        }
        dirs.extend(std::fs::read_dir(&d).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()));
    }
    None
}

/// Why a folder may not be deleted or moved: a project's git history would go with it.
async fn keeps_history(dir: &Path) -> Option<String> {
    let d = dir.to_path_buf();
    let found = tokio::task::spawn_blocking(move || git_history(&d)).await.ok()??;
    Some(json!({ "error": format!(
        "{} holds a project's git history, or a part of it ({}), so it is not deleted or moved. Nothing was changed. If it should go, tell the user, who can do it themselves; don't do it with a command instead.",
        dir.to_string_lossy(), found.to_string_lossy()
    ) }).to_string())
}

/// Two names of one place ("Docs" and "docs" where the disk ignores case).
fn same_place(a: &Path, b: &Path) -> bool {
    a.canonicalize().ok().is_some_and(|a| b.canonicalize().is_ok_and(|b| a == b))
}

/// Why a move may not go there: a folder is in the way, and one is never replaced.
fn replaces_folder(src: &Path, dst: &Path) -> Option<String> {
    (dst.is_dir() && !same_place(src, dst)).then(|| {
        json!({ "error": format!("{} is a folder, and a move never replaces a folder. Nothing was moved. To put it inside, name the new path in that folder", dst.to_string_lossy()) }).to_string()
    })
}

/// What `move_file` or `delete_file` would refuse whatever the user answers, for before they are asked.
pub async fn never(name: &str, args: &Value, zone_config: &Value, project_dir: Option<&str>) -> Option<String> {
    let at = |key: &str| checked_path(args.get(key)?.as_str()?, zone_config, project_dir).ok();
    match name {
        "delete_file" => keeps_history(&at("path")?).await,
        "move_file" => {
            let (src, dst) = (at("from")?, at("to")?);
            match replaces_folder(&src, &dst) {
                None => keeps_history(&src).await,
                why => why,
            }
        }
        _ => None,
    }
}

/// [`checked_path`] for a call that moves or deletes whatever is at the path, a whole folder included.
fn checked_tree(path: &str, zone_config: &Value, project_dir: Option<&str>) -> Result<PathBuf, String> {
    let mut p = checked_path(path, zone_config, project_dir)?;
    // `link/` and `link/.` name the folder a link points to, and the system then deletes or moves that; the link is meant.
    let plain: PathBuf = p.components().collect();
    if plain.is_symlink() {
        p = plain;
    }
    match crate::own_data::refuse_tree(&p) {
        Some(why) => Err(json!({ "error": why }).to_string()),
        None => Ok(p),
    }
}

/// `change` made to `path` as one step.
async fn on_disk(path: &Path, change: fn(&Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let path = path.to_path_buf();
    step(move || change(&path)).await
}

async fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let (from, to) = (from.to_path_buf(), to.to_path_buf());
    step(move || std::fs::rename(from, to)).await
}

/// `move_file` — move or rename a file/folder within the allowed roots. Both
/// endpoints are scope-checked: a move can't be used to escape the roots.
pub async fn move_file(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> AppResult<String> {
    let from = args.get("from").and_then(|v| v.as_str()).unwrap_or("");
    let to = args.get("to").and_then(|v| v.as_str()).unwrap_or("");
    let overwrite = args.get("overwrite").and_then(|v| v.as_bool()).unwrap_or(false);

    let src = match checked_tree(from, zone_config, project_dir) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    let dst = match checked_tree(to, zone_config, project_dir) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    if !src.exists() {
        return Ok(json!({ "error": format!("source does not exist: {}", src.to_string_lossy()) }).to_string());
    }
    if let Some(why) = replaces_folder(&src, &dst) {
        return Ok(why);
    }
    if let Some(why) = keeps_history(&src).await {
        return Ok(why);
    }
    let same = same_place(&src, &dst);
    // A link whose target is missing is there too: a rename would replace it without a word.
    let taken = dst.symlink_metadata().is_ok();
    if taken && !overwrite {
        return Ok(json!({
            "error": format!("destination already exists: {} — pass overwrite: true to replace it", dst.to_string_lossy())
        })
        .to_string());
    }
    if let Some(parent) = dst.parent() {
        if let Err(e) = on_disk(parent, |p| std::fs::create_dir_all(p)).await {
            return Ok(json!({ "error": format!("failed to create destination directory: {e}") }).to_string());
        }
    }
    if same && src.is_symlink() {
        return Ok(json!({ "error": "that is a link to the destination itself. Nothing was moved." }).to_string());
    }
    if same && dst.is_symlink() && src.is_dir() {
        return Ok(json!({ "error": "the destination is a link to that folder. Nothing was moved." }).to_string());
    }
    // A rename replaces a file atomically (on Windows too), so only a folder taking a
    // file's place needs it gone first: put aside, not deleted, until the move is made,
    // or a move that then failed (a folder to another volume) had already lost it.
    let mut aside = None;
    if taken && !same && src.is_dir() {
        let name = dst.file_name().unwrap_or_default().to_string_lossy();
        // A name the user can find and read: a crash before the move is made leaves it.
        let old = dst.with_file_name(format!("{name} (replaced by MultiZone {})", &crate::commands::new_id()[..8]));
        if let Err(e) = rename(&dst, &old).await {
            return Ok(json!({ "error": format!("failed to replace destination: {e}") }).to_string());
        }
        aside = Some(old);
    }
    let mut moved = rename(&src, &dst).await;
    if moved.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::CrossesDevices) && src.is_file() {
        // Another volume: copy whole, then remove the source only once the copy is in place.
        let (s, d) = (src.clone(), dst.clone());
        moved = step(move || crate::util::atomic::copy(&s, &d).and_then(|_| std::fs::remove_file(&s))).await;
    }
    let mut left = None;
    if let Some(old) = aside {
        if moved.is_err() {
            if let Err(e) = rename(&old, &dst).await {
                return Ok(json!({ "error": format!("the move failed, and what was at the destination is now at {}: {e}", old.to_string_lossy()) }).to_string());
            }
        } else {
            left = on_disk(&old, |p| std::fs::remove_file(p)).await.err().map(|e| format!("what was at the destination could not be deleted ({e}); it is now at {}", old.to_string_lossy()));
        }
    }
    match moved {
        Ok(_) => {
            let mut said = json!({ "ok": true, "from": src.to_string_lossy(), "to": dst.to_string_lossy() });
            if let Some(left) = left {
                said["note"] = json!(left);
            }
            Ok(said.to_string())
        }
        Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
    }
}

/// `copy_file` — copy a single file. Directories are refused (a recursive copy
/// is rarely what a model means, and is easy to do accidentally at scale).
pub async fn copy_file(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> AppResult<String> {
    let from = args.get("from").and_then(|v| v.as_str()).unwrap_or("");
    let to = args.get("to").and_then(|v| v.as_str()).unwrap_or("");
    let overwrite = args.get("overwrite").and_then(|v| v.as_bool()).unwrap_or(false);

    let src = match checked_path(from, zone_config, project_dir) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    let dst = match checked_path(to, zone_config, project_dir) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    if !src.is_file() {
        return Ok(json!({ "error": "copy_file copies a single file; source is missing or is a directory" }).to_string());
    }
    if dst.exists() && !overwrite {
        return Ok(json!({
            "error": format!("destination already exists: {} — pass overwrite: true to replace it", dst.to_string_lossy())
        })
        .to_string());
    }
    if let Some(parent) = dst.parent() {
        if let Err(e) = on_disk(parent, |p| std::fs::create_dir_all(p)).await {
            return Ok(json!({ "error": format!("failed to create destination directory: {e}") }).to_string());
        }
    }
    let (s, d) = (src.clone(), dst.clone());
    let copied = step(move || crate::util::atomic::copy(&s, &d)).await;
    match copied {
        Ok(bytes) => Ok(json!({
            "ok": true,
            "from": src.to_string_lossy(),
            "to": dst.to_string_lossy(),
            "bytes_copied": bytes,
        })
        .to_string()),
        Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
    }
}

/// `delete_file` — destructive, so it is classed dangerous (level 2) and always
/// goes through the approval gate. A directory is only removed when the model
/// explicitly passes `recursive: true`.
pub async fn delete_file(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> AppResult<String> {
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let recursive = args.get("recursive").and_then(|v| v.as_bool()).unwrap_or(false);

    let p = match checked_tree(path, zone_config, project_dir) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    if !p.exists() {
        return Ok(json!({ "error": format!("path does not exist: {}", p.to_string_lossy()) }).to_string());
    }
    // Never let a delete take out an allowed root itself.
    let roots = allowed_roots(zone_config, project_dir);
    let is_root = roots.iter().any(|r| {
        match (r.canonicalize(), p.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    });
    if is_root {
        return Ok(json!({ "error": "refusing to delete the project directory / allowed root itself" }).to_string());
    }

    if p.is_dir() {
        if !recursive {
            return Ok(json!({
                "error": "path is a directory — pass recursive: true to delete it and all of its contents"
            })
            .to_string());
        }
        if let Some(why) = keeps_history(&p).await {
            return Ok(why);
        }
        return match on_disk(&p, |p| std::fs::remove_dir_all(p)).await {
            Ok(_) => Ok(json!({ "ok": true, "deleted": p.to_string_lossy(), "kind": "directory" }).to_string()),
            Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
        };
    }
    match on_disk(&p, |p| std::fs::remove_file(p)).await {
        Ok(_) => Ok(json!({ "ok": true, "deleted": p.to_string_lossy(), "kind": "file" }).to_string()),
        Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
    }
}

/// `create_folder` — mkdir -p, idempotent.
pub async fn create_folder(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> AppResult<String> {
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let p = match checked_path(path, zone_config, project_dir) {
        Ok(p) => p,
        Err(e) => return Ok(e),
    };
    match on_disk(&p, |p| std::fs::create_dir_all(p)).await {
        Ok(_) => Ok(json!({ "ok": true, "path": p.to_string_lossy() }).to_string()),
        Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
    }
}

// ---------------------------------------------------------------------------
// 0.9.1 — file search: find_files (by name) and search_file_text (by content).
// ---------------------------------------------------------------------------

/// Directories never worth walking for either search tool. Keeps a search of a
/// real project from drowning in dependency and VCS noise.
pub(crate) const SKIP_DIRS: &[&str] = &[
    ".git", "node_modules", "target", "dist", "build", ".next", ".venv",
    "venv", "__pycache__", ".cache", ".svelte-kit", super::outputs::DIR,
];

const MAX_WALK_ENTRIES: usize = 20_000;
/// The most a tool takes into memory of one file.
const MAX_WHOLE_BYTES: u64 = 256 << 20;
/// Files above this size are skipped by the content search — they are almost
/// always binaries or build artifacts, and reading them would blow the budget.
const MAX_SEARCHABLE_BYTES: u64 = 2 * 1024 * 1024;

/// One folder's `.gitignore` and `.ignore`.
pub(crate) fn rules_in(dir: &Path) -> Option<Rc<Gitignore>> {
    let mut b = GitignoreBuilder::new(dir);
    let mut any = false;
    for name in [".gitignore", ".ignore"] {
        let file = dir.join(name);
        // `is_file`: opening a pipe of that name would wait for ever.
        if file.is_file() {
            let _ = b.add(file);
            any = true;
        }
    }
    any.then(|| b.build().ok()).flatten().map(Rc::new)
}

/// The nearest folder's rule wins, and a `!` rule brings a file back.
pub(crate) fn ignored(rules: &[Rc<Gitignore>], path: &Path, is_dir: bool) -> bool {
    rules.iter().rev().map(|r| r.matched(path, is_dir)).find(|m| !m.is_none()).is_some_and(|m| m.is_ignore())
}

/// The rules that reach `root` from the folders between it and `base`. `None` when `root` is itself left out:
/// a search aimed straight at an ignored folder searches it.
fn rules_above(root: &Path, base: &Path) -> Option<Vec<Rc<Gitignore>>> {
    let mut rules = Vec::new();
    let mut dir = base.to_path_buf();
    for part in root.strip_prefix(base).unwrap_or(Path::new("")).components() {
        rules.extend(rules_in(&dir));
        dir.push(part);
        if ignored(&rules, &dir, true) {
            return None;
        }
    }
    // `dist/*`, or a venv's own `*`: the folder isn't named, everything in it is.
    let mut own = rules.clone();
    own.extend(rules_in(&dir));
    (dir == base || !ignored(&own, &dir.join("mz-probe"), false)).then_some(rules)
}

#[derive(Default)]
struct Walk {
    files: Vec<PathBuf>,
    /// Files and folders the ignore files name. Not walked.
    left_out: Vec<PathBuf>,
    cut: bool,
}

/// Collect every file under `root` (depth-first), skipping noise directories and,
/// with a `base`, what the ignore files between `base` and the file name (the
/// rule `knowledge::collect_files` uses: none from above the project, no global
/// excludes). Stops at `MAX_WALK_ENTRIES` so a search over a huge tree terminates.
fn walk_files(root: &Path, base: Option<&Path>) -> Walk {
    // A file as the root is searched itself: read_dir failed on it, and grep
    // reported "0 files searched, no matches" for a file that had them.
    if root.is_file() {
        return Walk { files: vec![root.to_path_buf()], ..Walk::default() };
    }
    let above = base.and_then(|b| rules_above(root, b));
    let use_rules = above.is_some();
    let held = crate::own_data::held();
    let mut out = Walk::default();
    let mut stack = vec![(root.to_path_buf(), above.unwrap_or_default())];
    'walk: while let Some((dir, mut rules)) = stack.pop() {
        if held.whole(&dir) {
            continue;
        }
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => continue,
        };
        if use_rules {
            rules.extend(rules_in(&dir));
        }
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir && SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            if ignored(&rules, &path, is_dir) {
                out.left_out.push(path);
            } else if is_dir {
                stack.push((path, rules.clone()));
            } else {
                out.files.push(path);
                if out.files.len() >= MAX_WALK_ENTRIES {
                    out.cut = true;
                    break 'walk;
                }
            }
        }
    }
    // A `*` in the project's own ignore file would otherwise leave nothing to search.
    if out.files.is_empty() && !out.left_out.is_empty() {
        return walk_files(root, None);
    }
    out.files.sort_unstable_by(|a, b| a.as_os_str().cmp(b.as_os_str()));
    out.left_out.sort();
    out
}

/// The most of what was left out that is looked through to say whether it matches too.
const PROBE_FILES: usize = 2_000;
const PROBE_BYTES: u64 = 8 * 1024 * 1024;

/// The line that says a search left out something that would have matched, or could have.
/// `matches` answers for one file, and adds to the bytes it read.
fn left_out_note(left_out: Vec<PathBuf>, root: &Path, mut matches: impl FnMut(&Path, &mut u64) -> bool) -> Option<String> {
    let (mut todo, mut seen, mut read) = (left_out, 0usize, 0u64);
    todo.reverse();
    while let Some(path) = todo.pop() {
        if seen >= PROBE_FILES || read >= PROBE_BYTES {
            return Some("Not all files that .gitignore/.ignore leave out were checked. include_ignored: true searches them.".into());
        }
        if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            let walk = walk_files(&path, None);
            todo.extend(walk.files.into_iter().rev());
            continue;
        }
        seen += 1;
        if matches(&path, &mut read) {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            return Some(format!("Files that .gitignore/.ignore leave out match too (e.g. {rel}). include_ignored: true, or their folder as `path`, searches them."));
        }
    }
    None
}

/// The folder whose ignore files count for a search of `root`: the given folder it is in.
fn rules_base(args: &Value, root: &Path, zone_config: &Value, project_dir: Option<&str>) -> Option<PathBuf> {
    if args.get("include_ignored").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }
    let plain = !root.components().any(|c| c == std::path::Component::ParentDir);
    let given = project_dir.filter(|d| !d.trim().is_empty()).map(PathBuf::from).into_iter().chain(given_roots(zone_config, project_dir));
    Some(given.into_iter().find(|b| plain && root.starts_with(b)).unwrap_or_else(|| root.to_path_buf()))
}

/// At most 300 characters of a line, around the match: a minified file is one line, and its start says nothing.
fn excerpt(line: &str, re: &regex::Regex) -> String {
    let line = line.trim();
    let len = line.chars().count();
    if len <= 300 {
        return line.to_string();
    }
    let at = re.find(line).map_or(0, |m| line[..m.start()].chars().count());
    let from = at.saturating_sub(100).min(len - 300);
    let cut: String = line.chars().skip(from).take(300).collect();
    format!("{}{cut}{}", if from > 0 { "…" } else { "" }, if from + 300 < len { "…" } else { "" })
}

fn walk_cut_note() -> String {
    format!("Only the first {MAX_WALK_ENTRIES} files here were looked at, so others may match. Give a folder further down as `path`.")
}

/// Search root: the caller's `path` when given, else the project directory, else
/// the first allowed root. Always scope-checked.
pub(crate) fn search_root(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> Result<PathBuf, String> {
    let roots = allowed_roots(zone_config, project_dir);
    if roots.is_empty() {
        return Err(
            json!({ "error": "no project directory or allowed_roots configured for file tools" })
                .to_string(),
        );
    }
    match args.get("path").and_then(|v| v.as_str()).map(str::trim) {
        Some(p) if !p.is_empty() => checked_path(p, zone_config, project_dir),
        _ => {
            let root = project_dir
                .filter(|d| !d.trim().is_empty())
                .map(PathBuf::from)
                .into_iter()
                .chain(roots.iter().cloned())
                .find(|r| r.is_dir())
                .unwrap_or_else(|| roots[0].clone());
            super::outputs::refuse(&root, zone_config).map_or(Ok(root), |why| Err(json!({ "error": why }).to_string()))
        }
    }
}

/// `glob` — glob over file paths. Matches against both the path relative
/// to the search root and the bare filename, so "*.rs" behaves the way a user
/// expects without requiring a leading "**/".
pub async fn find_files(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> AppResult<String> {
    let pattern = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("").trim();
    if pattern.is_empty() {
        return Ok(json!({ "error": "a glob 'pattern' is required" }).to_string());
    }
    let max = args
        .get("max_results")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, 1000) as usize)
        .unwrap_or(100);
    let root = match search_root(args, zone_config, project_dir) {
        Ok(r) => r,
        Err(e) => return Ok(e),
    };

    let glob = match globset::GlobBuilder::new(pattern)
        .literal_separator(false)
        .case_insensitive(true)
        .build()
    {
        Ok(g) => g.compile_matcher(),
        Err(e) => return Ok(json!({ "error": format!("invalid glob pattern: {e}") }).to_string()),
    };

    let base = rules_base(args, &root, zone_config, project_dir);
    let root_for_walk = root.clone();
    let (matches, total, cut, left) = tokio::task::spawn_blocking(move || {
        let walk = walk_files(&root_for_walk, base.as_deref());
        let hit = |f: &Path| {
            let rel = f.strip_prefix(&root_for_walk).unwrap_or(f).to_string_lossy().replace('\\', "/");
            let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            (glob.is_match(rel.as_str()) || glob.is_match(name.as_str())).then_some(rel)
        };
        let mut matches: Vec<String> = walk.files.iter().filter_map(|f| hit(f)).collect();
        matches.sort();
        let total = matches.len();
        matches.truncate(max);
        let left = left_out_note(walk.left_out, &root_for_walk, |f, _| hit(f).is_some());
        (matches, total, walk.cut, left)
    })
    .await
    .unwrap_or_default();

    let mut notes: Vec<String> = Vec::new();
    if total > max {
        notes.push(format!("{total} files match; these are the first {max} by path. Narrow `pattern` or `path`, or raise max_results (up to 1000)."));
    }
    if cut {
        notes.push(walk_cut_note());
    }
    if let Some(left) = left {
        notes.push(left);
    } else if total == 0 && !cut {
        notes.push("No files matched. Try a looser pattern, e.g. \"*name*\".".to_string());
    }

    Ok(json!({
        "root": root.to_string_lossy(),
        "pattern": pattern,
        "count": matches.len(),
        "truncated": cut || total > max,
        "files": matches,
        "note": (!notes.is_empty()).then(|| notes.join(" ")),
    })
    .to_string())
}

/// `grep` — regex/literal content search, returning path + line
/// number + the matching line. The exact-search counterpart to the semantic
/// `search_local_files`.
pub async fn search_file_text(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> AppResult<String> {
    let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
    if query.trim().is_empty() {
        return Ok(json!({ "error": "a 'query' is required" }).to_string());
    }
    let literal = args.get("literal").and_then(|v| v.as_bool()).unwrap_or(false);
    let case_sensitive = args.get("case_sensitive").and_then(|v| v.as_bool()).unwrap_or(false);
    let max = args
        .get("max_results")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(1, 500) as usize)
        .unwrap_or(50);
    let root = match search_root(args, zone_config, project_dir) {
        Ok(r) => r,
        Err(e) => return Ok(e),
    };

    let pattern = if literal { regex::escape(query) } else { query.to_string() };
    let re = match regex::RegexBuilder::new(&pattern)
        .case_insensitive(!case_sensitive)
        .size_limit(1 << 20)
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            return Ok(json!({
                "error": format!("invalid regular expression: {e} — pass literal: true to search for it as plain text")
            })
            .to_string())
        }
    };

    let file_glob = match args.get("glob").and_then(|v| v.as_str()).map(str::trim).filter(|g| !g.is_empty()) {
        Some(g) => match globset::GlobBuilder::new(g)
            .literal_separator(false)
            .case_insensitive(true)
            .build()
        {
            Ok(built) => Some(built.compile_matcher()),
            Err(e) => return Ok(json!({ "error": format!("invalid glob: {e}") }).to_string()),
        },
        None => None,
    };

    let base = rules_base(args, &root, zone_config, project_dir);
    let root_for_walk = root.clone();
    let root_for_scan = root.clone();
    let guard = crate::key_guard::Guard::new(zone_config);
    let roots = allowed_roots(zone_config, project_dir);
    let scan = tokio::task::spawn_blocking(move || {
        let walk = walk_files(&root_for_walk, base.as_deref());
        let shut = guard.passes_over(&root_for_walk);
        let mut passed_over = 0usize;
        let mut hits: Vec<Value> = Vec::new();
        let cut = walk.cut;
        let mut truncated = cut;
        let mut full = false;
        let mut too_big = 0usize;
        let mut files_searched = 0usize;
        let held = crate::own_data::held();

        let rel_of = |f: &Path| {
            let rel = f.strip_prefix(&root_for_scan).unwrap_or(f);
            let rel = if rel.as_os_str().is_empty() { f.file_name().map(Path::new).unwrap_or(f) } else { rel };
            rel.to_string_lossy().replace('\\', "/")
        };
        let wanted = |f: &Path| {
            file_glob.as_ref().is_none_or(|g| {
                let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                g.is_match(rel_of(f).as_str()) || g.is_match(name.as_str())
            })
        };
        let openable = |f: &Path| !held.has_file(f) && !(f.is_symlink() && !is_within_roots(f, &roots));
        // Binary sniff: a NUL byte in the first block means don't treat it as text.
        let binary = |bytes: &[u8]| bytes.iter().take(1024).any(|b| *b == 0) && encoding_rs::Encoding::for_bom(bytes).is_none();

        for f in &walk.files {
            if hits.len() >= max {
                full = true;
                break;
            }
            if !wanted(f) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(f) else { continue };
            if !meta.is_file() || !openable(f) {
                continue;
            }
            if shut(f) {
                passed_over += 1;
                continue;
            }
            if meta.len() > MAX_SEARCHABLE_BYTES {
                let mut head = Vec::new();
                let read = std::fs::File::open(f).and_then(|file| std::io::Read::read_to_end(&mut std::io::Read::take(file, 1024), &mut head));
                too_big += usize::from(read.is_ok() && !binary(&head));
                continue;
            }
            let bytes = match read_whole(f) {
                Ok(b) => b,
                Err(_) => continue,
            };
            if binary(&bytes) {
                continue;
            }
            files_searched += 1;
            let content = bytes_to_string(bytes);
            for (i, line) in content.lines().enumerate() {
                if re.is_match(line) {
                    if hits.len() >= max {
                        full = true;
                        break;
                    }
                    hits.push(json!({
                        "file": rel_of(f),
                        "line": i + 1,
                        "text": excerpt(line, &re),
                    }));
                }
            }
        }
        truncated |= full;
        let left = left_out_note(walk.left_out, &root_for_scan, |f, read| {
            if !wanted(f) || !openable(f) {
                return false;
            }
            if shut(f) {
                passed_over += 1;
                return false;
            }
            let searchable = std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.len() <= MAX_SEARCHABLE_BYTES);
            let Some(bytes) = searchable.then(|| read_whole(f).ok()).flatten() else { return false };
            *read += bytes.len() as u64;
            !binary(&bytes) && bytes_to_string(bytes).lines().any(|l| re.is_match(l))
        });
        let mut notes: Vec<String> = Vec::new();
        if full {
            notes.push(format!("Stopped at {max} matches. Narrow `path` or `glob`, or raise max_results (up to 500)."));
        }
        if cut {
            notes.push(walk_cut_note());
        }
        if too_big > 0 {
            notes.push(format!("{too_big} files over 2 MB were not searched; use `bash` for those."));
        }
        notes.extend(left);
        (hits, truncated, notes, files_searched, passed_over)
    })
    .await;

    let (hits, truncated, notes, files_searched, passed_over) = match scan {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "error": format!("search task failed: {e}") }).to_string()),
    };

    let mut out = json!({
        "root": root.to_string_lossy(),
        "query": query,
        "files_searched": files_searched,
        "count": hits.len(),
        "truncated": truncated,
        "matches": hits,
    });
    if !notes.is_empty() {
        out["note"] = json!(notes.join(" "));
    }
    if passed_over > 0 {
        out["not_searched"] = json!(format!("{passed_over} files in places where keys or passwords are saved were passed over. To search one, give its path as `path`: the user is asked first"));
    }
    Ok(out.to_string())
}

// ─── Editing (0.14.0) ────────────────────────────────────────────────────────
//
// An edit used to be `current.replacen(old_text, new_text, 1)` guarded by a
// `contains` check, which fails in two directions. A `old_text` that appears
// twice edited the *first* one and reported success — a wrong edit that claims
// to have worked, which is the worst thing a file tool can do. And an anchor
// that differed by a trailing space or a level of indentation was refused
// outright, costing a turn to a difference that changes nothing.
//
// Resolution now lives in one place because the approval prompt previews the
// same edit (`review::proposal`) and the diff a user agrees to has to be the
// diff that lands.

/// How an edit's anchor was found in the file.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum EditMatch {
    /// `old_text` was present byte for byte.
    Exact,
    /// Matched line-wise ignoring indentation and trailing whitespace.
    Tolerant,
}

impl EditMatch {
    fn as_str(self) -> &'static str {
        match self {
            EditMatch::Exact => "exact",
            EditMatch::Tolerant => "whitespace-tolerant",
        }
    }
}

#[derive(Debug)]
pub struct ResolvedEdit {
    pub updated: String,
    pub matched: EditMatch,
    /// How many places the anchor identified. Always 1 unless `replace_all`.
    pub occurrences: usize,
}

/// Resolve an `edit` call's arguments against the file as it is: either one
/// `old_text`/`new_text` pair, or several in `edits[]` (pi's shape). Used by the
/// tool and by the approval preview, so the diff the user sees is the one that
/// lands.
///
/// ponytail: `edits[]` are applied in order, each against the result of the
/// one before, so a later edit may match text an earlier one introduced. pi
/// matches every edit against the original and forbids overlap; do that if it
/// ever bites.
pub fn resolve_edit_args(current: &str, args: &Value) -> Result<ResolvedEdit, String> {
    let Some(edits) = args.get("edits").and_then(|v| v.as_array()).filter(|a| !a.is_empty()) else {
        let (old_text, new_text) = edit_pair(args);
        let replace_all = args.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false);
        return resolve_edit(current, old_text, new_text, replace_all);
    };
    let mut text = current.to_string();
    let mut matched = EditMatch::Exact;
    let mut occurrences = 0;
    for (i, e) in edits.iter().enumerate() {
        let (old_text, new_text) = edit_pair(e);
        let r = resolve_edit(&text, old_text, new_text, false)
            .map_err(|why| format!("edits[{i}]: {why} Nothing was written — fix that edit and resend all of them."))?;
        if r.matched != EditMatch::Exact {
            matched = r.matched;
        }
        occurrences += r.occurrences;
        text = r.updated;
    }
    Ok(ResolvedEdit { updated: text, matched, occurrences })
}

/// Work out what an edit would leave in the file, or why it cannot be applied.
///
/// The refusals are written for the model that has to act on them: they say
/// what was wrong *and* what to do differently, because "not found" on its own
/// reliably produces the same call again.
pub fn resolve_edit(
    current: &str,
    old_text: &str,
    new_text: &str,
    replace_all: bool,
) -> Result<ResolvedEdit, String> {
    // A CRLF file is edited as LF and written back as CRLF, so an anchor the
    // model quoted with `\n` still matches exactly and the lines it adds don't
    // come out as LF in the middle of a CRLF file. A file mixing the two is
    // left as it is (the tolerant match still sees through a `\r`).
    if is_crlf(current) {
        let lf = |t: &str| t.replace("\r\n", "\n");
        let mut r = resolve_edit_lf(&lf(current), &lf(old_text), &lf(new_text), replace_all)?;
        r.updated = r.updated.replace('\n', "\r\n");
        return Ok(r);
    }
    resolve_edit_lf(current, old_text, new_text, replace_all)
}

/// `{old_text, new_text}`, also read as `{search, replace}` (the search/replace
/// block shape) and `{old_string, new_string}` — the names models trained on
/// other harnesses reach for. `llm::repair` leaves keys it doesn't know alone,
/// and it never looks inside `edits[]`, so the aliases are read here.
fn edit_pair(v: &Value) -> (&str, &str) {
    // Without a byte order mark: the file is matched without its own, which is put back on writing.
    let get = |keys: &[&str]| {
        keys.iter().find_map(|k| v.get(*k).and_then(Value::as_str)).unwrap_or("").trim_start_matches('\u{feff}')
    };
    (get(&["old_text", "search", "old_string"]), get(&["new_text", "replace", "new_string"]))
}

fn is_crlf(s: &str) -> bool {
    s.contains("\r\n") && !s.replace("\r\n", "").contains('\n')
}

/// `content` with the line ends of the file it replaces, when all of that file's are CRLF: a model writes `\n`, and every line would
/// show as changed. As `edit` does, and as other agents' own write does. And with that file's byte order mark, which a model never
/// sees: without it Excel misreads a CSV's accents, and Windows PowerShell a script's.
pub(crate) fn in_its_lines<'a>(before: &str, content: &'a str) -> std::borrow::Cow<'a, str> {
    let out: std::borrow::Cow<str> = if is_crlf(before) { content.replace("\r\n", "\n").replace('\n', "\r\n").into() } else { content.into() };
    if before.starts_with('\u{feff}') && !out.starts_with('\u{feff}') { format!("\u{feff}{out}").into() } else { out }
}

/// 1-based line of a byte offset.
fn line_at(s: &str, offset: usize) -> usize {
    s[..offset].matches('\n').count() + 1
}

/// "lines 3, 9 and 14", capped so a hundred matches stay one sentence.
fn line_list(lines: &[usize]) -> String {
    let mut shown: Vec<String> = lines.iter().take(10).map(usize::to_string).collect();
    if lines.len() > 10 {
        shown.push(format!("{} more", lines.len() - 10));
    }
    match shown.len() {
        1 => format!("line {}", shown[0]),
        n => format!("lines {} and {}", shown[..n - 1].join(", "), shown[n - 1]),
    }
}

/// Where the file comes closest to a block that matched nowhere, with line
/// numbers, so the model can see what is really there instead of re-sending
/// the same block. `None` when nothing is at least half alike, or the file is
/// too big to compare line by line cheaply.
fn closest_region(current: &str, old_text: &str) -> Option<String> {
    let needle: Vec<&str> = old_text.lines().map(str::trim).collect();
    let lines: Vec<&str> = current.lines().collect();
    let k = needle.len().min(lines.len());
    // shortcut: past ~100k line comparisons there is no hint; a prefilter on
    // the first line would lift that if huge files start mattering.
    if k == 0 || lines.len() * k > 100_000 {
        return None;
    }
    // The line count says nothing about a minified file, whose one line took minutes: a hint is
    // worth a moment, and half a comparison is no hint.
    let until = Instant::now() + std::time::Duration::from_secs(1);
    let mut best = (0.0f32, 0usize);
    for start in 0..=lines.len() - k {
        if Instant::now() > until {
            return None;
        }
        let score = (0..k)
            .map(|i| similar::TextDiff::configure().deadline(until).diff_chars(lines[start + i].trim(), needle[i]).ratio())
            .sum::<f32>()
            / needle.len() as f32;
        if score > best.0 {
            best = (score, start);
        }
    }
    if best.0 < 0.5 {
        return None;
    }
    let (from, to) = (best.1, best.1 + k);
    let shown: Vec<String> =
        lines[from..to].iter().enumerate().map(|(i, l)| format!("{:>5}| {}{}", from + i + 1, l.chars().take(MAX_LINE_CHARS).collect::<String>(), if l.chars().count() > MAX_LINE_CHARS { "… [line clipped]" } else { "" })).collect();
    Some(format!(
        "The closest is lines {}-{} ({}% alike):\n{}",
        from + 1,
        to,
        (best.0 * 100.0).round(),
        shown.join("\n")
    ))
}

fn resolve_edit_lf(
    current: &str,
    old_text: &str,
    new_text: &str,
    replace_all: bool,
) -> Result<ResolvedEdit, String> {
    if old_text.is_empty() {
        return Err("old_text is empty — it must be the text to replace. To create or overwrite \
                    a file use write; to append, read the file and edit against its end."
            .into());
    }
    if old_text == new_text {
        return Err("old_text and new_text are identical — this edit would change nothing".into());
    }

    let exact = current.matches(old_text).count();
    match exact {
        1 => {
            return Ok(ResolvedEdit {
                updated: current.replacen(old_text, new_text, 1),
                matched: EditMatch::Exact,
                occurrences: 1,
            })
        }
        n if n > 1 => {
            if replace_all {
                return Ok(ResolvedEdit {
                    updated: current.replace(old_text, new_text),
                    matched: EditMatch::Exact,
                    occurrences: n,
                });
            }
            let at: Vec<usize> = current.match_indices(old_text).map(|(i, _)| line_at(current, i)).collect();
            return Err(format!(
                "old_text appears {n} times in this file (at {}), so which one to change is \
                 ambiguous. Include more surrounding lines to make it unique, or set \
                 replace_all: true if every occurrence should change.",
                line_list(&at)
            ));
        }
        _ => {}
    }

    // No exact match. Try again line-wise, ignoring indentation and trailing
    // whitespace — the two things a model reproduces least reliably and which
    // most often mean nothing.
    let spans = tolerant_spans(current, old_text);
    match spans.len() {
        0 => Err(format!(
            "old_text was not found in the file, even ignoring indentation and trailing \
             whitespace. {}Read the file again — it may have changed since you last saw it.",
            closest_region(current, old_text).map(|c| format!("{c}\n")).unwrap_or_default()
        )),
        1 => {
            let (start, end) = spans[0];
            let mut indented = reindent(current, old_text, new_text, start);
            // The span took the last newline; moving the lines over dropped the replacement's.
            if old_text.ends_with('\n') && new_text.ends_with('\n') && !indented.ends_with('\n') {
                indented.push('\n');
            }
            let mut updated = String::with_capacity(current.len() + indented.len());
            updated.push_str(&current[..start]);
            updated.push_str(&indented);
            updated.push_str(&current[end..]);
            Ok(ResolvedEdit { updated, matched: EditMatch::Tolerant, occurrences: 1 })
        }
        n => Err(format!(
            "old_text has no exact match, and ignoring whitespace it matches {n} places (at {}) \
             — which one to change is ambiguous. Include more surrounding lines to make it unique.",
            line_list(&spans.iter().map(|(start, _)| line_at(current, *start)).collect::<Vec<_>>())
        )),
    }
}

/// Byte spans in `current` whose lines equal `old_text`'s lines once trimmed.
///
/// Deliberately line-based: an anchor that differs mid-line is a different
/// anchor, and guessing there is how a "helpful" edit tool corrupts a file.
fn tolerant_spans(current: &str, old_text: &str) -> Vec<(usize, usize)> {
    let needle: Vec<&str> = old_text.lines().collect();
    if needle.is_empty() {
        return Vec::new();
    }
    // (byte offset, line) for every line in the file.
    let mut lines: Vec<(usize, &str)> = Vec::new();
    let mut offset = 0usize;
    // An anchor quoted with its last newline takes the file's too, as an exact match does.
    let with_newline = old_text.ends_with('\n');
    for line in current.split_inclusive('\n') {
        lines.push((offset, line.trim_end_matches(['\n', '\r'])));
        offset += line.len();
    }
    if lines.len() < needle.len() {
        return Vec::new();
    }

    let trimmed: Vec<&str> = needle.iter().map(|l| l.trim()).collect();
    let mut out = Vec::new();
    for start in 0..=(lines.len() - needle.len()) {
        let hit = (0..needle.len()).all(|i| lines[start + i].1.trim() == trimmed[i]);
        if !hit {
            continue;
        }
        let begin = lines[start].0;
        let last = start + needle.len() - 1;
        // Otherwise end at the last matched line's end, keeping its newline out of
        // the span so the replacement doesn't have to reproduce it.
        let end = if with_newline {
            lines.get(last + 1).map_or(current.len(), |l| l.0)
        } else {
            lines[last].0 + lines[last].1.len()
        };
        out.push((begin, end));
    }
    out
}

/// Shift `new_text` onto the indentation the file actually uses at `start`.
///
/// A model that dropped four spaces from its anchor dropped them from the
/// replacement too, and writing that back verbatim would silently de-indent the
/// block it just edited.
fn reindent(current: &str, old_text: &str, new_text: &str, start: usize) -> String {
    let file_indent = leading_ws(current[start..].lines().next().unwrap_or(""));
    let old_indent = leading_ws(old_text.lines().next().unwrap_or(""));
    if file_indent == old_indent {
        return new_text.to_string();
    }
    if let Some(extra) = file_indent.strip_prefix(old_indent) {
        if !extra.is_empty() {
            return new_text
                .lines()
                .map(|l| if l.trim().is_empty() { l.to_string() } else { format!("{extra}{l}") })
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    if let Some(surplus) = old_indent.strip_prefix(file_indent) {
        if !surplus.is_empty() {
            return new_text
                .lines()
                .map(|l| l.strip_prefix(surplus).unwrap_or(l).to_string())
                .collect::<Vec<_>>()
                .join("\n");
        }
    }
    // Spaces quoted against a tab-indented file, or the other way round: each
    // replacement line's indent is converted at the ratio the anchor implies.
    let tabs = |s: &str| !s.is_empty() && s.chars().all(|c| c == '\t');
    let spaces = |s: &str| !s.is_empty() && s.chars().all(|c| c == ' ');
    let convert = |per_tab: usize, to_tabs: bool| -> String {
        new_text
            .lines()
            .map(|l| {
                let ws = leading_ws(l);
                let width: usize = ws.chars().map(|c| if c == '\t' { per_tab } else { 1 }).sum();
                let indent =
                    if to_tabs { "\t".repeat(width / per_tab) + &" ".repeat(width % per_tab) } else { " ".repeat(width) };
                format!("{indent}{}", &l[ws.len()..])
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    if spaces(old_indent) && tabs(file_indent) && old_indent.len() % file_indent.len() == 0 {
        return convert(old_indent.len() / file_indent.len(), true);
    }
    if tabs(old_indent) && spaces(file_indent) && file_indent.len() % old_indent.len() == 0 {
        return convert(file_indent.len() / old_indent.len(), false);
    }
    new_text.to_string()
}

fn leading_ws(line: &str) -> &str {
    &line[..line.len() - line.trim_start().len()]
}

/// Whether an edit broke the file's syntax, reported only when the file parsed
/// *before* the edit and does not after.
///
/// The regression framing is what keeps this honest. A guardrail is only worth
/// having if it fires when something is definitely wrong, and a checker that
/// misreads a construct misreads it in both versions — so comparing the two
/// cancels the checker's own blind spots out. A file that was already
/// unbalanced is left alone rather than being blamed on this edit.
fn syntax_regression(path: &Path, before: &str, after: &str) -> Option<String> {
    // Very large files aren't worth scanning twice on every edit.
    if after.len() > 512 * 1024 {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext == "json" {
        let was_valid = serde_json::from_str::<serde_json::Value>(before).is_ok();
        if !was_valid {
            return None;
        }
        if let Err(e) = serde_json::from_str::<serde_json::Value>(after) {
            return Some(format!("the file is no longer valid JSON ({e})"));
        }
        return None;
    }
    const BRACKETED: &[&str] = &[
        "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "c", "h", "cc", "cpp", "hpp", "java", "cs",
        "go", "css", "scss",
    ];
    if !BRACKETED.contains(&ext.as_str()) {
        return None;
    }
    unbalanced_at(before, &ext).is_none().then_some(())?;
    let line = unbalanced_at(after, &ext)?;
    Some(format!("it leaves brackets unbalanced, first going wrong at line {line} (they were balanced before)"))
}

/// The index just past a literal that starts at `i` and could hold a quote or a bracket the scan below
/// would take for code: a Rust char or raw string, a JavaScript regex, a string on one line. `Err` is a
/// quote that opens nothing (a lifetime, the apostrophe in JSX text, a C++ digit separator).
///
/// shortcut: a regex is told from a division by what comes before it; use a real lexer if that ever misfires.
fn literal_end(src: &[char], i: usize, ext: &str) -> Result<Option<usize>, ()> {
    let js = matches!(ext, "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs");
    let on_this_line = |close: char| {
        let (mut j, mut in_class) = (i + 1, false);
        while j < src.len() && src[j] != '\n' {
            match src[j] {
                '\\' => j += 1,
                '[' if close == '/' => in_class = true,
                ']' if close == '/' => in_class = false,
                c if c == close && !in_class => return Some(j + 1),
                _ => {}
            }
            j += 1;
        }
        None
    };
    match src[i] {
        '\'' if ext == "rs" => match (src.get(i + 1), src.get(i + 2)) {
            (Some('\\'), _) => on_this_line('\'').map(Some).ok_or(()),
            (Some(_), Some('\'')) => Ok(Some(i + 3)),
            _ => Err(()),
        },
        '\'' => on_this_line('\'').map(Some).ok_or(()),
        '"' if js => on_this_line('"').map(Some).ok_or(()),
        'r' if ext == "rs" && !(i > 0 && (src[i - 1].is_alphanumeric() || src[i - 1] == '_') && src[i - 1] != 'b') => {
            let hashes = src[i + 1..].iter().take_while(|c| **c == '#').count();
            let open = i + 1 + hashes;
            if src.get(open) != Some(&'"') {
                return Ok(None);
            }
            let close = |j: &usize| src[*j] == '"' && src[j + 1..].iter().take(hashes).filter(|c| **c == '#').count() == hashes;
            Ok((open + 1..src.len()).find(close).map(|j| j + 1 + hashes))
        }
        '/' if js && !matches!(src.get(i + 1), Some('/' | '*')) => {
            let before = src[..i].iter().rev().find(|c| **c != ' ');
            let starts = before.is_none_or(|c| "(,=:[!&|?{;\n".contains(*c)) || src[..i].ends_with(&['r', 'e', 't', 'u', 'r', 'n', ' ']);
            Ok(starts.then(|| on_this_line('/')).flatten())
        }
        _ => Ok(None),
    }
}

/// The 1-based line where `()`, `[]` and `{}` stop pairing up outside strings
/// and comments — a stray closer, or the innermost opener never closed — or
/// `None` when they all pair.
fn unbalanced_at(src: &str, ext: &str) -> Option<usize> {
    #[derive(PartialEq)]
    enum Mode {
        Code,
        LineComment,
        BlockComment,
        Str(char),
    }
    let mut mode = Mode::Code;
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut escaped = false;
    let bytes: Vec<char> = src.chars().collect();
    let mut i = 0;
    let (mut line, mut opened_at) = (1usize, 1usize);
    while i < bytes.len() {
        let c = bytes[i];
        let next = bytes.get(i + 1).copied();
        if c == '\n' {
            line += 1;
        }
        if mode == Mode::Code {
            match literal_end(&bytes, i, ext) {
                Ok(Some(end)) => {
                    line += bytes[i..end.min(bytes.len())].iter().filter(|c| **c == '\n').count();
                    i = end;
                    continue;
                }
                Err(()) => {
                    i += 1;
                    continue;
                }
                Ok(None) => {}
            }
        }
        match mode {
            Mode::LineComment => {
                if c == '\n' {
                    mode = Mode::Code;
                }
            }
            Mode::BlockComment => {
                if c == '*' && next == Some('/') {
                    mode = Mode::Code;
                    i += 1;
                }
            }
            Mode::Str(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    mode = Mode::Code;
                }
            }
            Mode::Code => match c {
                // `https://` in a stylesheet or in JSX text is no comment.
                '/' if next == Some('/') && i > 0 && bytes[i - 1] == ':' => i += 1,
                '/' if next == Some('/') => {
                    mode = Mode::LineComment;
                    i += 1;
                }
                '/' if next == Some('*') => {
                    mode = Mode::BlockComment;
                    opened_at = line;
                    i += 1;
                }
                '"' | '`' => {
                    mode = Mode::Str(c);
                    opened_at = line;
                }
                '(' | '[' | '{' => stack.push((c, line)),
                ')' | ']' | '}' => {
                    let want = match c {
                        ')' => '(',
                        ']' => '[',
                        _ => '{',
                    };
                    match stack.pop() {
                        Some((open, _)) if open == want => {}
                        _ => return Some(line),
                    }
                }
                _ => {}
            },
        }
        i += 1;
    }
    // A file may legitimately end inside a line comment; ending inside a string
    // or a block comment means something is genuinely unclosed.
    if !matches!(mode, Mode::Code | Mode::LineComment) {
        return Some(opened_at);
    }
    stack.last().map(|(_, l)| *l)
}

/// The files an `edit` call changes, each with the call shaped for that file
/// alone. `edits[]` blocks may carry their own `path` (0.23.3); a block without
/// one belongs to the call's `path`. Shared with the approval preview and the
/// checkpoint capture, so all three agree on which files one call touches.
pub fn edit_groups(args: &Value) -> Vec<(String, Value)> {
    let top = args.get("path").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let Some(edits) = args.get("edits").and_then(Value::as_array).filter(|a| !a.is_empty()) else {
        return vec![(top, args.clone())];
    };
    let mut out: Vec<(String, Value)> = Vec::new();
    for e in edits {
        let path = e
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&top)
            .to_string();
        match out.iter_mut().find(|(p, _)| *p == path) {
            Some((_, call)) => call["edits"].as_array_mut().expect("built below").push(e.clone()),
            None => out.push((path.clone(), json!({ "path": path, "edits": [e] }))),
        }
    }
    out
}

/// Why an `edit` call names no file for some of its changes, or `None`. Checked
/// before approval: such a call cannot write anything, so asking the user about
/// its "unreadable path" only waits on a question (9 Dec bench).
pub fn edit_missing_path(args: &Value) -> Option<String> {
    edit_groups(args).iter().any(|(p, _)| p.is_empty()).then(|| {
        "`edit` needs the file's `path`: at the top level, or on every `edits[]` block that has \
         none. Nothing was written — send the call again with the path."
            .to_string()
    })
}

/// Lines a stale edit may come within of someone else's change and still be
/// applied on top of it.
const REBASE_MARGIN: usize = 3;

/// Whether what `base → current` changed lies within [`REBASE_MARGIN`] lines of
/// what `current → updated` changes. Both are measured on `current`'s lines; a
/// pure insertion counts as the line it lands on.
fn changes_overlap(base: &str, current: &str, updated: &str) -> bool {
    let ops = |a: &str, b: &str| -> Vec<similar::DiffOp> {
        similar::TextDiff::from_lines(a, b)
            .ops()
            .iter()
            .copied()
            .filter(|op| op.tag() != similar::DiffTag::Equal)
            .collect()
    };
    let span = |r: std::ops::Range<usize>| (r.start, r.end.max(r.start + 1));
    let mine: Vec<(usize, usize)> = ops(current, updated).into_iter().map(|op| span(op.old_range())).collect();
    ops(base, current).into_iter().map(|op| span(op.new_range())).any(|(ts, te)| {
        mine.iter().any(|&(ms, me)| ts < me + REBASE_MARGIN && ms < te + REBASE_MARGIN)
    })
}

/// One file of an edit, worked out in memory before anything is written.
struct Planned {
    display: String,
    path: PathBuf,
    original: Vec<u8>,
    bom: &'static [u8],
    current: String,
    resolved: ResolvedEdit,
    /// Someone else's change this edit was applied on top of, as a diff.
    rebased: Option<String>,
}

/// `edit` — one file or several as one change (0.23.3). Every file is locked,
/// version-checked, resolved and syntax-checked in memory first; only then is
/// anything written, and a write that fails part way puts back the files
/// already written. So a refusal anywhere leaves every file as it was.
pub async fn edit_file(
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
    chat_id: &str,
) -> AppResult<String> {
    let groups = edit_groups(args);
    let multi = groups.len() > 1;
    let label = |display: &str, why: String| if multi { format!("files[{display}].{why}") } else { why };

    let mut files: Vec<(String, PathBuf, Value)> = Vec::with_capacity(groups.len());
    for (display, call) in groups {
        let p = match checked_path(&display, zone_config, project_dir) {
            Ok(p) => p,
            Err(e) => return Ok(e),
        };
        if files.iter().any(|(_, q, _)| *q == p || same_place(q, &p)) {
            return Ok(json!({ "error": format!(
                "{display} names a file another block already names under a different spelling. \
                 Write each file's path the same way in every block. Nothing was written."
            ) }).to_string());
        }
        files.push((display, p, call));
    }
    let paths: Vec<PathBuf> = files.iter().map(|f| f.1.clone()).collect();
    let _lease = lease(&paths).await;

    let mut plans: Vec<Planned> = Vec::with_capacity(files.len());
    for (display, p, call) in files {
        let original = match read_whole_async(&p).await {
            Ok(b) => b,
            Err(e) => {
                let why = label(&display, format!("failed to read file: {e}. Nothing was written."));
                return Ok(json!({ "error": why }).to_string());
            }
        };
        let fresh = match check_seen(chat_id, &p, Some(&original)) {
            Ok(f) => f,
            Err(e) => return Ok(e),
        };
        // The text is edited without its BOM and written back with it; a file that
        // is not UTF-8 is refused, because writing it back as UTF-8 would replace
        // every byte that isn't (an accent in a Latin-1 file) all through the file.
        const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
        let bom = if original.starts_with(BOM) { BOM } else { &[] };
        let Ok(current) = std::str::from_utf8(&original[bom.len()..]).map(str::to_string) else {
            return Ok(json!({ "error": label(&display, format!(
                "{} is not UTF-8 text, so `edit` would rewrite the bytes it cannot read all through the file. \
                 Nothing was written; convert it to UTF-8 first (e.g. with iconv in a shell) if it should be edited.",
                p.to_string_lossy()
            )) }).to_string());
        };

        let resolved = resolve_edit_args(&current, &call);
        let rebased = match fresh {
            Fresh::Same => None,
            Fresh::Changed(None) => {
                let (anchor, _) = edit_pair(call.get("edits").and_then(|e| e.get(0)).unwrap_or(&call));
                return Ok(stale_refusal(&p, closest_region(&current, anchor)));
            }
            Fresh::Changed(Some(base)) => {
                let base_text = text_of(&base);
                match &resolved {
                    Ok(r) if !changes_overlap(&base_text, &current, &r.updated) => {
                        Some(crate::diffs::unified(&base_text, &current))
                    }
                    // A block that matches neither version is the model's own
                    // mistake, reported as such below — not someone else's change.
                    Err(_) if resolve_edit_args(&base_text, &call).is_err() => None,
                    _ => {
                        remember(chat_id, &p, &original);
                        let why = format!(
                            "that change touches lines within {REBASE_MARGIN} of yours, so yours was not applied. \
                             Nothing was written."
                        );
                        return Ok(conflict_refusal(&p, &base, &original, chat_id, &why));
                    }
                }
            }
        };
        let resolved = match resolved {
            Ok(r) => r,
            Err(why) => return Ok(json!({ "error": label(&display, why) }).to_string()),
        };
        if let Some(why) = syntax_regression(&p, &current, &resolved.updated) {
            return Ok(syntax_refusal(&p, &label(&display, why)));
        }
        plans.push(Planned { display, path: p, original, bom, current, resolved, rebased });
    }

    for (i, plan) in plans.iter().enumerate() {
        let bytes = [plan.bom, plan.resolved.updated.as_bytes()].concat();
        if let Err(e) = crate::util::atomic::write_async(plan.path.clone(), bytes).await {
            let mut restored = true;
            for done in &plans[..i] {
                restored &= crate::util::atomic::write_async(done.path.clone(), done.original.clone()).await.is_ok();
            }
            return Ok(json!({
                "error": label(&plan.display, format!(
                    "could not be written ({e}). {}",
                    if i == 0 { "Nothing was written." } else if restored { "The files written before it were put back." }
                    else { "Some files written before it could not be put back — check them." }
                )),
                "restored": restored,
            })
            .to_string());
        }
    }

    let mut out_files = Vec::with_capacity(plans.len());
    let mut matched = EditMatch::Exact;
    let mut replacements = 0;
    for plan in &plans {
        if plan.resolved.matched != EditMatch::Exact {
            matched = plan.resolved.matched;
        }
        replacements += plan.resolved.occurrences;
        let mut f = json!({
            "path": plan.path.to_string_lossy(),
            // What landed, with the file's real line numbers: the model checks
            // its edit against it, and the tool card draws it.
            "diff": crate::diffs::unified(&plan.current, &plan.resolved.updated),
        });
        if let Some(theirs) = &plan.rebased {
            f["rebased"] = json!(true);
            f["their_change"] = json!(theirs);
            f["changed_by_chat"] = json!(last_writer(&plan.path, chat_id));
        }
        note_written(chat_id, &plan.path, &[plan.bom, plan.resolved.updated.as_bytes()].concat());
        out_files.push(f);
    }
    let mut out = json!({ "ok": true, "matched": matched.as_str(), "replacements": replacements });
    if multi {
        if out_files.iter().any(|f| f.get("rebased").is_some()) {
            out["rebased"] = json!(true);
        }
        out["path"] = out_files[0]["path"].clone();
        out["files"] = json!(out_files);
    } else if let Value::Object(f) = out_files.remove(0) {
        out.as_object_mut().expect("object").extend(f);
    }
    if out.get("rebased").is_some() {
        out["note"] = json!(
            "The file had changed since you read it. Your edit touched different lines, so it was \
             applied on top of that change — `their_change` shows it. Check yours still fits with it."
        );
    }
    Ok(out.to_string())
}

#[cfg(test)]
mod edit_form_tests {
    use super::*;

    #[test]
    fn the_flat_form_has_no_edits_array_and_auto_means_haiku() {
        let mut edit = definitions(None, false).into_iter().find(|t| t.function.name == "edit").unwrap();
        flatten_edit(&mut edit);
        let f = &edit.function;
        assert!(f.parameters["properties"].get("edits").is_none());
        assert_eq!(f.parameters["required"], json!(["path", "old_text", "new_text"]));
        assert!(!f.description.contains("`edits`") && f.description.contains("One change per call"), "{}", f.description);
        assert!(f.description.ends_with("The result is the diff that landed."));

        assert!(!edit_is_flat("{}", "haiku"), "multi stays the default");
        assert!(!edit_is_flat(r#"{"edit_form": "multi"}"#, "haiku"));
        assert!(edit_is_flat(r#"{"edit_form": "flat"}"#, "sonnet"));
        assert!(edit_is_flat(r#"{"edit_form": "auto"}"#, "claude-haiku-4-5"));
        assert!(!edit_is_flat(r#"{"edit_form": "auto"}"#, "sonnet"));

        for small in [
            "gpt-4o-mini",
            "openai/gpt-5-mini",
            "gpt-5-nano",
            "o4-mini",
            "gemini-2.5-flash-lite",
            "grok-3-mini",
            "mistral-small-latest",
            "ministral-8b",
            "qwen3:8b",
            "qwen2.5-coder:7b",
            "llama3.2:3b",
            "gemma3:12b",
            "deepseek-r1:14b",
            "phi-4-mini-3.8b",
        ] {
            assert!(edit_is_flat(r#"{"edit_form": "auto"}"#, small), "{small} should use flat edit");
        }
        for large in [
            "claude-sonnet-4-6",
            "claude-opus-4-6",
            "gpt-4o",
            "gpt-5",
            "o3",
            "gemini-2.5-pro",
            "gemini-2.5-flash",
            "deepseek-chat",
            "deepseek-reasoner",
            "qwen3-32b",
            "qwen3-30b-a3b",
            "qwen3-235b-a22b",
            "llama-3.3-70b",
            "gemma-3-27b-it",
            "mistral-large-latest",
            "grok-4",
        ] {
            assert!(!edit_is_flat(r#"{"edit_form": "auto"}"#, large), "{large} should keep multi edit");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The chat every test acts as.
    const CHAT: &str = "test-chat";

    /// A scratch directory that is also the only allowed root, so the tests
    /// exercise the same scoping the tools enforce in the app.
    struct Sandbox {
        root: PathBuf,
    }

    impl Sandbox {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "mz_fs_test_{tag}_{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&root).unwrap();
            Self { root }
        }

        fn zone_config(&self) -> Value {
            json!({ "file_system": { "allowed_roots": [self.root.to_string_lossy()] } })
        }

        /// Writes the fixture *and* records it as read by the test chat, so a
        /// test about editing is not also a test about read-before-edit.
        fn write(&self, rel: &str, content: &str) {
            let p = self.root.join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&p, content).unwrap();
            note_seen(CHAT, &p);
        }

        fn dir(&self) -> Option<&str> {
            self.root.to_str()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[tokio::test]
    async fn present_file_says_where_to_show_it() {
        let sb = Sandbox::new("present");
        sb.write("r.html", "<p>hi</p>");
        let dir = sb.dir().unwrap().to_string();
        for (asked, shown) in [(Some("window"), "window"), (Some("beside"), "beside"), (Some("popup"), "tab"), (None, "tab")] {
            let mut args = json!({ "path": format!("{dir}/r.html") });
            if let Some(a) = asked {
                args["show"] = json!(a);
            }
            let out: Value = serde_json::from_str(&present_file(&args, Some(&dir)).await.unwrap()).unwrap();
            assert_eq!(out["show"], shown, "asked for {asked:?}");
        }
    }

    // ─── Windowed reads (0.14.1) ─────────────────────────────────────────────

    fn numbered(n: usize) -> String {
        (1..=n).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_short_file_comes_back_whole_and_untruncated() {
        let w = window_lines("a\nb\nc\n", None, None);
        assert_eq!(w.text, "a\nb\nc");
        assert_eq!((w.total, w.from, w.to), (3, 1, 3));
        assert!(!w.truncated);
        assert!(window_note(&w, "f.txt").is_none());
    }

    /// The point of the default: a long file must not be able to end a turn by
    /// arriving whole, and the model has to be told that it did not.
    #[test]
    fn a_long_file_stops_at_the_default_and_says_where_to_continue() {
        let w = window_lines(&numbered(3000), None, None);
        assert_eq!((w.total, w.from, w.to), (3000, 1, DEFAULT_LINE_LIMIT));
        assert!(w.truncated);
        let note = window_note(&w, "big.rs").unwrap();
        assert!(note.contains("1-1200 of 3000"), "{note}");
        assert!(note.contains("offset 1201"), "the note has to name the next call: {note}");
    }

    #[test]
    fn an_offset_reads_from_that_line_and_the_last_window_is_not_truncated() {
        let w = window_lines(&numbered(10), Some(8), Some(5));
        assert_eq!(w.text, "line 8\nline 9\nline 10");
        assert_eq!((w.from, w.to), (8, 10));
        // Something *was* skipped before the window, so this still reports as a
        // partial view — the model must not answer as if it read the file.
        assert!(w.truncated);
        let note = window_note(&w, "f.rs").unwrap();
        assert!(note.contains("8-10 of 10"), "{note}");
        assert!(!note.contains("offset 11"), "there is nothing after the end: {note}");
    }

    /// Models write `offset: 0` and `offset: 1` interchangeably for "the start".
    #[test]
    fn offset_zero_and_one_both_mean_the_beginning() {
        assert_eq!(window_lines("a\nb\n", Some(0), None), window_lines("a\nb\n", Some(1), None));
    }

    #[test]
    fn an_offset_past_the_end_returns_nothing_and_says_how_long_the_file_is() {
        let w = window_lines(&numbered(10), Some(50), None);
        assert!(w.text.is_empty());
        let note = window_note(&w, "f.rs").unwrap();
        assert!(note.contains("line 50") || note.contains("starts at line 50"), "{note}");
        assert!(note.contains("10 line"), "{note}");
    }

    #[test]
    fn a_limit_beyond_the_maximum_is_clamped() {
        let w = window_lines(&numbered(9000), Some(1), Some(100_000));
        assert_eq!(w.to, MAX_LINE_LIMIT);
    }

    /// A minified bundle is one line of megabytes; honouring the window would
    /// blow the context anyway.
    #[test]
    fn a_very_long_line_is_clipped_and_the_note_warns_it_cannot_be_an_anchor() {
        let long = "x".repeat(MAX_LINE_CHARS + 500);
        let w = window_lines(&format!("short\n{long}\n"), None, None);
        assert_eq!(w.clipped_lines, 1);
        assert!(w.text.contains("[line clipped]"));
        let note = window_note(&w, "bundle.js").unwrap();
        assert!(note.contains("clipped"), "{note}");
    }

    /// Clipping by chars, not bytes — a byte cut lands mid-codepoint and the
    /// model quotes back mojibake as an edit anchor.
    #[test]
    fn clipping_a_multibyte_line_does_not_split_a_character() {
        let line = "é".repeat(MAX_LINE_CHARS + 10);
        let w = window_lines(&line, None, None);
        assert!(w.text.starts_with(&"é".repeat(10)));
        assert_eq!(w.text.chars().filter(|c| *c == 'é').count(), MAX_LINE_CHARS);
    }

    #[test]
    fn a_read_reports_the_window_it_returned() {
        let v = text_read_result(
            "big.txt",
            &numbered(2000),
            &json!({ "offset": 500, "limit": 10 }),
            false,
        );
        assert_eq!(v["lines"]["total"], 2000);
        assert_eq!(v["lines"]["from"], 500);
        assert_eq!(v["lines"]["to"], 509);
        assert_eq!(v["truncated"], true);
        assert!(v["content"].as_str().unwrap().starts_with("line 500"));
    }

    /// A whole file keeps the shape it has always had — no `truncated`, no note,
    /// nothing for a model to react to that was not there before.
    #[test]
    fn a_whole_file_gains_no_truncation_fields() {
        let v = text_read_result("small.txt", "a\nb\n", &json!({}), false);
        assert_eq!(v["content"], "a\nb");
        assert_eq!(v["lines"]["total"], 2);
        assert!(v.get("truncated").is_none());
        assert!(v.get("note").is_none());
    }

    /// The option numbers lines by their place in the file, window or not.
    #[test]
    fn numbered_reads_count_from_the_window() {
        let v = text_read_result("f.txt", "a\nb\nc\n", &json!({ "offset": 2 }), true);
        assert_eq!(v["content"], "     2\tb\n     3\tc");
    }

    #[test]
    fn a_zone_overrides_the_app_default_for_line_numbers() {
        assert!(!line_numbers_on("{}", false));
        assert!(line_numbers_on("{}", true));
        assert!(line_numbers_on(r#"{"file_system":{"line_numbers":true}}"#, false));
        assert!(!line_numbers_on(r#"{"file_system":{"line_numbers":false}}"#, true));
    }

    /// Models send `"offset": "500"` as often as the number.
    #[test]
    fn a_numeric_argument_sent_as_a_string_is_accepted() {
        let v = text_read_result(
            "big.txt",
            &numbered(2000),
            &json!({ "offset": "500", "limit": "10" }),
            false,
        );
        assert_eq!(v["lines"]["from"], 500);
        assert_eq!(v["lines"]["to"], 509);
    }

    // ─── Editing ─────────────────────────────────────────────────────────────

    /// The regression this whole change exists for: two occurrences used to
    /// mean the first one was edited and the call reported success.
    #[test]
    fn an_ambiguous_anchor_is_refused_rather_than_guessed() {
        let src = "a = 1;\nb = 2;\na = 1;\n";
        let err = resolve_edit(src, "a = 1;", "a = 9;", false).unwrap_err();
        assert!(err.contains("2 times"), "{err}");
        assert!(err.contains("replace_all"), "the refusal has to say what to do instead: {err}");
    }

    #[test]
    fn replace_all_takes_every_occurrence_when_asked() {
        let src = "a = 1;\nb = 2;\na = 1;\n";
        let r = resolve_edit(src, "a = 1;", "a = 9;", true).unwrap();
        assert_eq!(r.updated, "a = 9;\nb = 2;\na = 9;\n");
        assert_eq!(r.occurrences, 2);
    }

    #[test]
    fn a_unique_anchor_edits_exactly_once() {
        let src = "one\ntwo\nthree\n";
        let r = resolve_edit(src, "two", "TWO", false).unwrap();
        assert_eq!(r.updated, "one\nTWO\nthree\n");
        assert_eq!(r.matched, EditMatch::Exact);
    }

    /// An empty anchor used to pass `contains` and insert at offset zero.
    #[test]
    fn an_empty_anchor_is_refused() {
        let err = resolve_edit("anything", "", "x", false).unwrap_err();
        assert!(err.contains("empty"), "{err}");
    }

    #[test]
    fn an_edit_that_changes_nothing_is_refused() {
        let err = resolve_edit("hello", "hello", "hello", false).unwrap_err();
        assert!(err.contains("identical"), "{err}");
    }

    /// Trailing whitespace and a dropped indent level are the two differences a
    /// model reproduces least reliably and which mean nothing.
    #[test]
    fn trailing_whitespace_does_not_cost_a_turn() {
        let src = "fn main() {\n    let x = 1;\n}\n";
        // The model reproduced the line with a trailing space it never had.
        let r = resolve_edit(src, "    let x = 1; ", "    let x = 2;", false).unwrap();
        assert_eq!(r.matched, EditMatch::Tolerant);
        assert_eq!(r.updated, "fn main() {\n    let x = 2;\n}\n");
    }

    #[test]
    fn a_dropped_indent_is_matched_and_the_replacement_re_indented() {
        let src = "def go():\n    a = 1\n    b = 2\n";
        // Quoted without the leading indentation, which the newline between the
        // two lines carries — so it is not a substring at all.
        let r = resolve_edit(src, "a = 1\nb = 2", "a = 1\nb = 3", false).unwrap();
        assert_eq!(r.matched, EditMatch::Tolerant);
        assert_eq!(r.updated, "def go():\n    a = 1\n    b = 3\n");
    }

    #[test]
    fn a_tolerant_match_spanning_lines_keeps_the_surrounding_text() {
        let src = "head\n  alpha  \n  beta\ntail\n";
        let r = resolve_edit(src, "alpha\nbeta", "gamma", false).unwrap();
        assert_eq!(r.updated, "head\n  gamma\ntail\n");
    }

    #[test]
    fn an_anchor_that_is_tolerantly_ambiguous_is_still_refused() {
        let src = "  x = 1\n  y = 2\nmiddle\n    x = 1\n    y = 2\n";
        // Not an exact substring either way — the indentation sits between the
        // lines — and tolerantly it fits in two places.
        let err = resolve_edit(src, "x = 1\ny = 2", "x = 9\ny = 9", false).unwrap_err();
        assert!(err.contains("2 places"), "{err}");
    }

    #[test]
    fn a_missing_anchor_says_the_file_may_have_moved_on() {
        let err = resolve_edit("one\ntwo\n", "seventeen", "x", false).unwrap_err();
        assert!(err.contains("Read the file again"), "{err}");
    }

    // ─── The syntax guard ────────────────────────────────────────────────────

    #[test]
    fn breaking_json_is_caught() {
        let before = r#"{ "a": 1 }"#;
        let after = r#"{ "a": 1 "#;
        let why = syntax_regression(Path::new("f.json"), before, after).unwrap();
        assert!(why.contains("JSON"), "{why}");
    }

    #[test]
    fn a_dropped_brace_is_caught() {
        let before = "fn a() {\n    b();\n}\n";
        let after = "fn a() {\n    b();\n";
        assert!(syntax_regression(Path::new("f.rs"), before, after).is_some());
    }

    /// The guard only fires on a *regression*. A file that was already broken
    /// is not this edit's fault, and blaming it would revert a repair.
    #[test]
    fn an_already_broken_file_is_not_blamed_on_the_edit() {
        let before = "fn a() {\n    b();\n";
        let after = "fn a() {\n    c();\n";
        assert!(syntax_regression(Path::new("f.rs"), before, after).is_none());
        // ...and the edit that repairs it is allowed through.
        let repaired = "fn a() {\n    b();\n}\n";
        assert!(syntax_regression(Path::new("f.rs"), before, repaired).is_none());
    }

    fn balanced(src: &str, ext: &str) -> bool {
        unbalanced_at(src, ext).is_none()
    }

    /// Brackets inside strings and comments are text, not structure — counting
    /// them is the classic way a checker like this produces false positives.
    #[test]
    fn brackets_in_strings_and_comments_are_not_structure() {
        assert!(balanced(r#"let s = "a { b (";  // and } here"#, "ts"));
        assert!(balanced("/* } } } */ fn a() {}", "ts"));
        assert!(balanced(r#"let s = "\" { ";"#, "ts"));
        assert!(!balanced("fn a() { let s = \"ok\";", "ts"));
    }

    /// Rust lifetimes and char literals both sit behind a single quote, so a
    /// quote is not a string delimiter there.
    #[test]
    fn rust_lifetimes_do_not_open_a_string() {
        assert!(balanced("fn a<'x>(v: &'x [u8]) -> Option<&'x u8> { v.first() }", "rs"));
    }

    #[test]
    fn an_unknown_extension_is_left_alone() {
        assert!(syntax_regression(Path::new("notes.txt"), "{{{", "{").is_none());
    }

    /// Refused before the write: the bytes on disk never change, so there is
    /// nothing to revert — and the refusal says where the brackets go wrong.
    #[tokio::test]
    async fn a_syntax_breaking_edit_is_refused_before_it_lands() {
        let sb = Sandbox::new("syntax");
        sb.write("m.rs", "fn a() {\n    b();\n}\n");
        let before = std::fs::metadata(sb.root.join("m.rs")).unwrap().modified().unwrap();

        let out = edit_file(
            &json!({ "path": "m.rs", "old_text": "}\n", "new_text": "" }),
            &sb.zone_config(),
            sb.dir(),
            CHAT,
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();

        assert_eq!(v["error_kind"], "syntax", "{v}");
        assert!(v["error"].as_str().unwrap().contains("line 1"), "{v}");
        assert_eq!(std::fs::read_to_string(sb.root.join("m.rs")).unwrap(), "fn a() {\n    b();\n}\n");
        assert_eq!(std::fs::metadata(sb.root.join("m.rs")).unwrap().modified().unwrap(), before, "never written");

        // An overwriting write is held to the same rule; a new file is not.
        let out = create_file(&json!({ "path": "m.rs", "content": "fn a() {\n" }), &sb.zone_config(), sb.dir(), CHAT).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["error_kind"], "syntax");
        let out = create_file(&json!({ "path": "n.rs", "content": "fn a() {\n" }), &sb.zone_config(), sb.dir(), CHAT).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["ok"], true);
    }

    #[tokio::test]
    async fn edit_file_reports_how_it_matched() {
        let sb = Sandbox::new("matched");
        sb.write("t.txt", "alpha\n  beta\ngamma\n");

        let out = edit_file(
            &json!({ "path": "t.txt", "old_text": "beta  ", "new_text": "delta" }),
            &sb.zone_config(),
            sb.dir(),
            CHAT,
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();

        assert_eq!(v["ok"], true);
        assert_eq!(v["matched"], "whitespace-tolerant");
        assert_eq!(std::fs::read_to_string(sb.root.join("t.txt")).unwrap(), "alpha\n  delta\ngamma\n");
    }

    /// The page note is the only thing telling the model it is looking at part
    /// of a document, so it has to read as a sentence for every shape of
    /// selection — one page, a run, and a scattered set.
    #[test]
    fn page_selections_read_as_prose() {
        assert_eq!(describe_pages(&[1]), "page 1");
        assert_eq!(describe_pages(&[1, 2, 3, 4]), "pages 1-4");
        assert_eq!(describe_pages(&[1, 2, 3, 7]), "pages 1-3, 7");
        assert_eq!(describe_pages(&[2, 9]), "pages 2, 9");
    }

    #[tokio::test]
    async fn move_file_renames_within_the_root() {
        let sb = Sandbox::new("move");
        sb.write("notes.txt", "hello");

        let out = move_file(
            &json!({ "from": "notes.txt", "to": "renamed.txt" }),
            &sb.zone_config(),
            sb.dir(),
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();

        assert_eq!(v["ok"], true);
        assert!(!sb.root.join("notes.txt").exists());
        assert_eq!(
            std::fs::read_to_string(sb.root.join("renamed.txt")).unwrap(),
            "hello"
        );
    }

    /// With overwrite, a file replaces a file by rename alone; a folder over a
    /// file still clears the file first, since rename can't do that.
    #[tokio::test]
    async fn move_file_overwrites_a_file_or_with_a_folder() {
        let sb = Sandbox::new("move_overwrite");
        sb.write("a.txt", "new");
        sb.write("b.txt", "old");
        sb.write("d/inner.txt", "in");
        sb.write("c.txt", "a file in the way");
        for (from, to) in [("a.txt", "b.txt"), ("d", "c.txt")] {
            let out = move_file(&json!({ "from": from, "to": to, "overwrite": true }), &sb.zone_config(), sb.dir()).await.unwrap();
            assert!(out.contains("\"ok\":true"), "{from} -> {to}: {out}");
        }
        assert_eq!(std::fs::read_to_string(sb.root.join("b.txt")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(sb.root.join("c.txt/inner.txt")).unwrap(), "in");
        assert!(!sb.root.join("a.txt").exists() && !sb.root.join("d").exists());
    }

    /// The destination was deleted before the move was known to work: a folder moved onto itself, or over the folder that
    /// holds it, was gone, and so was what a failed move was to replace.
    #[tokio::test]
    async fn move_file_with_overwrite_loses_nothing_when_it_cannot_move() {
        let sb = Sandbox::new("mv_keep");
        sb.write("a/b/keep.txt", "only copy");
        sb.write("a/other.txt", "also");
        for (from, to) in [("a", "a"), ("a/b", "a"), ("a", "a/b")] {
            move_file(&json!({ "from": from, "to": to, "overwrite": true }), &sb.zone_config(), sb.dir()).await.unwrap();
            assert_eq!(std::fs::read_to_string(sb.root.join("a/b/keep.txt")).unwrap(), "only copy", "{from} -> {to}");
            assert_eq!(std::fs::read_to_string(sb.root.join("a/other.txt")).unwrap(), "also", "{from} -> {to}");
        }
        assert_eq!(std::fs::read_dir(sb.dir().unwrap()).unwrap().count(), 1, "nothing left beside it");
    }

    /// A folder is never replaced by a move, whatever goes there, also an empty one.
    #[tokio::test]
    async fn move_file_never_replaces_a_folder() {
        let sb = Sandbox::new("mv_folder");
        sb.write("a.txt", "a");
        sb.write("new/n.txt", "new");
        sb.write("old/o.txt", "old");
        std::fs::create_dir(sb.root.join("empty")).unwrap();
        for (from, to) in [("a.txt", "old"), ("new", "old"), ("new", "empty")] {
            let out = move_file(&json!({ "from": from, "to": to, "overwrite": true }), &sb.zone_config(), sb.dir()).await.unwrap();
            assert!(out.contains("is a folder"), "{from} -> {to}: {out}");
        }
        assert_eq!(std::fs::read_to_string(sb.root.join("old/o.txt")).unwrap(), "old");
        assert!(sb.root.join("a.txt").exists() && sb.root.join("new/n.txt").exists() && sb.root.join("empty").is_dir());
        // Into it is a move like any other.
        let out = move_file(&json!({ "from": "new", "to": "old/new" }), &sb.zone_config(), sb.dir()).await.unwrap();
        assert!(out.contains("\"ok\":true") && sb.root.join("old/new/n.txt").exists(), "{out}");
    }

    /// A project's git history goes with its folder, or with one above it: neither is deleted or moved.
    #[tokio::test]
    async fn a_folder_with_git_history_is_neither_deleted_nor_moved() {
        let sb = Sandbox::new("git_kept");
        sb.write("code/app/.git/HEAD", "ref: refs/heads/main");
        sb.write("code/app/src/main.rs", "fn main() {}");
        sb.write("bare.git/HEAD", "ref: refs/heads/main");
        for d in ["objects", "refs"] {
            std::fs::create_dir(sb.root.join("bare.git").join(d)).unwrap();
        }
        for path in ["code/app/.git", "code/app", "code", "bare.git", "bare.git/objects"] {
            let (gone, moved) = (json!({ "path": path, "recursive": true }), json!({ "from": path, "to": "elsewhere" }));
            for out in [delete_file(&gone, &sb.zone_config(), sb.dir()).await.unwrap(), move_file(&moved, &sb.zone_config(), sb.dir()).await.unwrap()] {
                assert!(out.contains("git history"), "{path}: {out}");
            }
            // The user is not asked first.
            assert!(never("delete_file", &gone, &sb.zone_config(), sb.dir()).await.is_some() && never("move_file", &moved, &sb.zone_config(), sb.dir()).await.is_some());
        }
        assert!(sb.root.join("code/app/.git/HEAD").exists() && sb.root.join("bare.git/HEAD").exists());
        // What is in the project, and a linked copy whose history is elsewhere, may go.
        sb.write("copy/.git", "gitdir: /somewhere/.git/worktrees/copy");
        for path in ["code/app/src", "copy"] {
            let out = delete_file(&json!({ "path": path, "recursive": true }), &sb.zone_config(), sb.dir()).await.unwrap();
            assert!(out.contains("\"ok\":true"), "{path}: {out}");
        }
        sb.write("a.txt", "a");
        assert!(never("delete_file", &json!({ "path": "a.txt" }), &sb.zone_config(), sb.dir()).await.is_none());
        assert!(never("move_file", &json!({ "from": "a.txt", "to": "b.txt" }), &sb.zone_config(), sb.dir()).await.is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn move_file_puts_the_destination_back_when_the_move_fails() {
        use std::os::unix::fs::PermissionsExt;
        let sb = Sandbox::new("mv_back");
        sb.write("shut/new/n.txt", "new");
        sb.write("old", "old");
        let shut = sb.root.join("shut");
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o555)).unwrap(); // nothing can be moved out of it
        let out = move_file(&json!({ "from": "shut/new", "to": "old", "overwrite": true }), &sb.zone_config(), sb.dir()).await.unwrap();
        std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(out.contains("error"), "{out}");
        assert_eq!(std::fs::read_to_string(sb.root.join("old")).unwrap(), "old");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn move_file_refuses_a_folder_over_a_link_to_itself() {
        let sb = Sandbox::new("mv_link");
        sb.write("real/n.txt", "n");
        std::os::unix::fs::symlink(sb.root.join("real"), sb.root.join("link")).unwrap();
        let out = move_file(&json!({ "from": "real", "to": "link", "overwrite": true }), &sb.zone_config(), sb.dir()).await.unwrap();
        assert!(out.contains("a link to that folder"), "{out}");
        assert!(sb.root.join("real/n.txt").exists() && sb.root.join("link").is_symlink());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_to_a_folder_is_only_ever_removed_or_moved_as_a_link() {
        let sb = Sandbox::new("link_slash");
        sb.write("real/n.txt", "n");
        let link = sb.root.join("link");
        for written in ["link", "link/", "link//", "link/.", "./link/./"] {
            for tool in ["delete_file", "move_file"] {
                std::os::unix::fs::symlink(sb.root.join("real"), &link).unwrap();
                let out = if tool == "delete_file" {
                    delete_file(&json!({ "path": written, "recursive": true }), &sb.zone_config(), sb.dir()).await.unwrap()
                } else {
                    move_file(&json!({ "from": written, "to": "moved" }), &sb.zone_config(), sb.dir()).await.unwrap()
                };
                assert!(sb.root.join("real/n.txt").is_file(), "{tool} {written}: what the link points to stays ({out})");
                assert!(out.contains("\"ok\":true") && !link.is_symlink(), "{tool} {written}: the link goes ({out})");
                if tool == "move_file" {
                    assert!(sb.root.join("moved").is_symlink(), "{written}: moved as a link ({out})");
                    std::fs::remove_file(sb.root.join("moved")).unwrap();
                }
            }
        }
    }

    /// A link whose target is missing (a drive that isn't connected) is still somebody's link.
    #[cfg(unix)]
    #[tokio::test]
    async fn move_file_does_not_replace_a_broken_link_unasked() {
        let sb = Sandbox::new("mv_dangling");
        sb.write("a.txt", "new");
        sb.write("d/n.txt", "n");
        let link = sb.root.join("link");
        std::os::unix::fs::symlink(sb.root.join("not-there"), &link).unwrap();
        let out = move_file(&json!({ "from": "a.txt", "to": "link" }), &sb.zone_config(), sb.dir()).await.unwrap();
        assert!(out.contains("already exists") && link.is_symlink() && sb.root.join("a.txt").exists(), "{out}");
        for from in ["a.txt", "d"] {
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(sb.root.join("not-there"), &link).unwrap();
            let out = move_file(&json!({ "from": from, "to": "link", "overwrite": true }), &sb.zone_config(), sb.dir()).await.unwrap();
            assert!(out.contains("\"ok\":true") && !link.is_symlink(), "{from}: {out}");
        }
    }

    #[tokio::test]
    async fn move_file_refuses_an_existing_destination_without_overwrite() {
        let sb = Sandbox::new("move_clobber");
        sb.write("a.txt", "keep me");
        sb.write("b.txt", "original");

        let out = move_file(
            &json!({ "from": "a.txt", "to": "b.txt" }),
            &sb.zone_config(),
            sb.dir(),
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();

        assert!(v["error"].is_string(), "expected a refusal, got {v}");
        // Neither file was touched.
        assert_eq!(std::fs::read_to_string(sb.root.join("b.txt")).unwrap(), "original");
        assert!(sb.root.join("a.txt").exists());
    }

    #[tokio::test]
    async fn move_file_cannot_escape_the_allowed_roots() {
        let sb = Sandbox::new("escape");
        sb.write("secret.txt", "sensitive");

        let out = move_file(
            &json!({ "from": "secret.txt", "to": "../escaped.txt" }),
            &sb.zone_config(),
            sb.dir(),
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();

        assert!(v["error"].as_str().unwrap().contains("outside"));
        assert!(sb.root.join("secret.txt").exists());
    }

    #[tokio::test]
    async fn delete_file_needs_recursive_for_a_directory_and_never_removes_the_root() {
        let sb = Sandbox::new("delete");
        sb.write("sub/inner.txt", "x");

        // A directory without `recursive` is refused...
        let out = delete_file(&json!({ "path": "sub" }), &sb.zone_config(), sb.dir())
            .await
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(v["error"].as_str().unwrap().contains("recursive"));
        assert!(sb.root.join("sub").exists());

        // ...and the allowed root itself is refused even with it.
        let out = delete_file(
            &json!({ "path": ".", "recursive": true }),
            &sb.zone_config(),
            sb.dir(),
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(v["error"].as_str().unwrap().contains("refusing"));
        assert!(sb.root.exists());

        // With `recursive`, a real subdirectory goes.
        let out = delete_file(
            &json!({ "path": "sub", "recursive": true }),
            &sb.zone_config(),
            sb.dir(),
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["ok"], true);
        assert!(!sb.root.join("sub").exists());
    }

    #[tokio::test]
    async fn find_files_matches_globs_and_skips_noise_directories() {
        let sb = Sandbox::new("find");
        sb.write("src/main.rs", "fn main() {}");
        sb.write("src/lib.rs", "");
        sb.write("README.md", "");
        sb.write("node_modules/dep/index.rs", "should never be walked");

        let out = find_files(&json!({ "pattern": "**/*.rs" }), &sb.zone_config(), sb.dir())
            .await
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        let files: Vec<&str> = v["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();

        assert_eq!(files, vec!["src/lib.rs", "src/main.rs"]);
    }

    #[tokio::test]
    async fn search_file_text_reports_path_and_line_and_honours_the_glob() {
        let sb = Sandbox::new("grep");
        sb.write("src/a.rs", "let x = 1;\nlet needle = 2;\n");
        sb.write("src/b.ts", "const needle = 3;\n");

        // Unfiltered: both files hit.
        let out = search_file_text(&json!({ "query": "needle" }), &sb.zone_config(), sb.dir())
            .await
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["count"], 2);

        // Filtered to Rust: only a.rs, and the line number is 1-indexed.
        let out = search_file_text(
            &json!({ "query": "needle", "glob": "**/*.rs" }),
            &sb.zone_config(),
            sb.dir(),
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        let m = &v["matches"][0];
        assert_eq!(v["count"], 1);
        assert_eq!(m["file"], "src/a.rs");
        assert_eq!(m["line"], 2);
        assert_eq!(m["text"], "let needle = 2;");
    }

    #[tokio::test]
    async fn search_file_text_searches_one_file_given_as_the_path() {
        let sb = Sandbox::new("grepfile");
        sb.write("src/a.py", "x = 1\nneedle = 2\n");
        let out = search_file_text(&json!({ "query": "needle", "path": "src/a.py" }), &sb.zone_config(), sb.dir())
            .await
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!((v["count"].as_u64(), v["files_searched"].as_u64()), (Some(1), Some(1)));
        assert_eq!((v["matches"][0]["file"].as_str(), v["matches"][0]["line"].as_u64()), (Some("a.py"), Some(2)));
    }

    #[tokio::test]
    async fn search_file_text_falls_back_cleanly_on_a_bad_regex() {
        let sb = Sandbox::new("badre");
        sb.write("a.txt", "cost is 5+ dollars");

        // An invalid regex is an error that tells the model how to recover...
        let out = search_file_text(&json!({ "query": "cost (5" }), &sb.zone_config(), sb.dir())
            .await
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(v["error"].as_str().unwrap().contains("literal"));

        // ...and `literal: true` searches for it verbatim.
        let out = search_file_text(
            &json!({ "query": "5+ dollars", "literal": true }),
            &sb.zone_config(),
            sb.dir(),
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["count"], 1);
    }

    /// The forms models actually emit. Each of these used to come back as
    /// "path is outside the project directory and allowed_roots".
    #[tokio::test]
    async fn create_file_accepts_the_path_shapes_models_reach_for() {
        let sb = Sandbox::new("path_shapes");
        let folder = sb.root.file_name().unwrap().to_string_lossy().to_string();

        for (given, expected_rel) in [
            ("notes.md", "notes.md"),
            ("docs/nested/deep.md", "docs/nested/deep.md"),
            ("/docs/rooted.md", "docs/rooted.md"),
            ("~/home.md", "home.md"),
            ("./dotted.md", "dotted.md"),
        ] {
            let out = create_file(
                &json!({ "path": given, "content": given }),
                &sb.zone_config(),
                sb.dir(),
                CHAT,
            )
            .await
            .unwrap();
            let v: Value = serde_json::from_str(&out).unwrap();
            assert_eq!(v["ok"], true, "{given} was refused: {v}");
            assert_eq!(
                std::fs::read_to_string(sb.root.join(expected_rel)).unwrap(),
                given,
                "{given} did not land at {expected_rel}"
            );
        }

        // A path that repeats the project folder's own name resolves to the file
        // under it, but only because that file already exists by now.
        let out = create_file(
            &json!({ "path": format!("{folder}/notes.md"), "content": "rewritten" }),
            &sb.zone_config(),
            sb.dir(),
            CHAT,
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(
            std::fs::read_to_string(sb.root.join("notes.md")).unwrap(),
            "rewritten"
        );
    }

    /// A real escape is still refused — and the refusal now carries everything
    /// the model needs to write the path correctly on its next attempt.
    #[tokio::test]
    async fn create_file_refusal_explains_the_path_syntax() {
        let sb = Sandbox::new("path_refusal");

        let out = create_file(
            &json!({ "path": "../escaped.md", "content": "nope" }),
            &sb.zone_config(),
            sb.dir(),
            CHAT,
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();

        assert!(v["error"].as_str().unwrap().contains("outside"));
        assert!(v["resolved_to"].is_string(), "{v}");
        assert!(!v["allowed_roots"].as_array().unwrap().is_empty(), "{v}");
        let hint = v["how_to_write_the_path"].as_str().unwrap();
        assert!(hint.contains(sb.dir().unwrap()), "hint must name the directory: {hint}");
        assert!(!sb.root.parent().unwrap().join("escaped.md").exists());

        // An absolute path outside the roots is refused too, not quietly
        // re-read under the project: its top folder exists, so it means that
        // place, and an approval for it showed that place.
        let outside = sb.root.parent().unwrap().join("mz_outside_target").join("x.md");
        let out = create_file(
            &json!({ "path": outside.to_string_lossy(), "content": "nope" }),
            &sb.zone_config(),
            sb.dir(),
            CHAT,
        )
        .await
        .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert!(v["error"].as_str().unwrap().contains("outside"), "{v}");
        let nested = outside.strip_prefix(std::path::MAIN_SEPARATOR_STR).unwrap_or(&outside).to_path_buf();
        assert!(!sb.root.join(nested).exists(), "written under the project instead");
        assert!(!outside.exists());
    }

    /// A model that can't accept images is never *offered* one: `as_image` is
    /// absent from the schema rather than present and fatal. A model reads an
    /// argument it can see as something it may use, and using this one ended the
    /// turn on a provider error about image content it could not accept.
    /// The 9 Dec bench call: one `edits[]` block, no `path` anywhere.
    #[test]
    fn an_edit_with_no_path_is_refused_before_it_can_ask() {
        let none = json!({ "edits": [{ "old_text": "a", "new_text": "b" }] });
        assert!(edit_missing_path(&none).unwrap().contains("`path`"));
        let some_blocks = json!({ "edits": [
            { "path": "a.py", "old_text": "a", "new_text": "b" },
            { "old_text": "c", "new_text": "d" },
        ] });
        assert!(edit_missing_path(&some_blocks).is_some(), "a block with no path and no top-level one");
        assert!(edit_missing_path(&json!({ "path": "a.py", "edits": [{ "old_text": "a", "new_text": "b" }] })).is_none());
        assert!(edit_missing_path(&json!({ "path": "a.py", "old_text": "a", "new_text": "b" })).is_none());
        assert!(edit_missing_path(&json!({ "edits": [{ "path": "a.py", "old_text": "a", "new_text": "b" }] })).is_none());
        assert!(edit_missing_path(&json!({ "old_text": "a", "new_text": "b" })).is_some());
    }

    #[test]
    fn text_only_models_are_not_offered_image_reads() {
        let defs = definitions(Some(r"F:\Development\MultiZone2"), false);
        let read = defs.iter().find(|t| t.function.name == "read").unwrap();
        let props = &read.function.parameters["properties"];

        assert!(props["as_image"].is_null(), "as_image offered to a text-only model: {props}");
        assert!(!read.function.description.contains("as_image"));
        assert!(
            !read.function.description.contains("page images"),
            "a text-only model is promised page images it can't receive",
        );

        // …and the vision-capable definition still offers both.
        let defs = definitions(Some(r"F:\Development\MultiZone2"), true);
        let read = defs.iter().find(|t| t.function.name == "read").unwrap();
        assert!(read.function.parameters["properties"]["as_image"].is_object());
        assert!(read.function.description.contains("as_image"));
    }

    // ─── Read before edit (0.18) ─────────────────────────────────────────────

    /// On a case-insensitive volume (macOS and Windows defaults) Foo.rs and
    /// foo.rs are one file: one lock, and a read of one counts for the other.
    #[cfg(any(windows, target_os = "macos"))]
    #[tokio::test]
    async fn a_file_named_in_another_case_is_the_same_file() {
        let sb = Sandbox::new("case");
        let upper = sb.root.join("Foo.rs");
        let lower = sb.root.join("foo.rs");
        assert_eq!(lease_key(&upper), lease_key(&lower));
        std::fs::write(&upper, "one\n").unwrap();
        if !lower.exists() {
            return; // a case-sensitive volume: two files, rightly
        }
        note_seen(CHAT, &upper);
        let args = json!({ "path": "foo.rs", "old_text": "one", "new_text": "two" });
        let out = edit_file(&args, &sb.zone_config(), sb.dir(), CHAT).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["ok"], true, "{out}");
    }

    #[tokio::test]
    async fn an_edit_needs_a_read_first_and_the_version_is_the_content() {
        let sb = Sandbox::new("seen");
        let p = sb.root.join("x.txt");
        std::fs::write(&p, "one\n").unwrap();

        let args = json!({ "path": "x.txt", "old_text": "one", "new_text": "two" });
        let out = edit_file(&args, &sb.zone_config(), sb.dir(), CHAT).await.unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["error_kind"], "unread", "{v}");

        // A touch that changes no byte is not a change.
        note_seen(CHAT, &p);
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(later).unwrap();
        let out = edit_file(&args, &sb.zone_config(), sb.dir(), CHAT).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["ok"], true, "{out}");

        // A change that keeps the mtime is still caught: right next to the
        // edit, so it is a conflict carrying the other change.
        let kept = std::fs::metadata(&p).unwrap().modified().unwrap();
        std::fs::write(&p, "two\nand more\n").unwrap();
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(kept).unwrap();
        let args = json!({ "path": "x.txt", "old_text": "two", "new_text": "three" });
        let v: Value = serde_json::from_str(&edit_file(&args, &sb.zone_config(), sb.dir(), CHAT).await.unwrap()).unwrap();
        assert_eq!(v["error_kind"], "conflict", "{v}");
        assert!(v["their_change"].as_str().unwrap().contains("+and more"), "{v}");

        // A write over an existing file is held to the same rule, and a fresh
        // file is not.
        let out = create_file(&json!({ "path": "new.txt", "content": "n" }), &sb.zone_config(), sb.dir(), "other-chat").await.unwrap();
        let v = serde_json::from_str::<Value>(&out).unwrap();
        assert_eq!((v["ok"].as_bool(), v["created"].as_bool()), (Some(true), Some(true)), "{v}");
        assert!(v.get("diff").is_none(), "{v}");
        // Writing over it again is a modify, with the change as a diff.
        let out = create_file(&json!({ "path": "new.txt", "content": "m" }), &sb.zone_config(), sb.dir(), "other-chat").await.unwrap();
        let v = serde_json::from_str::<Value>(&out).unwrap();
        assert_eq!(v["created"], false, "{v}");
        assert!(v["diff"].as_str().unwrap().contains("-n\n+m"), "{v}");
        let out = create_file(&json!({ "path": "x.txt", "content": "n" }), &sb.zone_config(), sb.dir(), "other-chat").await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["error_kind"], "unread");
    }

    /// A write over a binary or minified file answers a diff a model can
    /// afford: none for bytes that are not text, and no line echoed whole.
    #[tokio::test]
    async fn a_write_over_a_big_or_binary_file_answers_a_short_diff() {
        let sb = Sandbox::new("write_short_diff");
        let bin = sb.root.join("blob.bin");
        std::fs::write(&bin, [0xffu8, 0xfe, 0x00, 0x80].repeat(50_000)).unwrap();
        note_seen(CHAT, &bin);
        let out = create_file(&json!({ "path": "blob.bin", "content": "text" }), &sb.zone_config(), sb.dir(), CHAT).await.unwrap();
        let v = serde_json::from_str::<Value>(&out).unwrap();
        assert_eq!(v["created"], false, "{v}");
        assert!(v.get("diff").is_none(), "no diff of bytes: {} chars", out.len());
        sb.write("min.js", &"x".repeat(200_000));
        let out = create_file(&json!({ "path": "min.js", "content": "y" }), &sb.zone_config(), sb.dir(), CHAT).await.unwrap();
        assert!(out.len() < 5_000, "a minified line is not echoed whole: {} chars", out.len());
    }

    /// A file with Windows line ends, written whole by a model that sends `\n`, showed every line as changed.
    #[tokio::test]
    async fn a_write_over_a_crlf_file_keeps_its_line_ends() {
        let sb = Sandbox::new("write_crlf");
        for (before, content, after) in [("a\r\nb\r\n", "a\nc\n", "a\r\nc\r\n"), ("a\r\nb\r\n", "a\r\nc\n", "a\r\nc\r\n"), ("a\r\nb\n", "a\nc\n", "a\nc\n"), ("a\nb\n", "a\r\nc\r\n", "a\r\nc\r\n"),
            // The mark some Windows programs put first stays, once; a file without one is given none, unless the new text has it.
            ("\u{feff}a\r\nb\r\n", "a\nc\n", "\u{feff}a\r\nc\r\n"), ("\u{feff}a\n", "\u{feff}c\n", "\u{feff}c\n"), ("a\n", "\u{feff}c\n", "\u{feff}c\n")] {
            sb.write("w.txt", before);
            note_seen(CHAT, &sb.root.join("w.txt"));
            let out = create_file(&json!({ "path": "w.txt", "content": content }), &sb.zone_config(), sb.dir(), CHAT).await.unwrap();
            assert_eq!(std::fs::read_to_string(sb.root.join("w.txt")).unwrap(), after, "{out}");
            let diff = serde_json::from_str::<Value>(&out).unwrap()["diff"].as_str().unwrap().to_string();
            assert!(!diff.contains('\u{feff}'), "the mark is no change of the text: {diff}");
        }
    }

    // ─── Stale edits rebase themselves (0.23.3) ──────────────────────────────

    fn hundred_lines() -> String {
        (1..=100).map(|i| format!("line {i}\n")).collect()
    }

    fn edit_args(path: &str, old: &str, new: &str) -> Value {
        json!({ "path": path, "old_text": old, "new_text": new })
    }

    async fn run_edit(sb: &Sandbox, chat: &str, args: Value) -> Value {
        serde_json::from_str(&edit_file(&args, &sb.zone_config(), sb.dir(), chat).await.unwrap()).unwrap()
    }

    /// Three agents read one file. A changes line 5; B's edit at line 80 lands
    /// on top (rebased); C's edit at line 6 is refused with A's change, and C's
    /// redo then lands with no read in between.
    #[test]
    fn the_text_read_longest_ago_goes_and_its_hash_stays() {
        let mut map = SeenMap::new();
        let t = Instant::now();
        for i in 0..40u64 {
            let seen = Seen { hash: [i as u8; 32], base: Some(std::sync::Arc::new(vec![0; 100])), at: t + std::time::Duration::from_secs(i) };
            map.entry(format!("chat {}", i % 4)).or_default().insert(PathBuf::from(format!("{i}.rs")), seen);
            trim_bases(&mut map, 1000);
        }
        let mut all: Vec<_> = map.values().flat_map(|m| m.values()).collect();
        all.sort_by_key(|s| s.at);
        let kept: Vec<bool> = all.iter().map(|s| s.base.is_some()).collect();
        assert_eq!(all.len(), 40, "every file still counts as read");
        assert!((7..=10).contains(&kept.iter().filter(|k| **k).count()), "{kept:?}");
        assert!(kept[33..].iter().all(|k| *k), "the newest are the ones kept");
    }

    #[tokio::test]
    async fn far_edits_rebase_and_near_ones_conflict_with_the_diff() {
        let sb = Sandbox::new("rebase");
        let p = sb.root.join("f.txt");
        std::fs::write(&p, hundred_lines()).unwrap();
        for c in ["a", "b", "c"] {
            note_seen(c, &p);
        }

        let v = run_edit(&sb, "a", edit_args("f.txt", "line 5\n", "line five\n")).await;
        assert_eq!(v["ok"], true, "{v}");
        assert!(v.get("rebased").is_none());

        let v = run_edit(&sb, "b", edit_args("f.txt", "line 80\n", "line eighty\n")).await;
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(v["rebased"], true);
        assert!(v["their_change"].as_str().unwrap().contains("+line five"), "{v}");
        assert_eq!(v["changed_by_chat"], "a");

        let v = run_edit(&sb, "c", edit_args("f.txt", "line 6\n", "line six\n")).await;
        assert_eq!(v["error_kind"], "conflict", "{v}");
        let theirs = v["their_change"].as_str().unwrap();
        assert!(theirs.contains("+line five") && theirs.contains("+line eighty"), "{theirs}");
        assert!(!std::fs::read_to_string(&p).unwrap().contains("line six"));

        let v = run_edit(&sb, "c", edit_args("f.txt", "line 6\n", "line six\n")).await;
        assert_eq!(v["ok"], true, "the redo needs no read: {v}");
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("line five\nline six\n") && text.contains("line eighty\n"), "{text}");
    }

    /// The other agent rewrote the very lines this edit anchors on: that is a
    /// conflict with their diff, not "not found".
    #[tokio::test]
    async fn an_anchor_someone_else_changed_is_a_conflict() {
        let sb = Sandbox::new("anchor");
        let p = sb.root.join("f.txt");
        std::fs::write(&p, hundred_lines()).unwrap();
        note_seen("a", &p);
        note_seen("b", &p);
        assert_eq!(run_edit(&sb, "a", edit_args("f.txt", "line 50\n", "fifty\n")).await["ok"], true);
        let v = run_edit(&sb, "b", edit_args("f.txt", "line 50\n", "5-0\n")).await;
        assert_eq!(v["error_kind"], "conflict", "{v}");
        assert!(v["their_change"].as_str().unwrap().contains("+fifty"), "{v}");
    }

    /// Past the size a base is kept for, nothing can be rebased: refused as
    /// stale, as before.
    #[tokio::test]
    async fn a_big_file_without_a_base_falls_back_to_stale() {
        let sb = Sandbox::new("nobase");
        let p = sb.root.join("big.txt");
        // Big in spaces, which the hint trims off before comparing: it is given up after a second.
        let row = |i: usize| format!("row {i:05}{}\n", " ".repeat(1_500));
        let big: String = (0..200).map(row).collect();
        assert!(big.len() > MAX_BASE_BYTES);
        std::fs::write(&p, &big).unwrap();
        note_seen(CHAT, &p);
        std::fs::write(&p, big.replace("row 00001", "ROW 1")).unwrap();
        let v = run_edit(&sb, CHAT, edit_args("big.txt", &row(100), "x\n")).await;
        assert_eq!(v["error_kind"], "stale", "{v}");
        assert!(v["current"].as_str().unwrap().contains("row 00100"), "{v}");
    }

    /// A whole-file write over someone else's change is refused with it, never
    /// merged — even when the lines are far apart.
    #[tokio::test]
    async fn a_write_over_a_changed_file_is_refused_with_the_diff() {
        let sb = Sandbox::new("writestale");
        let p = sb.root.join("f.txt");
        std::fs::write(&p, hundred_lines()).unwrap();
        note_seen("a", &p);
        note_seen("b", &p);
        assert_eq!(run_edit(&sb, "a", edit_args("f.txt", "line 1\n", "first\n")).await["ok"], true);
        let out = create_file(&json!({ "path": "f.txt", "content": "mine\n" }), &sb.zone_config(), sb.dir(), "b").await.unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["error_kind"], "conflict", "{v}");
        assert!(v["their_change"].as_str().unwrap().contains("+first"), "{v}");
        assert!(std::fs::read_to_string(&p).unwrap().starts_with("first\n"));
    }

    /// The lease: two agents editing one file at once, far apart, both land
    /// every time — neither overwrites the other.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_edits_to_one_file_both_land() {
        let sb = Sandbox::new("lease");
        let p = sb.root.join("f.txt");
        for round in 0..50 {
            std::fs::write(&p, hundred_lines()).unwrap();
            note_seen("a", &p);
            note_seen("b", &p);
            let (zc, dir) = (sb.zone_config(), sb.dir().unwrap().to_string());
            let spawn = |chat: &'static str, old: &'static str, new: &'static str| {
                let (zc, dir) = (zc.clone(), dir.clone());
                tokio::spawn(async move {
                    edit_file(&edit_args("f.txt", old, new), &zc, Some(&dir), chat).await.unwrap()
                })
            };
            let (x, y) = (spawn("a", "line 10\n", "ten\n"), spawn("b", "line 90\n", "ninety\n"));
            let (x, y) = (x.await.unwrap(), y.await.unwrap());
            assert!(x.contains("\"ok\":true") && y.contains("\"ok\":true"), "round {round}: {x} / {y}");
            let text = std::fs::read_to_string(&p).unwrap();
            assert!(text.contains("ten\n") && text.contains("ninety\n"), "round {round} lost an edit");
        }
    }

    // ─── Several files as one change (0.23.3) ────────────────────────────────

    #[tokio::test]
    async fn a_multi_file_edit_lands_whole_or_not_at_all() {
        let sb = Sandbox::new("multi");
        for f in ["a.txt", "b.txt", "c.txt"] {
            sb.write(f, "one\ntwo\n");
        }
        // Block 2 of the third file fails: no file changes.
        let bad = json!({ "path": "a.txt", "edits": [
            { "old_text": "one", "new_text": "1" },
            { "path": "b.txt", "old_text": "two", "new_text": "2" },
            { "path": "c.txt", "old_text": "one", "new_text": "1" },
            { "path": "c.txt", "old_text": "three", "new_text": "3" },
        ]});
        let v = run_edit(&sb, CHAT, bad).await;
        let err = v["error"].as_str().unwrap();
        assert!(err.starts_with("files[c.txt].edits[1]:"), "{err}");
        for f in ["a.txt", "b.txt", "c.txt"] {
            assert_eq!(std::fs::read_to_string(sb.root.join(f)).unwrap(), "one\ntwo\n", "{f} untouched");
        }

        let good = json!({ "edits": [
            { "path": "a.txt", "old_text": "one", "new_text": "1" },
            { "path": "b.txt", "old_text": "two", "new_text": "2" },
        ]});
        let v = run_edit(&sb, CHAT, good).await;
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(v["files"].as_array().unwrap().len(), 2);
        assert!(v["files"][1]["diff"].as_str().unwrap().contains("+2"), "{v}");
        assert_eq!(std::fs::read_to_string(sb.root.join("a.txt")).unwrap(), "1\ntwo\n");
        assert_eq!(std::fs::read_to_string(sb.root.join("b.txt")).unwrap(), "one\n2\n");
    }

    /// Two names of one file in one call: each was worked out from the same text, so the second write undid the first.
    #[tokio::test]
    async fn a_multi_file_edit_refuses_one_file_under_two_names() {
        let sb = Sandbox::new("two_names");
        sb.write("a.txt", "one\ntwo\n");
        sb.write("sub/b.txt", "x\n");
        let v = run_edit(&sb, CHAT, json!({ "edits": [
            { "path": "a.txt", "old_text": "one", "new_text": "1" },
            { "path": "sub/../a.txt", "old_text": "two", "new_text": "2" },
        ]})).await;
        let now = std::fs::read_to_string(sb.root.join("a.txt")).unwrap();
        assert!(v["error"].as_str().is_some_and(|e| e.contains("different spelling")), "{v} left {now:?}");
        assert_eq!(now, "one\ntwo\n");
    }

    /// A write that fails part way puts back the files written before it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_write_midway_restores_the_files_already_written() {
        use std::os::unix::fs::PermissionsExt;
        let sb = Sandbox::new("rollback");
        sb.write("a.txt", "one\n");
        sb.write("ro/b.txt", "two\n");
        // The atomic write puts a temp file beside the target: a read-only
        // folder makes that fail while the file itself still reads.
        let ro = sb.root.join("ro");
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        let v = run_edit(&sb, CHAT, json!({ "edits": [
            { "path": "a.txt", "old_text": "one", "new_text": "1" },
            { "path": "ro/b.txt", "old_text": "two", "new_text": "2" },
        ]})).await;
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(v["restored"], true, "{v}");
        assert!(v["error"].as_str().unwrap().starts_with("files[ro/b.txt]."), "{v}");
        assert_eq!(std::fs::read_to_string(sb.root.join("a.txt")).unwrap(), "one\n");
        assert_eq!(std::fs::read_to_string(sb.root.join("ro/b.txt")).unwrap(), "two\n");
    }

    // ─── Several edits per call (0.18) ───────────────────────────────────────

    #[test]
    fn edits_apply_in_order_and_an_ambiguous_one_writes_nothing() {
        let args = json!({ "edits": [
            { "old_text": "a", "new_text": "b" },
            { "old_text": "c", "new_text": "d" },
        ]});
        let r = resolve_edit_args("a c\n", &args).unwrap();
        assert_eq!(r.updated, "b d\n");
        assert_eq!(r.occurrences, 2);

        let bad = json!({ "edits": [
            { "old_text": "a", "new_text": "b" },
            { "old_text": "x", "new_text": "y" },
        ]});
        let why = resolve_edit_args("a x x\n", &bad).unwrap_err();
        assert!(why.starts_with("edits[1]:"), "{why}");
        assert!(why.contains("Nothing was written"), "{why}");

        // The single-pair shape still works and honours replace_all.
        let single = json!({ "old_text": "x", "new_text": "y", "replace_all": true });
        assert_eq!(resolve_edit_args("x x\n", &single).unwrap().updated, "y y\n");
    }

    // ─── Search/replace blocks (0.22.1) ──────────────────────────────────────

    /// `{search, replace}` and `{old_string, new_string}` are the same block.
    #[test]
    fn search_replace_blocks_are_read_under_their_other_names() {
        let args = json!({ "edits": [
            { "search": "one", "replace": "1" },
            { "old_string": "two", "new_string": "2" },
        ]});
        assert_eq!(resolve_edit_args("one\ntwo\n", &args).unwrap().updated, "1\n2\n");
        let top = json!({ "search": "two", "replace": "2" });
        assert_eq!(resolve_edit_args("one\ntwo\n", &top).unwrap().updated, "one\n2\n");
    }

    /// A CRLF file matched by an LF anchor, exactly, and every line written
    /// back — the new ones included — ends CRLF.
    #[test]
    fn a_crlf_file_matches_an_lf_block_and_stays_crlf() {
        let src = "fn a() {\r\n    x();\r\n}\r\n";
        let r = resolve_edit(src, "    x();\n}", "    x();\n    y();\n}", false).unwrap();
        assert_eq!(r.matched, EditMatch::Exact);
        assert_eq!(r.updated, "fn a() {\r\n    x();\r\n    y();\r\n}\r\n");
        // And tolerantly, with the indentation dropped.
        let r = resolve_edit(src, "x();", "z();", false).unwrap();
        assert_eq!(r.updated, "fn a() {\r\n    z();\r\n}\r\n");
    }

    /// Spaces quoted against a tab-indented file: matched, and the replacement
    /// is written with the file's tabs.
    #[test]
    fn a_tab_indented_file_keeps_its_tabs() {
        let src = "func a() {\n\tif x {\n\t\treturn\n\t}\n}\n";
        let r = resolve_edit(src, "    if x {\n        return\n    }", "    if x {\n        y()\n        return\n    }", false)
            .unwrap();
        assert_eq!(r.matched, EditMatch::Tolerant);
        assert_eq!(r.updated, "func a() {\n\tif x {\n\t\ty()\n\t\treturn\n\t}\n}\n");
    }

    /// An ambiguous block names where it matched, so the model knows which
    /// surrounding lines would tell them apart.
    #[test]
    fn an_ambiguous_block_names_its_lines() {
        let err = resolve_edit("a = 1;\nb\na = 1;\nc\na = 1;\n", "a = 1;", "x", false).unwrap_err();
        assert!(err.contains("3 times") && err.contains("lines 1, 3 and 5"), "{err}");
        let err = resolve_edit("  x = 1\n  y = 2\nmid\n    x = 1\n    y = 2\n", "x = 1\ny = 2", "z", false).unwrap_err();
        assert!(err.contains("lines 1 and 4"), "{err}");
    }

    /// A block that matches nowhere shows what is really there, numbered.
    #[test]
    fn a_missing_block_shows_the_closest_region() {
        let src = "fn main() {\n    let total = count(items);\n    println!(\"{total}\");\n}\n";
        let err = resolve_edit(src, "let total = count(item);\nprintln!(\"{total}\");", "x", false).unwrap_err();
        assert!(err.contains("closest is lines 2-3"), "{err}");
        assert!(err.contains("    2|     let total = count(items);"), "{err}");
        // Nothing alike: no invented hint.
        let err = resolve_edit(src, "zzzzzzzz qqqq", "x", false).unwrap_err();
        assert!(!err.contains("closest"), "{err}");
    }

    #[test]
    fn a_file_saved_by_windows_powershell_reads_as_text() {
        let utf16 = |t: &str, f: fn(u16) -> [u8; 2]| std::iter::once(0xFEFF).chain(t.encode_utf16()).flat_map(f).collect::<Vec<u8>>();
        for bytes in [utf16("é ok\r\n", u16::to_le_bytes), utf16("é ok\r\n", u16::to_be_bytes), "\u{feff}é ok\r\n".into(), "é ok\r\n".into()] {
            assert_eq!(bytes_to_string(bytes), "é ok\r\n");
        }
        assert_eq!(bytes_to_string(vec![b'a', 0xE9]), "a\u{fffd}");
    }

    /// An edit keeps a UTF-8 BOM, and refuses a file that is not UTF-8 rather
    /// than rewriting its other bytes as replacement characters.
    #[tokio::test]
    async fn an_edit_keeps_a_bom_and_leaves_a_latin1_file_alone() {
        let sb = Sandbox::new("encodings");
        let bom = [&[0xEF, 0xBB, 0xBF][..], b"one\ntwo\n"].concat();
        std::fs::write(sb.root.join("bom.txt"), &bom).unwrap();
        let latin1 = b"caf\xe9\none\n".to_vec();
        std::fs::write(sb.root.join("latin1.txt"), &latin1).unwrap();
        for f in ["bom.txt", "latin1.txt"] {
            note_seen(CHAT, &sb.root.join(f));
        }

        let v: Value = serde_json::from_str(&edit_file(&json!({ "path": "bom.txt", "old_text": "two", "new_text": "TWO" }), &sb.zone_config(), sb.dir(), CHAT).await.unwrap()).unwrap();
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(std::fs::read(sb.root.join("bom.txt")).unwrap(), [&[0xEF, 0xBB, 0xBF][..], b"one\nTWO\n"].concat());

        let v: Value = serde_json::from_str(&edit_file(&json!({ "path": "latin1.txt", "old_text": "one", "new_text": "ONE" }), &sb.zone_config(), sb.dir(), CHAT).await.unwrap()).unwrap();
        assert!(v["error"].as_str().unwrap().contains("not UTF-8"), "{v}");
        assert_eq!(std::fs::read(sb.root.join("latin1.txt")).unwrap(), latin1);
    }

    /// Several blocks are all or nothing: a later block failing leaves the file
    /// exactly as it was, on disk.
    #[tokio::test]
    async fn a_failing_block_writes_nothing_and_a_good_call_returns_the_diff() {
        let sb = Sandbox::new("blocks");
        sb.write("b.txt", "alpha\nbeta\ngamma\nbeta\n");
        let bad = json!({ "path": "b.txt", "edits": [
            { "search": "alpha", "replace": "ALPHA" },
            { "search": "beta", "replace": "BETA" },
        ]});
        let v: Value = serde_json::from_str(&edit_file(&bad, &sb.zone_config(), sb.dir(), CHAT).await.unwrap()).unwrap();
        let err = v["error"].as_str().unwrap();
        assert!(err.starts_with("edits[1]:") && err.contains("lines 2 and 4"), "{err}");
        assert_eq!(std::fs::read_to_string(sb.root.join("b.txt")).unwrap(), "alpha\nbeta\ngamma\nbeta\n");

        let good = json!({ "path": "b.txt", "edits": [
            { "search": "alpha", "replace": "ALPHA" },
            { "search": "gamma\nbeta", "replace": "gamma\nBETA" },
        ]});
        let v: Value = serde_json::from_str(&edit_file(&good, &sb.zone_config(), sb.dir(), CHAT).await.unwrap()).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(std::fs::read_to_string(sb.root.join("b.txt")).unwrap(), "ALPHA\nbeta\ngamma\nBETA\n");
        let diff = v["diff"].as_str().unwrap();
        assert!(diff.starts_with("@@ -1,4 +1,4 @@"), "{diff}");
        assert!(diff.contains("-alpha\n+ALPHA") && diff.contains("-beta\n+BETA"), "{diff}");
    }

    /// MultiZone's own files with keys in them are shut to every file tool, with the data folder itself as the project; the rest of it works.
    #[tokio::test]
    async fn the_apps_own_keys_are_out_of_reach_of_every_file_tool() {
        let d = crate::own_data::test_folder();
        let dir = d.to_string_lossy().into_owned();
        let (zc, p) = (json!({}), Some(dir.as_str()));
        for f in ["multizone.db", "./plans/../multizone.db", "nope/../multizone.db", "multizone.db-shm", "profiles/w1/settings-backup.json", "browser-profiles/run-1/Cookies"] {
            let mut said = vec![
                ("read", read_for_test(&json!({ "path": f }), &zc, p).await),
                ("write", create_file(&json!({ "path": f, "content": "x" }), &zc, p, CHAT).await.unwrap()),
                ("edit", edit_file(&json!({ "path": f, "old_text": "apiKey", "new_text": "x" }), &zc, p, CHAT).await.unwrap()),
                ("copy", copy_file(&json!({ "from": f, "to": "plans/copy.md" }), &zc, p).await.unwrap()),
                ("copy over", copy_file(&json!({ "from": "plans/p.md", "to": f, "overwrite": true }), &zc, p).await.unwrap()),
                ("move", move_file(&json!({ "from": f, "to": "plans/moved.md" }), &zc, p).await.unwrap()),
                ("delete", delete_file(&json!({ "path": f }), &zc, p).await.unwrap()),
                ("grep", search_file_text(&json!({ "path": f, "query": "apiKey" }), &zc, p).await.unwrap()),
            ];
            if d.join(f).exists() {
                said.push(("present", present_file(&json!({ "path": f }), p).await.unwrap()));
            }
            for (tool, out) in said {
                assert!(out.contains("hold saved keys") && !out.contains("sk-own-data"), "{tool} {f}: {out}");
            }
        }
        for out in [
            move_file(&json!({ "from": "profiles", "to": "plans/p2" }), &zc, p).await.unwrap(),
            delete_file(&json!({ "path": "profiles", "recursive": true }), &zc, p).await.unwrap(),
        ] {
            assert!(out.contains("hold saved keys"), "a folder with them in it: {out}");
        }
        let all = search_file_text(&json!({ "query": "sk-own-[d]ata|^fine" }), &zc, p).await.unwrap();
        assert!(!all.contains("sk-own-data") && all.contains("attachments/c1/settings-backup.json") && all.contains("goals/g/README.md"), "{all}");
        assert!(d.join("multizone.db").exists() && !d.join("nope").exists());
        // What agents do keep there is theirs to change.
        for f in ["attachments/c1/a.md", "goals/g/new.rs", "compete/r/a/new.rs", "skills/s/ref.md"] {
            assert!(create_file(&json!({ "path": f, "content": "x" }), &zc, p, CHAT).await.unwrap().contains("\"ok\":true"), "{f}");
            assert!(delete_file(&json!({ "path": f }), &zc, p).await.unwrap().contains("\"ok\":true"), "{f}");
        }
    }

    /// A search of the whole home folder passes over the places with saved keys and says so; one that was allowed is searched.
    #[tokio::test]
    async fn a_search_from_above_passes_over_places_with_saved_keys() {
        let home = crate::secret_places::test_home();
        let dir = home.to_string_lossy().into_owned();
        #[cfg(unix)]
        {
            let _ = std::os::unix::fs::symlink(home.join(".aws/credentials"), home.join("code/notes-link.txt"));
        }
        let look = |zc: Value, path: &'static str| { let dir = dir.clone(); async move { search_file_text(&json!({ "query": "sk-made-up|^fine", "path": path, "max_results": 500 }), &zc, Some(&dir)).await.unwrap() } };
        for path in [".", "code"] {
            let out = look(json!({}), path).await;
            assert!(!out.contains("sk-made-up\"") && out.contains("app/.env") && out.contains("passed over"), "{path}: {out}");
            let v: Value = serde_json::from_str(&out).unwrap();
            assert!(v["matches"].as_array().unwrap().iter().all(|m| !m["text"].as_str().unwrap().contains("sk-made-up")), "{path}: {out}");
        }
        let out = look(json!({ crate::secret_places::ALLOW_KEY: ["~/.aws"] }), ".").await;
        assert!(out.contains(".aws/credentials") && !out.contains("\".netrc\""), "{out}");
        let _ = std::fs::remove_file(home.join("code/notes-link.txt"));
        // One that an ignore file leaves out is still said.
        #[cfg(unix)]
        {
            let sub = home.join("code/left-out");
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(sub.join(".gitignore"), "linked.txt\n").unwrap();
            let _ = std::os::unix::fs::symlink(home.join(".aws/credentials"), sub.join("linked.txt"));
            let out = look(json!({}), "code/left-out").await;
            assert!(out.contains("1 files in places where keys") && !out.contains("leave out match too"), "{out}");
            let _ = std::fs::remove_dir_all(&sub);
        }
    }

    /// `new/../../x`: the folder `new` is made before the write, and then the `..`s would have led out.
    #[tokio::test]
    async fn a_folder_that_is_not_there_yet_does_not_hide_a_way_out() {
        let s = Sandbox::new("dotdot");
        let root = s.root.join("proj");
        std::fs::create_dir_all(&root).unwrap();
        let dir = root.to_string_lossy().into_owned();
        let out = create_file(&json!({ "path": "new/../../out.txt", "content": "x" }), &json!({}), Some(&dir), CHAT).await.unwrap();
        assert!(out.contains("outside the project directory"), "{out}");
        assert!(!s.root.join("out.txt").exists());
        assert!(create_file(&json!({ "path": "new/../in.txt", "content": "x" }), &json!({}), Some(&dir), CHAT).await.unwrap().contains("\"ok\":true"));
    }

    // ─── Second reading (0.23.14) ────────────────────────────────────────────

    async fn said(f: impl std::future::Future<Output = AppResult<String>>) -> Value {
        serde_json::from_str(&f.await.unwrap()).unwrap()
    }

    /// With no `path`, a search is of the working directory, whatever else the zone may open.
    #[tokio::test]
    async fn a_search_with_no_path_is_of_the_working_directory() {
        let (zone, project) = (Sandbox::new("zone_root"), Sandbox::new("project_root"));
        zone.write("elsewhere.txt", "needle\n");
        project.write("here.txt", "needle\n");
        let v = said(find_files(&json!({ "pattern": "*.txt" }), &zone.zone_config(), project.dir())).await;
        assert_eq!(v["files"], json!(["here.txt"]), "{v}");
        let v = said(search_file_text(&json!({ "query": "needle" }), &zone.zone_config(), project.dir())).await;
        assert_eq!(v["matches"][0]["file"], "here.txt", "{v}");
    }

    /// A folder with more files than a search looks at must not be reported as searched whole.
    #[tokio::test]
    async fn a_search_cut_short_says_so() {
        let sb = Sandbox::new("walkcap");
        for i in 0..MAX_WALK_ENTRIES + 1 {
            std::fs::File::create(sb.root.join(format!("f{i}"))).unwrap();
        }
        let v = said(find_files(&json!({ "pattern": "*.nothing" }), &sb.zone_config(), sb.dir())).await;
        assert_eq!(v["truncated"], true, "{v}");
        assert!(v["note"].as_str().unwrap().contains("first 20000"), "{v}");
        let v = said(search_file_text(&json!({ "query": "x" }), &sb.zone_config(), sb.dir())).await;
        assert_eq!(v["truncated"], true, "{v}");
    }

    /// Opening a named pipe waits for a writer that may never come.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_named_pipe_never_hangs_a_file_tool() {
        let sb = Sandbox::new("fifo");
        sb.write("a.txt", "needle\n");
        let pipe = sb.root.join("pipe");
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        // Lets a read that did open it go, so a failing run ends instead of hanging the test process.
        let unstick = pipe.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(40));
            while unstick.exists() {
                let _ = std::process::Command::new("sh").args(["-c", ": > \"$0\""]).arg(&unstick).spawn();
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        });
        let began = Instant::now();
        let v = said(search_file_text(&json!({ "query": "needle" }), &sb.zone_config(), sb.dir())).await;
        assert_eq!(v["count"], 1, "{v}");
        let v = said(create_file(&json!({ "path": "pipe", "content": "x" }), &sb.zone_config(), sb.dir(), CHAT)).await;
        assert!(v["error"].as_str().unwrap().contains("not a regular file"), "{v}");
        let v = said(edit_file(&json!({ "path": "pipe", "old_text": "a", "new_text": "b" }), &sb.zone_config(), sb.dir(), CHAT)).await;
        assert!(v["error"].as_str().unwrap().contains("not a regular file"), "{v}");
        assert!(began.elapsed().as_secs() < 30, "{:?}", began.elapsed());
    }

    /// Sparse, so it takes no room on the disk.
    #[tokio::test]
    async fn a_file_of_gigabytes_is_not_read_into_memory() {
        let sb = Sandbox::new("huge");
        std::fs::File::create(sb.root.join("big.log")).unwrap().set_len(MAX_WHOLE_BYTES + 1).unwrap();
        let e = read_whole(&sb.root.join("big.log")).unwrap_err().to_string();
        assert!(e.contains("too large") && e.contains("bash"), "{e}");
    }

    /// A file that is there but cannot be read is not "a new file".
    #[cfg(unix)]
    #[tokio::test]
    async fn write_does_not_replace_a_file_it_could_not_read() {
        use std::os::unix::fs::PermissionsExt;
        let sb = Sandbox::new("unreadable");
        let p = sb.root.join("n.txt");
        std::fs::write(&p, "the only copy\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o200)).unwrap();
        let v = said(create_file(&json!({ "path": "n.txt", "content": "new" }), &sb.zone_config(), sb.dir(), CHAT)).await;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "the only copy\n", "{v}");
    }

    /// One very long line (a minified file) is compared for a moment at most.
    #[test]
    fn a_missed_anchor_in_a_minified_file_is_answered_at_once() {
        let line = |n: u32| (0..n).map(|i| format!("a{}=b{};", i * 7919 % 10007, i * 104729 % 9973)).collect::<String>();
        let old: String = line(40_000).chars().rev().collect();
        let (content, began) = (line(40_000), crate::util::thread_cpu());
        resolve_edit(&content, &old, "x", false).unwrap_err();
        let used = crate::util::thread_cpu() - began;
        assert!(used.as_secs() < 5, "{used:?}");
    }

    /// An anchor quoted with its last newline takes that newline too, as an exact match does.
    #[test]
    fn a_tolerant_edit_ending_in_a_newline_adds_no_blank_line() {
        let r = resolve_edit("a\n  b  \nc\n", "a\n  b\n", "a\n  B\n", false).unwrap();
        assert_eq!((r.matched, r.updated.as_str()), (EditMatch::Tolerant, "a\n  B\nc\n"));
        assert_eq!(resolve_edit("a\n  b  \nc\n", "  b\n", "", false).unwrap().updated, "a\nc\n");
        assert_eq!(resolve_edit("a\n    b\nc\n", "  b \n", "  B\n", false).unwrap().updated, "a\n    B\nc\n");
        assert_eq!(resolve_edit("a\n  b  ", "  b\n", "  B\n", false).unwrap().updated, "a\n  B\n");
    }

    /// Correct code the bracket check used to refuse.
    #[test]
    fn quotes_that_open_no_string_do_not_unbalance_a_file() {
        for (file, after) in [
            ("a.tsx", "const a = <p>Don't</p>;\nf({ b });\n"),
            ("a.tsx", "{open && <p>Don't</p>}\n"),
            ("a.tsx", "<p>A 5\" pipe {x}</p>\n"),
            ("a.ts", "const q = s.replace(/[\"']/g, '');\nf({ b });\n"),
            ("a.js", "if (/\\(/.test(s)) { go(); }\n"),
            ("a.css", "a { background: url(https://x.test/a.png); }\n"),
            ("a.cpp", "f(1'000, { 2 });\n"),
            ("a.rs", "fn a(c: char) { if c == '\"' || c == '{' || c == '\\'' { b(); } }\n"),
            ("a.rs", "let r = r#\"href=\"([^\"]+)\"\"#;\n"),
            ("a.rs", "let r = r\"C:\\\"; f();\n"),
        ] {
            assert_eq!(syntax_regression(Path::new(file), "", after), None, "{file}: {after}");
        }
        // Still caught, and a division is not a regex.
        for (file, after) in [
            ("a.tsx", "const a = <p>Don't</p>;\nf({ b );\n"),
            ("a.ts", "f(a / b, (c / d);\n"),
            ("a.rs", "fn a<'x>(v: &'x str) { if v == \"'\" { b(); }\n"),
        ] {
            assert!(syntax_regression(Path::new(file), "", after).is_some(), "{file}: {after}");
        }
    }

    /// Taking some of a change's hunks sends the whole text back, mark and all.
    #[tokio::test]
    async fn an_edit_quoting_the_byte_order_mark_still_matches() {
        let sb = Sandbox::new("bomquote");
        sb.write("b.txt", "\u{feff}one\ntwo\n");
        let v = said(edit_file(
            &json!({ "path": "b.txt", "old_text": "\u{feff}one\ntwo\n", "new_text": "\u{feff}one\nTWO\n" }),
            &sb.zone_config(), sb.dir(), CHAT,
        )).await;
        assert_eq!(v["ok"], true, "{v}");
        assert_eq!(std::fs::read_to_string(sb.root.join("b.txt")).unwrap(), "\u{feff}one\nTWO\n");
    }

    /// A search opens what `read` would open, no more.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_search_reads_only_what_read_would() {
        let (sb, out) = (Sandbox::new("scope"), Sandbox::new("other"));
        out.write("o.txt", "needle\n");
        sb.write("in.txt", "needle\n");
        std::os::unix::fs::symlink(out.root.join("o.txt"), sb.root.join("l.txt")).unwrap();
        std::os::unix::fs::symlink(sb.root.join("in.txt"), sb.root.join("same.txt")).unwrap();
        let v = said(search_file_text(&json!({ "query": "needle" }), &sb.zone_config(), sb.dir())).await;
        assert_eq!(v["count"], 2, "{v}");
    }

    fn found(out: &str) -> Vec<String> {
        let v: Value = serde_json::from_str(out).unwrap();
        let list = v.get("matches").or(v.get("files")).and_then(|a| a.as_array()).unwrap_or_else(|| panic!("{out}"));
        list.iter().map(|m| m.as_str().or(m["file"].as_str()).unwrap().to_string()).collect()
    }

    async fn grep(sb: &Sandbox, args: Value) -> String {
        search_file_text(&args, &sb.zone_config(), sb.dir()).await.unwrap()
    }

    async fn glob(sb: &Sandbox, args: Value) -> String {
        find_files(&args, &sb.zone_config(), sb.dir()).await.unwrap()
    }

    /// What `.gitignore` names is left out, said so, and had by asking or by naming it. No git is needed.
    #[tokio::test]
    async fn searches_leave_out_what_gitignore_names_and_say_so() {
        let sb = Sandbox::new("ignored");
        sb.write(".gitignore", "bundles/\n*.log\n!keep.log\nout/*\n");
        sb.write("sub/.ignore", "gen.js\n");
        for f in ["src/a.js", "bundles/min.js", "run.log", "keep.log", "out/o.js", "sub/gen.js", "sub/own.js"] {
            sb.write(f, "needle\n");
        }
        let out = grep(&sb, json!({ "query": "needle" })).await;
        assert_eq!(found(&out), ["keep.log", "src/a.js", "sub/own.js"], "{out}");
        assert!(out.contains("leave out match too") && out.contains("include_ignored"), "{out}");
        let out = glob(&sb, json!({ "pattern": "*.js" })).await;
        assert_eq!(found(&out), ["src/a.js", "sub/own.js"], "{out}");
        assert!(out.contains("leave out match too"), "{out}");

        assert_eq!(found(&grep(&sb, json!({ "query": "needle", "include_ignored": true })).await).len(), 7);
        assert_eq!(found(&glob(&sb, json!({ "pattern": "*.js", "include_ignored": true })).await).len(), 5);
        // Aimed straight at it: the folder, a folder whose contents are named, and one file.
        for (path, hit) in [("bundles", "min.js"), ("out", "o.js"), ("run.log", "run.log"), ("sub/gen.js", "gen.js")] {
            let out = grep(&sb, json!({ "query": "needle", "path": path })).await;
            assert_eq!(found(&out), [hit], "{path}: {out}");
        }
        // A folder inside the project still has the project's rules.
        let out = grep(&sb, json!({ "query": "needle", "path": "sub" })).await;
        assert_eq!(found(&out), ["own.js"], "{out}");
        // Nothing left out would match, so nothing is said.
        let out = grep(&sb, json!({ "query": "zzz" })).await;
        assert!(!out.contains("include_ignored"), "{out}");
    }

    /// A `*` of the project's own, a venv that ignores itself, and ignore files above the project.
    #[tokio::test]
    async fn ignore_rules_never_leave_a_search_with_nothing_to_look_at() {
        let sb = Sandbox::new("star");
        sb.write(".gitignore", "*\n");
        sb.write("a.txt", "needle\n");
        assert_eq!(found(&grep(&sb, json!({ "query": "needle" })).await), ["a.txt"]);

        let sb = Sandbox::new("venv");
        sb.write("app/a.py", "needle\n");
        sb.write("snake_house/.gitignore", "*\n");
        sb.write("snake_house/lib/x.py", "needle\n");
        assert_eq!(found(&grep(&sb, json!({ "query": "needle" })).await), ["app/a.py"]);
        assert_eq!(found(&grep(&sb, json!({ "query": "needle", "path": "snake_house" })).await), ["lib/x.py"]);

        let sb = Sandbox::new("above");
        sb.write(".gitignore", "*.py\n");
        sb.write("proj/a.py", "needle\n");
        sb.write("proj/b.txt", "needle\n");
        let dir = sb.root.join("proj").to_string_lossy().into_owned();
        let out = search_file_text(&json!({ "query": "needle" }), &json!({}), Some(&dir)).await.unwrap();
        assert_eq!(found(&out), ["a.py", "b.txt"], "{out}");
    }

    #[tokio::test]
    async fn list_dir_does_not_open_dependency_folders() {
        let sb = Sandbox::new("listdeps");
        sb.write("node_modules/dep/index.js", "x");
        sb.write("src/a.js", "x");
        let out = list_directory(&json!({ "path": "." }), &sb.zone_config(), sb.dir()).await.unwrap();
        assert!(out.contains("a.js") && !out.contains("\"dep\""), "{out}");
        let out = list_directory(&json!({ "path": "node_modules" }), &sb.zone_config(), sb.dir()).await.unwrap();
        assert!(out.contains("index.js"), "{out}");
    }

    /// A cut result says so and how to get the rest, and is the same files every time.
    #[tokio::test]
    async fn a_cut_search_says_how_to_get_the_rest() {
        let sb = Sandbox::new("cutsearch");
        for f in ["z.txt", "b/c.txt", "a.txt", "m/n.txt"] {
            sb.write(f, "needle\n");
        }
        let out = glob(&sb, json!({ "pattern": "*.txt", "max_results": 2 })).await;
        assert_eq!(found(&out), ["a.txt", "b/c.txt"], "{out}");
        assert!(out.contains("4 files match") && out.contains("max_results"), "{out}");
        let out = grep(&sb, json!({ "query": "needle", "max_results": 2 })).await;
        assert_eq!(found(&out), ["a.txt", "b/c.txt"], "{out}");
        assert!(out.contains("Stopped at 2 matches"), "{out}");
    }

    /// A minified file is one line: what comes back has the match in it. A file too big to search is counted.
    #[tokio::test]
    async fn a_long_line_is_cut_around_the_match() {
        let sb = Sandbox::new("minified");
        sb.write("min.js", &format!("{}needle{}", "é;".repeat(2000), ";b".repeat(2000)));
        sb.write("big.txt", &"x\n".repeat(1_100_000));
        let out = grep(&sb, json!({ "query": "needle" })).await;
        let v: Value = serde_json::from_str(&out).unwrap();
        let text = v["matches"][0]["text"].as_str().unwrap();
        assert!(text.contains("needle") && text.chars().count() == 302, "{text}");
        assert!(out.contains("1 files over 2 MB"), "{out}");
    }
}
