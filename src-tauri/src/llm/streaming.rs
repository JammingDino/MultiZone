use crate::error::AppResult;
use crate::llm::client::LlmStream;
use crate::llm::responses::{Dialect, Translator};
use crate::llm::thinking::InText;
use crate::llm::types::{FunctionCall, Replay, StreamChunk, StreamToolCall, ToolCall, Usage};
use eventsource_stream::{Event, Eventsource};
use futures_util::StreamExt;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Aggregated state produced from streaming a single completion.
#[derive(Debug, Default)]
pub struct StreamAggregate {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish_reason: Option<String>,
    /// True if the caller signalled cancellation mid-stream.
    pub cancelled: bool,
    /// Set when the transport failed part-way through — the provider hung up,
    /// the socket died, a chunk would not decode.
    ///
    /// A sibling of `cancelled` rather than an `Err` return, and deliberately:
    /// both mean "the stream stopped before the model was finished", and the
    /// half-answer that already arrived is worth exactly as much in either case.
    /// Returning `Err` discarded it, so a dropped connection silently threw away
    /// text the user had already watched appear, while pressing stop kept it.
    /// The caller decides what a partial is worth; this type's job is to still
    /// have it.
    pub error: Option<String>,
    /// `error` is the provider's own answer (an error frame, a CLI's failed
    /// result), not a broken connection: "Not logged in" is not a dropped line.
    pub error_reported: bool,
    /// The provider's own token counts, when it sent them. Arrives in a final
    /// chunk with no choices, after the last content delta — so a stream the
    /// user cancelled generally ends before it, and the caller falls back to the
    /// local estimate for that step.
    pub usage: Option<Usage>,
    /// Set when the reply guard cut this reply off (0.23.3): fake tool calls
    /// written as text, or the reply repeating itself. The stream is dropped at
    /// that point, which for a CLI zone also ends the CLI's process.
    pub runaway: Option<crate::llm::runaway::Runaway>,
}

/// Callback signatures: invoked for each meaningful stream event.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    Token {
        delta: String,
    },
    ThinkingToken {
        delta: String,
    },
    ToolCallStart {
        index: usize,
        name: String,
        id: String,
    },
    ToolCallDeltaArgs {
        index: usize,
        delta: String,
    },
    Done {
        finish_reason: Option<String>,
    },
    Error {
        message: String,
    },
}

/// `s` as (what can go out now, the last `hold` bytes that may be the start of a tag), cut between characters:
/// cutting inside an "é" panicked, which lost the answer and left the chat running for good.
fn split_safe(s: &str, hold: usize) -> (&str, &str) {
    let mut at = s.len().saturating_sub(hold);
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    s.split_at(at)
}

/// A server that does not stream answers the whole reply as one JSON body: the same reply as a stream's only
/// chunk. Other JSON (`{"error": …}`) stays as it is, for the reader to report.
fn whole_reply(body: &[u8]) -> Option<Event> {
    let mut v: serde_json::Value = serde_json::from_slice(body).ok()?;
    for choice in v.get_mut("choices").and_then(|c| c.as_array_mut()).into_iter().flatten() {
        let Some(mut message) = choice.get_mut("message").map(|m| m.take()) else { continue };
        for (i, call) in message.get_mut("tool_calls").and_then(|c| c.as_array_mut()).into_iter().flatten().enumerate() {
            call["index"] = i.into();
        }
        choice["delta"] = message;
    }
    Some(Event { data: v.to_string(), ..Default::default() })
}

/// Stateful parser that splits inline `<think>…</think>` blocks out of the
/// content token stream. Used for models (e.g. Gemma) that embed thinking in
/// the normal content field rather than a dedicated `reasoning_content` field.
struct InlineThinkParser {
    in_think: bool,
    /// Bytes that might be the start of an opening or closing tag.
    pending: String,
}

impl InlineThinkParser {
    fn new() -> Self {
        Self {
            in_think: false,
            pending: String::new(),
        }
    }

    /// Feed a new text delta; emits to `on_event` and accumulates into `agg`.
    fn push<F>(&mut self, text: &str, agg: &mut StreamAggregate, on_event: &mut F)
    where
        F: FnMut(StreamEvent),
    {
        self.pending.push_str(text);
        self.drain(agg, on_event);
    }

    /// Call after the stream ends to flush any remaining buffered text.
    fn flush<F>(&mut self, agg: &mut StreamAggregate, on_event: &mut F)
    where
        F: FnMut(StreamEvent),
    {
        if !self.pending.is_empty() {
            let text = std::mem::take(&mut self.pending);
            if self.in_think {
                agg.reasoning.push_str(&text);
                on_event(StreamEvent::ThinkingToken { delta: text });
            } else {
                agg.content.push_str(&text);
                on_event(StreamEvent::Token { delta: text });
            }
        }
    }

    fn drain<F>(&mut self, agg: &mut StreamAggregate, on_event: &mut F)
    where
        F: FnMut(StreamEvent),
    {
        const OPEN: &str = "<think>";
        const CLOSE: &str = "</think>";

        loop {
            if !self.in_think {
                // Thinking comes before the answer. Once that has begun, a `<think>` is one the answer talks about.
                let begun = !agg.content.trim_start().is_empty();
                let tag = self.pending.find(OPEN).filter(|&at| !begun && self.pending[..at].trim().is_empty());
                if let Some(pos) = tag {
                    if pos > 0 {
                        let before = self.pending[..pos].to_string();
                        agg.content.push_str(&before);
                        on_event(StreamEvent::Token { delta: before });
                    }
                    self.pending = self.pending[pos + OPEN.len()..].to_string();
                    self.in_think = true;
                } else {
                    // Emit all but the last (tag_len - 1) bytes — they might be
                    // the start of a tag that spans chunk boundaries.
                    let (out, rest) = split_safe(&self.pending, if begun { 0 } else { OPEN.len() - 1 });
                    if !out.is_empty() {
                        let (emit, rest) = (out.to_string(), rest.to_string());
                        agg.content.push_str(&emit);
                        on_event(StreamEvent::Token { delta: emit });
                        self.pending = rest;
                    }
                    break;
                }
            } else {
                if let Some(pos) = self.pending.find(CLOSE) {
                    if pos > 0 {
                        let think = self.pending[..pos].to_string();
                        agg.reasoning.push_str(&think);
                        on_event(StreamEvent::ThinkingToken { delta: think });
                    }
                    self.pending = self.pending[pos + CLOSE.len()..].to_string();
                    self.in_think = false;
                } else {
                    let (out, rest) = split_safe(&self.pending, CLOSE.len() - 1);
                    if !out.is_empty() {
                        let (think, rest) = (out.to_string(), rest.to_string());
                        agg.reasoning.push_str(&think);
                        on_event(StreamEvent::ThinkingToken { delta: think });
                        self.pending = rest;
                    }
                    break;
                }
            }
        }
    }
}

/// How long a server may say nothing at all. Any byte counts as a sign of life, a keep-alive too.
#[derive(Clone)]
pub struct Quiet {
    heard: Arc<std::sync::Mutex<std::time::Instant>>,
    most: Option<std::time::Duration>,
    far: bool,
    slept: Arc<AtomicBool>,
}

/// After this long asleep a server out on the internet has given the connection up, and often nothing says so: this computer's
/// own side is up again, on another network perhaps. What is still alive is heard within [`AFTER_SLEEP`].
const LONG_SLEEP: std::time::Duration = std::time::Duration::from_secs(5 * 60);
const AFTER_SLEEP: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 600 } else { 30_000 });

impl Quiet {
    pub fn new(most: Option<std::time::Duration>) -> Self {
        Quiet { heard: Arc::new(std::sync::Mutex::new(std::time::Instant::now())), most, far: false, slept: Default::default() }
    }

    /// A provider on the internet: its silence after a sleep is the end of it, whoever watches.
    pub fn far(self, far: bool) -> Self {
        Quiet { far, ..self }
    }

    pub fn heard(&self) {
        *self.heard.lock().unwrap() = std::time::Instant::now();
    }

    /// Resolves once it has been silent for too long; never where there is no limit. Time asleep is nobody's silence.
    pub async fn too_long(&self) {
        use crate::util::clock::Moment;
        if !self.far && self.most.is_none() {
            return std::future::pending().await;
        }
        let step = std::time::Duration::from_millis(if cfg!(test) { 50 } else { 5_000 });
        let (mut last, mut slept, mut silent) = (*self.heard.lock().unwrap(), false, std::time::Duration::ZERO);
        loop {
            let most = if slept { AFTER_SLEEP.min(self.most.unwrap_or(AFTER_SLEEP)) } else { self.most.unwrap_or(std::time::Duration::MAX) };
            let left = most.saturating_sub(silent);
            if left.is_zero() {
                self.slept.store(slept, Ordering::Relaxed);
                return;
            }
            let (began, wait) = (Moment::now(), left.min(step));
            tokio::time::sleep(wait).await;
            silent += wait;
            let heard = *self.heard.lock().unwrap();
            if self.far && Moment::now().duration_since(began) > LONG_SLEEP {
                // A word heard since may have lain here all along.
                (last, slept, silent) = (heard, true, std::time::Duration::ZERO);
            } else if heard != last {
                (last, slept, silent) = (heard, false, heard.elapsed().min(wait));
            }
        }
    }

    /// Reads as an outage (`transient_message`).
    pub fn message(&self) -> String {
        if self.slept.load(Ordering::Relaxed) {
            return "the connection was lost while the computer slept".into();
        }
        let minutes = self.most.map_or(0, |m| ((m.as_secs() + 30) / 60).max(1));
        format!("timed out: nothing arrived for {minutes} minute{}", if minutes == 1 { "" } else { "s" })
    }
}

/// Is the model on the user's own machines? One on Tailscale is.
pub fn own_server(base_url: &str) -> bool {
    crate::llm::thinking::is_local_server(base_url) || crate::brain::is_local(base_url)
}

/// The limit for a run nobody watches. A server on the user's own machine sends nothing while it reads the prompt,
/// so a long one gets the time a slow computer needs for it (50 tokens a second) on top.
pub fn silence_limit(minutes: Option<f64>, local: bool, prompt_tokens: u64) -> Option<std::time::Duration> {
    let minutes = minutes.unwrap_or(10.0).clamp(0.0, 240.0);
    (minutes > 0.0).then(|| std::time::Duration::from_secs_f64(minutes * 60.0 + if local { prompt_tokens as f64 / 50.0 } else { 0.0 }))
}

/// Resolves once `cancel` is set. Polled rather than notified because the flag
/// is a plain `AtomicBool` shared with every caller that already holds one;
/// a tenth of a second is below what anyone pressing Stop can notice.
/// Every wait looks at the same tenths, so many chats writing at once wake the computer ten times a second, not ten each.
pub async fn until_cancelled(cancel: &AtomicBool) {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    while !cancel.load(Ordering::Relaxed) {
        let past = START.elapsed().as_millis() as u64 % 100;
        tokio::time::sleep(std::time::Duration::from_millis(100 - past)).await;
    }
}

/// `wait`, or `None` once `cancel` is set. Set already: `wait` isn't started.
pub async fn or_stopped<T>(cancel: &AtomicBool, wait: impl std::future::Future<Output = T>) -> Option<T> {
    tokio::select! {
        biased;
        _ = until_cancelled(cancel) => None,
        r = wait => Some(r),
    }
}

/// How long a stopped turn has to save what it wrote and end by itself.
pub const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// Run a turn to its end; once stopped, for [`STOP_GRACE`] more at most. `None`: it was still waiting on something then,
/// and was left. In a task of its own, because a read the disk never answers holds its whole task, a check for Stop in it
/// included.
pub async fn end_when_stopped<T: Send + 'static>(
    cancel: &AtomicBool,
    turn: impl std::future::Future<Output = T> + Send + 'static,
) -> Option<Result<T, tokio::task::JoinError>> {
    let mut task = tokio::task::JoinSet::new(); // ends its task when dropped
    task.spawn(turn);
    let left = async {
        until_cancelled(cancel).await;
        tokio::time::sleep(STOP_GRACE).await;
    };
    tokio::select! {
        r = task.join_next() => return r,
        _ = left => {}
    }
    task.abort_all();
    // Its child processes end with it; one that holds its thread can't be waited for.
    let _ = tokio::time::timeout(std::time::Duration::from_millis(100), task.join_next()).await;
    None
}

pub async fn consume_stream<F>(
    stream: LlmStream,
    cancel: Arc<AtomicBool>,
    in_text: InText,
    reply_guard: bool,
    mut on_event: F,
) -> AppResult<StreamAggregate>
where
    F: FnMut(StreamEvent),
{
    let mut agg = StreamAggregate::default();
    let mut tool_acc: HashMap<usize, Slot> = HashMap::new();
    let mut think_parser = if in_text != InText::Nothing {
        Some(InlineThinkParser::new())
    } else {
        None
    };
    // A Responses stream is read through a translator that turns its events
    // into the chunks below; a chat stream is the chunks themselves.
    let mut translator = (stream.dialect == Dialect::Responses).then(Translator::default);
    let mut guard = reply_guard.then(crate::llm::runaway::ReplyGuard::default);

    // Kept only for a reply that calls itself JSON: it may not be a stream at all (see `whole_reply`).
    let json = stream.dialect == Dialect::ChatCompletions
        && stream.response.headers().get(reqwest::header::CONTENT_TYPE).is_some_and(|t| t.as_bytes().starts_with(b"application/json"));
    let body = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = body.clone();
    let (quiet, heard) = (stream.quiet.clone(), stream.quiet);
    heard.heard();
    let bytes = stream.response.bytes_stream().inspect(move |b| {
        heard.heard();
        if let (true, Ok(b)) = (json, b) {
            seen.lock().unwrap().extend_from_slice(b);
        }
    });
    let mut stream = bytes.eventsource();
    let mut finished = false;
    let silent = quiet.too_long(); // one for the whole answer: it notices a sleep only while it runs
    tokio::pin!(silent);

    loop {
        // Raced against the stop flag rather than checked after each chunk: a
        // server still prefilling a long prompt sends nothing for minutes, and
        // a check that only runs when a chunk arrives never runs (0.18).
        let event = tokio::select! {
            ev = stream.next() => ev,
            _ = until_cancelled(&cancel) => None,
            _ = &mut silent => {
                agg.error = Some(quiet.message());
                break;
            }
        };
        // Quitting saves the answer as far as it has come: nothing more is added to it.
        crate::util::children::hold_if_quitting().await;
        if cancel.load(Ordering::Relaxed) {
            agg.cancelled = true;
            break;
        }
        let event = event.or_else(|| {
            let whole = whole_reply(&std::mem::take(&mut *body.lock().unwrap())).filter(|_| !finished)?;
            finished = true;
            Some(Ok(whole))
        });
        let Some(event) = event else { break };
        match event {
            Ok(ev) => {
                let data = ev.data;
                if data == "[DONE]" {
                    finished = true;
                    break;
                }
                if data.is_empty() {
                    continue;
                }
                // A failure reported inside the stream — a usage limit, a
                // gateway error — with its own words, rather than whatever a
                // broken connection would have said instead (0.19.2).
                if let Some(message) = crate::llm::cli::stream_error(&data) {
                    on_event(StreamEvent::Error { message: message.clone() });
                    agg.error = Some(message);
                    agg.error_reported = true;
                    break;
                }
                let chunks: Vec<StreamChunk> = match &mut translator {
                    Some(t) => match serde_json::from_str::<serde_json::Value>(&data) {
                        Ok(v) => match t.translate(&v) {
                            Ok(chunks) => chunks,
                            Err(message) => {
                                on_event(StreamEvent::Error {
                                    message: message.clone(),
                                });
                                agg.error = Some(message);
                                agg.error_reported = true;
                                break;
                            }
                        },
                        Err(e) => {
                            tracing::debug!(
                                "skipping unparsable responses event: {e}; data: {data}"
                            );
                            continue;
                        }
                    },
                    None => match crate::llm::types::lenient::<StreamChunk>(&data) {
                        Ok(c) => vec![c],
                        Err(e) => {
                            // Skipping the chunk is right — one unparsable frame
                            // shouldn't kill a working stream, and some providers
                            // interleave keep-alives and non-standard events. But a
                            // provider whose every frame we drop looks exactly like
                            // a model that answered with silence, so leave a trace.
                            tracing::debug!("skipping unparsable stream chunk: {e}; data: {data}");
                            continue;
                        }
                    },
                };
                for chunk in chunks {
                    // Providers disagree about where the usage block rides: most
                    // send it alone in a final chunk, some attach it to the chunk
                    // carrying `finish_reason`. Taking the last non-empty one either
                    // way — and never letting an empty block overwrite a real one.
                    if let Some(u) = chunk.usage {
                        if !u.is_empty() {
                            agg.usage = Some(u);
                        }
                    }
                    for choice in chunk.choices {
                        if let Some(reason) = choice.finish_reason.as_ref().filter(|r| !r.is_empty()) {
                            agg.finish_reason = Some(reason.clone());
                            finished = true;
                        }
                        let thinking = choice
                            .delta
                            .reasoning_content
                            .as_deref()
                            .filter(|t| !t.is_empty())
                            .or(choice.delta.reasoning.as_deref());
                        if let Some(text) = thinking {
                            if !text.is_empty() {
                                agg.reasoning.push_str(text);
                                on_event(StreamEvent::ThinkingToken {
                                    delta: text.to_string(),
                                });
                            }
                        }
                        if let Some(text) = &choice.delta.content {
                            if !text.is_empty() {
                                if let Some(parser) = &mut think_parser {
                                    parser.push(text, &mut agg, &mut on_event);
                                } else {
                                    agg.content.push_str(text);
                                    on_event(StreamEvent::Token {
                                        delta: text.clone(),
                                    });
                                }
                            }
                        }
                        if let Some(deltas) = choice.delta.tool_calls {
                            for d in deltas {
                                apply_tool_call_delta(&mut tool_acc, d, &mut on_event);
                            }
                        }
                    }
                }
                if let Some(g) = &mut guard {
                    let v = g.check(&agg.content, !tool_acc.is_empty(), false);
                    if v.is_some() {
                        agg.runaway = Some(v);
                        break;
                    }
                }
            }
            // All of the answer had come: how the connection ended after it says nothing about it.
            Err(_) if finished => break,
            Err(e) => {
                // Break rather than return: the flush and flatten below still
                // run, so whatever arrived before the failure — text, reasoning,
                // half-accumulated tool calls — reaches the caller intact.
                on_event(StreamEvent::Error {
                    message: e.to_string(),
                });
                agg.error = Some(e.to_string());
                break;
            }
        }
    }

    // Every server ends a reply with a finish reason, `[DONE]` or both. One that just stops was cut off (a proxy or
    // the server went away without breaking the connection), and half an answer must not pass for a whole one.
    let said = !agg.content.is_empty() || !agg.reasoning.is_empty() || !tool_acc.is_empty() || think_parser.as_ref().is_some_and(|p| p.in_think || !p.pending.is_empty());
    if said && !finished && !agg.cancelled && agg.error.is_none() && agg.runaway.is_none() {
        let message = "the connection closed before the answer was finished".to_string();
        on_event(StreamEvent::Error { message: message.clone() });
        agg.error = Some(message);
    }

    // Flush any buffered tag fragments from the inline-think parser.
    if let Some(parser) = &mut think_parser {
        parser.flush(&mut agg, &mut on_event);
        // Its start may never come. The page has shown it as the answer until now, and takes what is saved.
        if in_text == InText::TagsAndUnopened && agg.reasoning.is_empty() {
            if let Some((thought, answer)) = crate::llm::thinking::split_unopened(&agg.content) {
                (agg.reasoning, agg.content) = (thought.trim().to_string(), answer.trim_start().to_string());
            }
        }
    }

    // A reply that ended on its own is judged whole: a lone fake call counts there.
    if let Some(g) = &mut guard {
        if agg.runaway.is_none() && !agg.cancelled && agg.error.is_none() {
            let v = g.check(&agg.content, !tool_acc.is_empty(), true);
            agg.runaway = v.is_some().then_some(v);
        }
    }

    agg.tool_calls = calls_of(tool_acc);

    on_event(StreamEvent::Done {
        finish_reason: agg.finish_reason.clone(),
    });
    Ok(agg)
}

/// A call as it comes in.
struct Slot {
    call: ToolCall,
    /// The number it was sent under, which may be another's too.
    index: usize,
    /// It opened as a whole call before it did, without arguments: another call of that tool, or that one said again. Its
    /// arguments tell; until they come nobody hears of it.
    maybe: bool,
    /// It began with arguments and no name.
    unnamed: bool,
}

/// The calls of a reply that has ended, in the order of their numbers.
fn calls_of(acc: HashMap<usize, Slot>) -> Vec<ToolCall> {
    let mut slots: Vec<(usize, Slot)> = acc.into_iter().filter(|(_, s)| !s.maybe).collect(); // no arguments followed: said again
    slots.sort_by_key(|(k, s)| (s.index, *k));
    slots.into_iter().map(|(_, s)| s.call).collect()
}

/// A call's arguments, or a piece of them, that are all there.
fn whole(args: &str) -> bool {
    args.trim_end().ends_with('}') && serde_json::from_str::<serde::de::IgnoredAny>(args).is_ok()
}

/// Which call a delta belongs to, and whether that is a new one only [`Slot::maybe`]; `None`: one that is there whole, said
/// again. Its index says so, except from a server that sends none (Gemini's endpoint) or 0 for every call (Ollama, for some
/// models). There another id begins the next call, and so does a name after a call that is whole, whatever its id: a server
/// may give every call the same one, or none. Nothing is ever put behind arguments that are whole.
fn slot_of(acc: &HashMap<usize, Slot>, d: &StreamToolCall) -> Option<(usize, bool)> {
    let name = d.function.as_ref().and_then(|f| f.name.as_deref()).filter(|n| !n.is_empty());
    let args = d.function.as_ref().and_then(|f| f.arguments.as_deref()).unwrap_or_default().trim();
    let id = d.id.as_deref().filter(|i| !i.is_empty());
    let under = |s: &Slot| d.index.is_none_or(|i| s.index == i);
    let with_id = |s: &Slot| id.is_some_and(|id| s.call.id == id);
    let last = |f: &dyn Fn(&Slot) -> bool| acc.iter().filter(|(_, s)| f(s)).max_by_key(|(k, _)| **k).map(|(k, s)| (*k, s));
    let newest = last(&|_| true);
    let next = (d.index.filter(|i| !acc.contains_key(i)).unwrap_or_else(|| newest.map_or(0, |(k, _)| k + 1)), false);
    let found = last(&|s| under(s) && with_id(s)).or_else(|| last(&under).map(|u| last(&with_id).unwrap_or(u)));
    let (Some((at, open)), Some((newest, newer))) = (found, newest) else { return Some(next) };
    let (here, had) = (Some((at, false)), open.call.function.arguments.trim());
    let another_id = id.is_some_and(|id| !open.call.id.is_empty() && open.call.id != id);

    let Some(name) = name else {
        // Of a server that sends the arguments before the name, these begin the next call.
        let first = acc.values().any(|s| s.unnamed);
        if args.is_empty() || !whole(had) && !(first && (open.maybe || another_id)) {
            return here;
        }
        // The rest of a call that got a slot of its own, still sent under the number of the first.
        if !whole(&newer.call.function.arguments) && !newer.maybe && !another_id && id.is_none_or(|id| newer.call.id == id) {
            return Some((newest, false));
        }
        return if another_id { Some(next) } else if had == args { None } else if had == "{}" && !first { here } else { Some(next) };
    };
    if open.call.function.name.is_empty() && (args.is_empty() || !whole(had) || had == args || had == "{}") {
        return here;
    }
    if another_id {
        return Some(next);
    }
    // Nothing but its name says which call it is.
    let bare = d.index.is_none() && id.is_none();
    let before = |same_args: bool| {
        !bare && acc.iter().any(|(k, s)| {
            let f = &s.call.function;
            (*k == at || under(s)) && (id.is_none() || s.call.id.is_empty() || with_id(s)) && f.name == name && whole(&f.arguments) && (!same_args || f.arguments.trim() == args)
        })
    };
    if (open.maybe || whole(had)) && !args.is_empty() && before(true) {
        return None;
    }
    if whole(had) {
        return Some((next.0, args.is_empty() && before(false)));
    }
    // Its name with every piece, or its name in pieces.
    let goes_on = if bare { open.call.function.name == name && !(had.is_empty() && args.is_empty()) } else { !open.maybe || open.call.function.name == name };
    if goes_on { here } else { Some(next) }
}

fn apply_tool_call_delta<F>(
    acc: &mut HashMap<usize, Slot>,
    delta: StreamToolCall,
    on_event: &mut F,
) where
    F: FnMut(StreamEvent),
{
    let Some((idx, maybe)) = slot_of(acc, &delta) else { return };
    // `ToolCallStart` opens the UI block that the arg deltas then fill in, so it
    // has to be announced the moment this index first appears — NOT only once a
    // function name has arrived. Providers disagree about what the opening delta
    // carries: some send `{id, function:{name}}` and then args-only deltas,
    // others open with args and name the function later, or fragment the name
    // across chunks. Gating the start on a non-empty name meant the whole
    // build-up was dropped on the floor for the latter group, which is why tool
    // calls appeared to stream on some models and to materialise fully-formed on
    // others.
    let mut is_new = !acc.contains_key(&idx);
    let slot = acc.entry(idx).or_insert_with(|| Slot {
        call: ToolCall {
            id: String::new(),
            call_type: "function".to_string(),
            function: FunctionCall {
                name: String::new(),
                arguments: String::new(),
            },
            replay: None,
        },
        index: delta.index.unwrap_or(idx),
        maybe,
        unnamed: delta.function.as_ref().is_some_and(|f| f.name.as_deref().is_none_or(str::is_empty) && f.arguments.as_deref().is_some_and(|a| !a.is_empty())),
    });
    let entry = &mut slot.call;
    let had_name = !entry.function.name.is_empty();

    if let Some(id) = delta.id {
        if entry.id.is_empty() && !id.is_empty() {
            entry.id = id;
        }
    }
    if let Some(t) = delta.call_type {
        entry.call_type = t;
    }

    let signature = delta.extra_content.filter(|e| e.pointer("/google/thought_signature").is_some());
    if let Some(data) = delta.replay.or_else(|| Some(serde_json::json!({ "extra_content": signature? }))) {
        entry.replay = Some(Replay { data, ..Default::default() }); // whose it is, the turn adds
    }

    let mut args_delta = None;
    if let Some(fnd) = delta.function {
        if let Some(name) = fnd.name {
            // The same once more is a server that says it with every piece.
            if name != entry.function.name {
                entry.function.name.push_str(&name);
            }
        }
        if let Some(args) = fnd.arguments {
            if !args.is_empty() {
                // Opened with `{}`, and now come the real ones.
                if !args.trim().is_empty() && whole(&entry.function.arguments) {
                    entry.function.arguments.clear();
                }
                entry.function.arguments.push_str(&args);
                args_delta = Some(args);
            }
        }
    }

    if slot.maybe {
        if entry.function.arguments.trim().is_empty() {
            return;
        }
        (slot.maybe, is_new) = (false, true);
    }

    // Open the block on first sight, and re-announce once the name is known so
    // a block opened as "unnamed" gets labelled. Both are idempotent by index
    // on the receiving end.
    if is_new || (!had_name && !entry.function.name.is_empty()) {
        on_event(StreamEvent::ToolCallStart {
            index: idx,
            name: entry.function.name.clone(),
            id: entry.id.clone(),
        });
    }
    if let Some(delta) = args_delta {
        on_event(StreamEvent::ToolCallDeltaArgs { index: idx, delta });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::types::StreamFunction;

    fn delta(
        index: usize,
        id: Option<&str>,
        name: Option<&str>,
        args: Option<&str>,
    ) -> StreamToolCall {
        StreamToolCall {
            index: Some(index),
            id: id.map(str::to_string),
            call_type: None,
            function: Some(StreamFunction {
                name: name.map(str::to_string),
                arguments: args.map(str::to_string),
            }),
            extra_content: None,
            replay: None,
        }
    }

    /// Replay a provider's delta sequence, returning the events the UI sees.
    fn replay(deltas: Vec<StreamToolCall>) -> (Vec<StreamEvent>, HashMap<usize, ToolCall>) {
        let mut acc = HashMap::new();
        let mut events = Vec::new();
        for d in deltas {
            apply_tool_call_delta(&mut acc, d, &mut |e| events.push(e));
        }
        (events, acc.into_iter().map(|(k, s)| (k, s.call)).collect())
    }

    /// Google's endpoint signs the first of the calls it makes side by side.
    #[test]
    fn a_thought_signature_stays_with_its_call() {
        let calls: Vec<StreamToolCall> = serde_json::from_value(serde_json::json!([
            { "id": "a", "type": "function", "function": { "name": "read", "arguments": "{}" }, "extra_content": { "google": { "thought_signature": "S1" } } },
            { "id": "b", "type": "function", "function": { "name": "read", "arguments": "{}" } },
        ]))
        .unwrap();
        let (_, acc) = replay(calls);
        assert_eq!(acc[&0].replay.as_ref().unwrap().data["extra_content"]["google"]["thought_signature"], "S1");
        assert!(acc[&1].replay.is_none());
        assert!(!serde_json::to_string(&acc[&0]).unwrap().contains("S1"), "not part of the call as it is stored and shown");
    }

    fn streamed_args(events: &[StreamEvent], index: usize) -> String {
        events
            .iter()
            .filter_map(|e| match e {
                StreamEvent::ToolCallDeltaArgs { index: i, delta } if *i == index => {
                    Some(delta.as_str())
                }
                _ => None,
            })
            .collect()
    }

    fn started(events: &[StreamEvent]) -> bool {
        events
            .iter()
            .any(|e| matches!(e, StreamEvent::ToolCallStart { .. }))
    }

    /// What a server that answers `body` as `content_type` and then hangs up is read as.
    async fn answer(content_type: &str, body: &str, inline_think: bool) -> StreamAggregate {
        answer_in(content_type, body, if inline_think { InText::TagsAndUnopened } else { InText::Nothing }).await
    }
    async fn answer_in(content_type: &str, body: &str, in_text: InText) -> StreamAggregate {
        let r = axum::http::Response::builder().header("content-type", content_type).body(body.to_string()).unwrap();
        let s = LlmStream { response: reqwest::Response::from(r), dialect: Dialect::ChatCompletions, quiet: Quiet::new(None) };
        consume_stream(s, Arc::default(), in_text, true, |_| {}).await.unwrap()
    }
    fn chunk(text: &str) -> String {
        format!("data: {}\n\n", serde_json::json!({ "choices": [{ "index": 0, "delta": { "content": text } }] }))
    }

    /// Gemma's thinking is read out of its text: an "é" or a 日 where the text was cut used to panic.
    #[tokio::test]
    async fn inline_thinking_is_split_out_of_any_language() {
        let said = ["<think>réflé", "chir 日本語</think>", "Il a mangé ", "à Québec, déjà ", "日本語のテキスト", "🙂🙂"];
        let body: String = said.iter().map(|t| chunk(t)).collect::<String>() + "data: [DONE]\n\n";
        let agg = answer("text/event-stream", &body, true).await;
        assert_eq!((agg.reasoning.as_str(), agg.content.as_str()), ("réfléchir 日本語", "Il a mangé à Québec, déjà 日本語のテキスト🙂🙂"));
    }

    /// A chat template that opens the block itself: only its end is in what the server passes on.
    #[tokio::test]
    async fn thinking_that_only_ends_is_split_out() {
        let body: String = ["They want a ", "colour.\n</th", "ink>\n\nGreen."].iter().map(|t| chunk(t)).collect::<String>() + "data: [DONE]\n\n";
        let agg = answer("text/event-stream", &body, true).await;
        assert_eq!((agg.reasoning.trim(), agg.content.trim()), ("They want a colour.", "Green."));
        for in_text in [InText::Nothing, InText::Tags] {
            let agg = answer_in("text/event-stream", &body, in_text).await;
            assert_eq!((agg.reasoning.as_str(), agg.content.as_str()), ("", "They want a colour.\n</think>\n\nGreen."), "only where it is looked for");
        }
    }

    #[tokio::test]
    async fn a_think_tag_the_answer_talks_about_is_part_of_it() {
        for said in [vec!["<think>hm</think>", "Wrap it in `<thi", "nk>` first."], vec!["\n<think>hm</think>Wrap it in `<think>` first."]] {
            let body: String = said.iter().map(|t| chunk(t)).collect::<String>() + "data: [DONE]\n\n";
            let agg = answer("text/event-stream", &body, true).await;
            assert_eq!((agg.reasoning.as_str(), agg.content.trim()), ("hm", "Wrap it in `<think>` first."));
        }
    }

    /// Mistral's reasoning models send lists; some servers send null counts, and arguments as the object they are.
    #[tokio::test]
    async fn frames_shaped_another_way_lose_nothing() {
        let frames = [
            r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":[{"type":"thinking","thinking":[{"type":"text","text":"17 times 23"}]}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"content":[{"type":"thinking","thinking":[{"type":"text","text":" is 391."}]},{"type":"text","text":"It is "}]}}]}"#,
            r#"{"choices":[{"index":0,"delta":{"content":"391."}}],"usage":{"prompt_tokens":null,"completion_tokens":null}}"#,
            r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":{"path":"a.txt"}}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":7,"completion_tokens":null}}"#,
        ];
        let body: String = frames.iter().map(|f| format!("data: {f}\n\n")).collect::<String>() + "data: [DONE]\n\n";
        let agg = answer("text/event-stream", &body, false).await;
        assert_eq!((agg.reasoning.as_str(), agg.content.as_str()), ("17 times 23 is 391.", "It is 391."));
        assert_eq!(agg.tool_calls[0].function.arguments, r#"{"path":"a.txt"}"#);
        assert_eq!(agg.usage.unwrap().prompt_tokens, 7);
    }

    #[tokio::test]
    async fn a_reply_that_just_stops_is_not_taken_for_a_whole_one() {
        let agg = answer("text/event-stream", &chunk("Half an"), false).await;
        assert!(agg.content == "Half an" && agg.error.is_some(), "kept, and known to be cut off");
        let done = answer("text/event-stream", &(chunk("All of it") + "data: [DONE]\n\n"), false).await;
        assert!(done.error.is_none());
        let reason = r#"data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#;
        assert!(answer("text/event-stream", &(chunk("All of it") + reason + "\n\n"), false).await.error.is_none());
        let bare = r#"data: {"choices":[{"index":0,"finish_reason":"stop"}]}"#;
        assert!(answer("text/event-stream", &(chunk("All of it") + bare + "\n\n"), false).await.error.is_none(), "an end without an empty delta");
        // Some gateways send every frame with both thinking names and an end, the unused ones empty.
        let blank = r#"data: {"choices":[{"index":0,"delta":{"reasoning_content":"","reasoning":"hm"},"finish_reason":""}]}"#;
        let agg = answer("text/event-stream", &(blank.to_string() + "\n\n" + &chunk("Half an")), false).await;
        assert!(agg.reasoning == "hm" && agg.error.is_some(), "an empty end is no end");
        assert!(answer("text/event-stream", "", false).await.error.is_none(), "nothing at all is an empty reply, told apart later");
    }

    #[test]
    fn an_unattended_run_waits_ten_minutes_and_longer_for_a_local_model_with_a_long_prompt() {
        for own in ["http://100.101.2.3:8000/v1", "http://mini.tail1234.ts.net:1234/v1", "http://localhost:1234/v1", "http://box.lan/v1"] {
            assert!(own_server(own), "{own}");
        }
        assert!(!own_server("https://api.example.com/v1") && !own_server("http://100.200.1.1/v1"));
        let mins = |m, local, t| silence_limit(m, local, t).map(|d| d.as_secs() / 60);
        assert_eq!((mins(None, false, 90_000), mins(None, true, 90_000), mins(Some(0.0), true, 9)), (Some(10), Some(40), None));
        assert!(crate::commands::messages::resume::transient_message(&Quiet::new(silence_limit(Some(240.0), false, 0)).message()), "an outage, so it is tried again");
    }

    /// The lid was closed in the middle of an answer. The connection is dead, and nothing says so.
    #[tokio::test]
    async fn after_a_long_sleep_a_silent_provider_is_given_up_and_a_living_one_is_not() {
        let (ms, secs) = (std::time::Duration::from_millis, std::time::Duration::from_secs);
        // A word, the sleep, `after` (a word that had arrived already, or one that is new), and then nothing or the end.
        let answer = |far: bool, alive: bool| async move {
            let parts = futures_util::stream::unfold(0, move |i| async move {
                let said = match i {
                    0 => chunk("Half"),
                    1 => {
                        tokio::time::sleep(ms(120)).await;
                        crate::util::clock::test::sleep(secs(8 * 3600));
                        chunk(" an")
                    }
                    2 => {
                        tokio::time::sleep(ms(if alive { 250 } else { 2500 })).await;
                        chunk(" answer")
                    }
                    3 => {
                        tokio::time::sleep(ms(1200)).await; // thinking again
                        chunk(".") + "data: [DONE]\n\n"
                    }
                    _ => return None,
                };
                Some((Ok::<_, std::io::Error>(said), i + 1))
            });
            let r = axum::http::Response::builder().header("content-type", "text/event-stream").body(reqwest::Body::wrap_stream(parts)).unwrap();
            let s = LlmStream { response: reqwest::Response::from(r), dialect: Dialect::ChatCompletions, quiet: Quiet::new(None).far(far) };
            let began = tokio::time::Instant::now();
            (consume_stream(s, Default::default(), InText::Nothing, false, |_| {}).await.unwrap(), began.elapsed())
        };
        let (agg, took) = answer(true, false).await;
        assert_eq!(agg.content, "Half an", "what came is kept");
        assert!(crate::commands::messages::resume::transient_message(agg.error.as_deref().unwrap()), "{:?}", agg.error);
        assert!(took < ms(2200), "{took:?}");
        assert_eq!(answer(true, true).await.0.content, "Half an answer.");
        assert_eq!(answer(false, false).await.0.content, "Half an answer.", "a server of the user's own may be reading a long prompt");
    }

    #[tokio::test]
    async fn a_server_that_goes_silent_is_given_up_and_one_that_shows_life_is_not() {
        let ms = std::time::Duration::from_millis;
        // Four keep-alives 60 ms apart, longer together than the limit, then a word, then nothing.
        let parts = futures_util::stream::unfold(0, move |i| async move {
            tokio::time::sleep(if i < 5 { ms(60) } else { ms(60_000) }).await;
            Some((Ok::<_, std::io::Error>(if i < 4 { ": still here\n\n".to_string() } else { chunk("Half") }), i + 1))
        });
        let r = axum::http::Response::builder().header("content-type", "text/event-stream").body(reqwest::Body::wrap_stream(parts)).unwrap();
        let s = LlmStream { response: reqwest::Response::from(r), dialect: Dialect::ChatCompletions, quiet: Quiet::new(Some(ms(200))) };
        let quiet = s.quiet.clone();
        let agg = consume_stream(s, Arc::default(), InText::Nothing, true, |_| {}).await.unwrap();
        assert_eq!(agg.content, "Half");
        // These very words are how a turn knows to ask once more.
        assert!(agg.error == Some(quiet.message()) && quiet.message().contains("timed out") && !agg.cancelled);
    }

    #[tokio::test]
    async fn a_server_that_does_not_stream_is_still_read() {
        let agg = answer("application/json", r#"{"choices":[{"message":{"role":"assistant","content":"The answer."},"finish_reason":"stop"}]}"#, false).await;
        assert_eq!((agg.content.as_str(), agg.error), ("The answer.", None));
        let call = r#"{"choices":[{"message":{"content":null,"tool_calls":[{"id":"a","type":"function","function":{"name":"read","arguments":"{}"}}]}}]}"#;
        assert_eq!(answer("application/json; charset=utf-8", call, false).await.tool_calls[0].function.name, "read");
        assert_eq!(answer("application/json", r#"{"error":{"message":"model is not loaded"}}"#, false).await.error.as_deref(), Some("model is not loaded"));
        // A stream that calls itself JSON is read as the stream it is.
        assert_eq!(answer("application/json", &(chunk("Streamed") + "data: [DONE]\n\n"), false).await.content, "Streamed");
    }

    /// Gemini's endpoint sends no `index`, older Ollama sends 0 for every call: two calls are two calls either way.
    #[tokio::test]
    async fn calls_sent_without_an_index_or_all_under_one_are_kept_apart() {
        let call = |index: serde_json::Value, id: &str, args: &str| {
            let mut c = serde_json::json!({ "id": id, "type": "function", "function": { "name": "read", "arguments": args } });
            if !index.is_null() {
                c["index"] = index;
            }
            format!("data: {}\n\n", serde_json::json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [c] } }] }))
        };
        let end = "data: [DONE]\n\n";
        for (index, ids) in [(serde_json::Value::Null, ["a", "b"]), (serde_json::json!(0), ["a", "b"]), (serde_json::Value::Null, ["", ""])] {
            let body = call(index.clone(), ids[0], r#"{"path":"a"}"#) + &call(index.clone(), ids[1], r#"{"path":"b"}"#) + end;
            let agg = answer("text/event-stream", &body, false).await;
            let args: Vec<&str> = agg.tool_calls.iter().map(|c| c.function.arguments.as_str()).collect();
            assert_eq!(args, [r#"{"path":"a"}"#, r#"{"path":"b"}"#], "index {index}, ids {ids:?}");
        }
        // No index, and the arguments in pieces: they belong to the call that is open.
        let piece = r#"data: {"choices":[{"index":0,"delta":{"tool_calls":[{"function":{"arguments":"\"a\"}"}}]}}]}"#;
        let agg = answer("text/event-stream", &(call(serde_json::Value::Null, "a", r#"{"path":"#) + piece + "\n\n" + end), false).await;
        assert_eq!((agg.tool_calls.len(), agg.tool_calls[0].function.arguments.as_str()), (1, r#"{"path":"a"}"#));
    }

    /// Local servers: no id, one id for every call, a call said again at its end, the pieces of all of them under one number.
    #[tokio::test]
    async fn calls_that_share_an_id_or_have_none_are_kept_apart() {
        type Piece = (Option<u32>, Option<&'static str>, Option<&'static str>, &'static str); // index, id, name, arguments
        const A: &str = r#"{"path":"a"}"#;
        const B: &str = r#"{"path":"b"}"#;
        const C: &str = r#"{"path":"c"}"#;
        let r = Some("read");
        let cases: Vec<(&str, Vec<Piece>, Vec<&str>)> = vec![
            ("one id for three, no index", vec![(None, Some("x"), r, A), (None, Some("x"), r, B), (None, Some("x"), r, C)], vec![A, B, C]),
            ("one id for three, index 0", vec![(Some(0), Some("x"), r, A), (Some(0), Some("x"), r, B), (Some(0), Some("x"), r, C)], vec![A, B, C]),
            ("one id for three, good indexes", vec![(Some(0), Some("x"), r, A), (Some(1), Some("x"), r, B), (Some(2), Some("x"), r, A)], vec![A, B, A]),
            ("empty ids, index 0", vec![(Some(0), Some(""), r, A), (Some(0), Some(""), r, B)], vec![A, B]),
            ("no ids, no index", vec![(None, None, r, A), (None, None, r, A)], vec![A, A]),
            ("no id in the second piece", vec![(None, Some("x"), r, r#"{"path""#), (None, None, None, r#":"a"}"#), (None, Some("y"), r, r#"{"path""#), (None, None, None, r#":"b"}"#)], vec![A, B]),
            ("the same, all under 0", vec![(Some(0), Some("x"), r, r#"{"path""#), (Some(0), None, None, r#":"a"}"#), (Some(0), Some("y"), r, r#"{"path""#), (Some(0), None, None, r#":"b"}"#)], vec![A, B]),
            ("the same, under one id", vec![(Some(0), Some("x"), r, r#"{"path""#), (Some(0), None, None, r#":"a"}"#), (Some(0), Some("x"), r, r#"{"path""#), (Some(0), Some("x"), None, r#":"b"}"#)], vec![A, B]),
            ("the id only in the second piece", vec![(None, None, r, r#"{"path""#), (None, Some("x"), None, r#":"a"}"#)], vec![A]),
            ("name and id with every piece", vec![(Some(0), Some("x"), r, r#"{"path""#), (Some(0), Some("x"), r, r#":"a"}"#)], vec![A]),
            ("name with every piece", vec![(None, None, r, r#"{"path""#), (None, None, r, r#":"a"}"#)], vec![A]),
            ("two whole calls under 0, the last again", vec![(Some(0), Some("x"), r, A), (Some(0), Some("x"), r, B), (Some(0), Some("x"), r, B)], vec![A, B]),
            ("the first of two again at the end", vec![(Some(0), Some("x"), r, A), (Some(1), Some("y"), r, B), (Some(0), Some("x"), r, A)], vec![A, B]),
            ("the whole call again at the end", vec![(Some(0), Some("x"), r, r#"{"path""#), (Some(0), None, None, r#":"a"}"#), (Some(0), Some("x"), r, A), (Some(0), Some("x"), r, "")], vec![A]),
            ("no arguments, sent before the name", vec![(Some(0), Some("x"), None, "{}"), (Some(0), None, r, "")], vec!["{}"]),
            ("the same, without index or id", vec![(None, None, None, "{}"), (None, None, r, "")], vec!["{}"]),
            ("a second call under one id and 0, opened without arguments", vec![(Some(0), Some("x"), r, ""), (Some(0), None, None, A), (Some(0), Some("x"), r, ""), (Some(0), None, None, r#"{"path""#), (Some(0), None, None, r#":"b"}"#)], vec![A, B]),
            ("the same, the first said again before it", vec![(Some(0), Some("x"), r, A), (Some(0), Some("x"), r, ""), (Some(0), Some("x"), r, ""), (Some(0), Some("x"), None, B), (Some(0), Some("x"), r, "")], vec![A, B]),
            ("a second call under one id and 0, its name with every piece", vec![(Some(0), Some("x"), r, A), (Some(0), Some("x"), r, r#"{"path""#), (Some(0), Some("x"), r, r#":"b"}"#)], vec![A, B]),
            ("opened with {}, the real ones after", vec![(Some(0), Some("x"), r, "{}"), (Some(0), None, None, r#"{"path""#), (Some(0), None, None, r#":"a"}"#)], vec![A]),
            ("the arguments again at the end, without the name", vec![(Some(0), Some("x"), r, A), (Some(0), Some("x"), None, A)], vec![A]),
            ("the id in a piece of its own", vec![(Some(0), Some("x"), None, ""), (Some(0), Some("x"), r, ""), (Some(0), Some("x"), None, A), (Some(0), Some("x"), r, ""), (Some(0), Some("x"), None, B)], vec![A, B]),
            ("numbered well after two under 0", vec![(Some(0), None, r, A), (Some(0), None, r, B), (Some(1), None, r, ""), (Some(1), None, None, C)], vec![A, B, C]),
        ];
        for (what, pieces, want) in cases {
            let sent: String = pieces
                .iter()
                .map(|(index, id, name, args)| {
                    let mut c = serde_json::json!({ "function": { "arguments": args } });
                    index.map(|i| c["index"] = i.into());
                    id.map(|i| c["id"] = i.into());
                    name.map(|n| c["function"]["name"] = n.into());
                    format!("data: {}\n\n", serde_json::json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [c] } }] }))
                })
                .collect();
            let agg = answer("text/event-stream", &(sent + "data: [DONE]\n\n"), false).await;
            let got: Vec<(&str, &str)> = agg.tool_calls.iter().map(|c| (c.function.name.as_str(), c.function.arguments.as_str())).collect();
            assert_eq!(got, want.iter().map(|a| ("read", *a)).collect::<Vec<_>>(), "{what}");
        }
        // The same from a server that doesn't stream.
        let call = |args: &str| serde_json::json!({ "id": "x", "type": "function", "function": { "name": "read", "arguments": args } });
        let body = serde_json::json!({ "choices": [{ "message": { "content": null, "tool_calls": [call(A), call(B), call(C)] } }] }).to_string();
        assert_eq!(answer("application/json", &body, false).await.tool_calls.len(), 3);
    }

    /// Calls sent the way servers do, in every mix of it, come out as they went in.
    #[test]
    fn calls_come_out_as_they_went_in_however_they_are_sent() {
        let mut seed = 484u64;
        let mut any = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let tools = ["read", "list", "write_file"];
        for round in 0..20_000 {
            let (index, ids, open, again) = (any(3), any(4), any(4), any(4)); // good, 0, none; own, one, "", none; how a call begins; how it ends
            let (id_always, name_always, side_by_side) = (any(2) == 0, any(2) == 0, any(3) == 0);
            let told_apart = index == 0 || ids == 0;
            // With neither, a call said again is one more.
            let again = if index == 2 && ids > 1 { 0 } else { again };
            let calls: Vec<(&str, String)> = (0..1 + any(4))
                .map(|n| {
                    let n = if told_apart && any(4) == 0 { 0 } else { n }; // the same call twice only where that can be told
                    (tools[any(3)], if n == 0 && any(2) == 0 { "{}".into() } else { format!(r#"{{"path":"é{n}","in":{{"n":[{n}, {{}}]}}}}"#) })
                })
                .collect();
            let mut sent: Vec<Vec<StreamToolCall>> = vec![];
            for (n, (name, args)) in calls.iter().enumerate() {
                let id = [Some(format!("c{n}")), Some("x".into()), Some(String::new()), None][ids].clone();
                let piece = |first: bool, name: Option<&str>, args: &str| {
                    let mut d = delta([n, 0, 0][index], id.as_deref().filter(|_| first || id_always), name, Some(args));
                    d.index = d.index.filter(|_| index < 2);
                    d
                };
                let cut: Vec<char> = args.chars().collect();
                let mut rest: Vec<String> = cut.chunks(1 + any(cut.len())).map(|c| c.iter().collect()).collect();
                let named = Some(*name).filter(|_| name_always);
                let mut out = match open {
                    0 => vec![piece(true, Some(name), "")],
                    1 => vec![piece(true, None, &rest.remove(0)), piece(false, Some(name), "")],
                    2 => vec![piece(true, Some(name), args)],
                    _ => vec![piece(true, Some(name), &rest.remove(0))],
                };
                if open != 2 {
                    out.extend(rest.iter().map(|a| piece(false, named, a)));
                }
                match again {
                    1 => out.push(piece(true, Some(name), args)),
                    2 => out.push(piece(true, Some(name), "")),
                    _ => {}
                }
                sent.push(out);
            }
            let mut order: Vec<StreamToolCall> = vec![];
            if side_by_side && told_apart && (index == 0 || id_always) {
                while let Some(k) = Some(any(sent.len())).filter(|_| sent.iter().any(|s| !s.is_empty())) {
                    if !sent[k].is_empty() { order.push(sent[k].remove(0)); }
                }
            } else {
                order.extend(sent.into_iter().flatten());
            }
            let how = format!("round {round}: {calls:?}\n{}", order.iter().map(|d| format!("{:?} {:?} {:?}\n", d.index, d.id, d.function)).collect::<String>());
            let mut acc = HashMap::new();
            order.into_iter().for_each(|d| apply_tool_call_delta(&mut acc, d, &mut |_| {}));
            let mut got: Vec<(String, String)> = calls_of(acc).into_iter().map(|c| (c.function.name, if c.function.arguments.is_empty() { "{}".into() } else { c.function.arguments })).collect(); // as it is run
            let mut want: Vec<(String, String)> = calls.into_iter().map(|(n, a)| (n.to_string(), a)).collect();
            if index != 0 { got.sort(); want.sort(); } // begun side by side, their order is that of their first pieces
            assert_eq!(got, want, "{how}");
        }
    }

    #[tokio::test]
    async fn a_connection_that_breaks_after_the_end_of_an_answer_has_cut_nothing_off() {
        let reason = r#"data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#;
        let broken = |body: String| async move {
            let parts = futures_util::stream::iter([Ok(body), Err(std::io::Error::other("connection reset"))]);
            let r = axum::http::Response::builder().header("content-type", "text/event-stream").body(reqwest::Body::wrap_stream(parts)).unwrap();
            let s = LlmStream { response: reqwest::Response::from(r), dialect: Dialect::ChatCompletions, quiet: Quiet::new(None) };
            consume_stream(s, Arc::default(), InText::Nothing, true, |_| {}).await.unwrap()
        };
        let whole = broken(chunk("All of it") + reason + "\n\n").await;
        assert_eq!((whole.content.as_str(), whole.error), ("All of it", None));
        assert!(broken(chunk("Half an")).await.error.is_some());
    }

    /// The common shape: id + name up front, then arguments-only deltas.
    #[test]
    fn opens_on_id_and_name_then_streams_args() {
        let (events, acc) = replay(vec![
            delta(0, Some("call_1"), Some("write_file"), None),
            delta(0, None, None, Some("{\"path\":")),
            delta(0, None, None, Some("\"a.rs\"}")),
        ]);
        assert!(started(&events));
        assert_eq!(streamed_args(&events, 0), "{\"path\":\"a.rs\"}");
        assert_eq!(acc[&0].function.name, "write_file");
    }

    /// The shape that used to break: arguments begin before the name is known.
    /// The block must still open, and no argument text may be lost.
    #[test]
    fn opens_before_the_name_is_known() {
        let (events, _) = replay(vec![
            delta(0, Some("call_1"), None, Some("{\"path\":")),
            delta(0, None, Some("write_file"), None),
            delta(0, None, None, Some("\"a.rs\"}")),
        ]);
        assert!(started(&events), "block must open on the first delta");
        assert_eq!(streamed_args(&events, 0), "{\"path\":\"a.rs\"}");

        // Re-announced once the name lands, so the block can be labelled.
        let names: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                StreamEvent::ToolCallStart { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(names, vec!["", "write_file"]);
    }

    /// A provider that never sends an id, only an index and arguments.
    #[test]
    fn opens_without_an_id() {
        let (events, _) = replay(vec![
            delta(0, None, None, Some("{\"a\":1")),
            delta(0, None, None, Some("}")),
        ]);
        assert!(started(&events));
        assert_eq!(streamed_args(&events, 0), "{\"a\":1}");
    }

    /// Parallel tool calls keep their argument streams separate.
    #[test]
    fn keeps_parallel_calls_separate() {
        let (events, acc) = replay(vec![
            delta(0, Some("c0"), Some("read"), None),
            delta(1, Some("c1"), Some("write_file"), None),
            delta(0, None, None, Some("{\"p\":0}")),
            delta(1, None, None, Some("{\"p\":1}")),
        ]);
        assert_eq!(streamed_args(&events, 0), "{\"p\":0}");
        assert_eq!(streamed_args(&events, 1), "{\"p\":1}");
        assert_eq!(acc[&0].function.name, "read");
        assert_eq!(acc[&1].function.name, "write_file");
    }

    /// A name split across chunks announces once, not per fragment.
    #[test]
    fn fragmented_name_announces_once() {
        let (events, acc) = replay(vec![
            delta(0, Some("c0"), Some("write"), None),
            delta(0, None, Some("_file"), None),
            delta(0, None, None, Some("{}")),
        ]);
        let starts = events
            .iter()
            .filter(|e| matches!(e, StreamEvent::ToolCallStart { .. }))
            .count();
        assert_eq!(starts, 1);
        assert_eq!(acc[&0].function.name, "write_file");
    }

    /// Whatever a turn waits on, Stop ends the wait: a request, and a read the disk never answers (it holds the thread, so
    /// nothing inside the turn can look at Stop). One that is saving gets the time for it.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stopped_turn_ends_whatever_it_waits_on() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("never-answers");
        assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success());
        let read = fifo.clone();
        let turns: Vec<(std::pin::Pin<Box<dyn std::future::Future<Output = &'static str> + Send>>, bool)> = vec![
            (Box::pin(std::future::pending()), false),
            (Box::pin(async move { let _ = std::fs::read(read); "read" }), false),
            (Box::pin(async { tokio::time::sleep(std::time::Duration::from_millis(500)).await; "saved" }), true),
        ];
        for (turn, ends) in turns {
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = cancel.clone();
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                stop.store(true, Ordering::Relaxed);
            });
            let t = std::time::Instant::now();
            let r = end_when_stopped(&cancel, turn).await;
            assert_eq!(r.map(|r| r.unwrap()), ends.then_some("saved"));
            assert!(t.elapsed() < STOP_GRACE + std::time::Duration::from_millis(700), "{:?}", t.elapsed());
        }
        drop(std::fs::OpenOptions::new().write(true).open(&fifo)); // let the thread go
        assert!(end_when_stopped(&AtomicBool::new(false), async { panic!("a bug") }).await.unwrap().is_err_and(|e| e.is_panic()));
        let ran = AtomicBool::new(false);
        assert!(or_stopped(&AtomicBool::new(true), async { ran.store(true, Ordering::Relaxed) }).await.is_none());
        assert!(!ran.load(Ordering::Relaxed), "nothing begins after Stop");
    }
}
