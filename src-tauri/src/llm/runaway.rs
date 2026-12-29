//! Loop detection for a runaway turn (0.14.1).
//!
//! The step budget already stops a turn that goes on too long, but it stops it
//! *late* and it stops it silently: a model that calls the same failing command
//! twenty times spends the entire budget, costs twenty requests, and ends with a
//! wrap-up that says nothing about why. A panel of seven agents multiplies that
//! by seven, and a background sub-agent does it where nobody is watching.
//!
//! Three shapes are worth catching, and they are genuinely different:
//!
//! 1. **The repeat.** The same call with the same arguments returning the same
//!    thing, over and over. Usually a model that has stopped reading results.
//! 2. **The stuck error.** The same failure three times running — a missing
//!    binary, a path that does not exist, a permission that will not be granted.
//!    Nothing about a fourth attempt will differ.
//! 3. **The oscillation.** A, B, A, B — the shape a stuck agent takes when it
//!    fixes one thing by breaking another. Neither call repeats *consecutively*,
//!    which is why a naive "same as last time" check never sees it.
//!
//! What counts is the whole triple `(tool, arguments, result)`. Two reads of the
//! same file returning different contents are progress; two reads returning the
//! same bytes are not. Arguments alone would flag a legitimate poll, and results
//! alone would flag two different tools that happen to both return `{}`.
//!
//! Only the *hash* of each triple is kept. A window of tool results is otherwise
//! megabytes of retained memory per turn, for data that is already in the
//! transcript.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};

/// How many recent calls are considered. Long enough to see an oscillation with
/// a couple of unrelated calls mixed in, short enough that four repeats spread
/// across a genuinely varied twenty-step run do not read as a loop.
const WINDOW: usize = 12;
/// Identical triples in the window before the model is warned (9 Dec review):
/// a warning, not a stop, because a local model that re-ran a grep that found
/// nothing usually recovers once told, as it does under Claude Code.
const REPEAT_WARN: usize = 4;
/// Identical triples in the window, after a warning, before the turn is stopped.
const REPEAT_LIMIT: usize = 8;
/// Three calls or more going round (a circle) are told at their third round. Four or more are stopped sooner than after
/// `REPEAT_LIMIT` rounds, which is dozens of calls: in the fourth, once this many calls in a row brought nothing new.
const CIRCLE_WARN: usize = 3;
const CIRCLE_ROUNDS: usize = 4;
const CIRCLE_LIMIT: usize = 15;
/// The same once more while waiting, before the turn is stopped: each look sends, and may bill, the whole chat again.
const WAIT_LIMIT: usize = 40;
/// Consecutive identical failures before the model is warned.
const ERROR_WARN: usize = 3;
/// Consecutive identical failures, after a warning, before the turn is stopped.
const ERROR_LIMIT: usize = 6;
/// Length of an A, B, A, B tail that draws a warning, and the one that stops.
const OSCILLATION_WARN: usize = 4;
const OSCILLATION_LIMIT: usize = 8;
/// Result text quoted back in a warning: enough to recognise, no more.
const WARN_KEEP: usize = 200;
/// Error text kept for the report. Enough to identify the failure, not enough to
/// paste a stack trace into the next request.
const ERROR_KEEP: usize = 400;

/// What the guard concluded after the call it was just shown.
#[derive(Debug, Clone, PartialEq)]
pub enum Runaway {
    None,
    /// The same call, with the same arguments and the same result, `times` times
    /// within the window.
    Repeat { tool: String, times: usize },
    /// Three calls or more going round: no one of them is why, so none is blamed. `tool` is the last.
    Circle { tool: String, calls: usize },
    /// The same failure `times` times in a row.
    StuckError { tool: String, error: String, times: usize },
    /// Two calls alternating: `a`, `b`, `a`, `b`.
    Oscillation { a: String, b: String },
    /// A leader handing work to the same sub-agent over and over inside one
    /// turn. Distinct from a repeat: each message differs, so the triples never
    /// match, and the sub-agent really is doing something each time. What is
    /// wrong is the shape — delegate, read the answer, delegate again, without
    /// the leader ever doing anything with what came back.
    Handoff { subchat: String, times: usize },
    /// One reply writing tool calls out as text (`<invoke name=…>`,
    /// `<function_calls>`) with no real call made: nothing it "called" runs, and a
    /// model that then imagines the results can go on for minutes (0.23.3).
    PseudoCalls { names: Vec<String> },
    /// One reply repeating itself: the same block over and over, or the same
    /// lines making up most of a reply that has grown past a sane size.
    RepeatedText { chars: usize },
}

impl Runaway {
    pub fn is_some(&self) -> bool {
        !matches!(self, Runaway::None)
    }

    /// A short kind, for the session event log.
    pub fn kind(&self) -> &'static str {
        match self {
            Runaway::None => "none",
            Runaway::Repeat { .. } | Runaway::Circle { .. } => "repeat",
            Runaway::StuckError { .. } => "stuck_error",
            Runaway::Oscillation { .. } => "oscillation",
            Runaway::Handoff { .. } => "handoff",
            Runaway::PseudoCalls { .. } => "pseudo_calls",
            Runaway::RepeatedText { .. } => "repeated_text",
        }
    }

    /// The line a person reads in the transcript and the event log.
    pub fn label(&self) -> String {
        match self {
            Runaway::None => String::new(),
            Runaway::Repeat { tool, times } => {
                format!("Stopped: `{tool}` was called {times} times with the same arguments and the same result")
            }
            Runaway::Circle { tool, calls } => {
                format!("Stopped: the same {calls} calls kept going round with the same results (the last was `{tool}`)")
            }
            Runaway::StuckError { tool, times, .. } => {
                format!("Stopped: `{tool}` failed {times} times in a row with the same error")
            }
            Runaway::Oscillation { a, b } => {
                format!("Stopped: `{a}` and `{b}` were alternating without progress")
            }
            Runaway::Handoff { times, .. } => {
                format!("Stopped: work was handed to the same sub-agent {times} times in one turn")
            }
            Runaway::PseudoCalls { names } => format!(
                "Stopped: the reply wrote tool calls as text{} instead of making them, so none of them ran",
                named(names)
            ),
            Runaway::RepeatedText { chars } => {
                format!("Stopped: the reply was repeating itself ({chars} characters)")
            }
        }
    }

    /// What the model is told, on the wrap-up step where it has no tools left.
    ///
    /// It has to state the evidence rather than the verdict. "You are looping"
    /// invites a model to argue or to try the same call once more with a
    /// preamble; "you called X four times with the same arguments and got the
    /// same result each time" leaves it with reporting as the only move.
    pub fn note(&self) -> String {
        let evidence = match self {
            Runaway::None => return String::new(),
            Runaway::Repeat { tool, times } => format!(
                "You have called `{tool}` {times} times with the same arguments and received the \
                 same result every time."
            ),
            Runaway::Circle { tool, calls } => format!(
                "You have kept making the same {calls} calls (the last was `{tool}`), round after round, \
                 and each received the same result every time."
            ),
            Runaway::StuckError { tool, error, times } => format!(
                "`{tool}` has failed {times} times in a row with the same error: {error}"
            ),
            Runaway::Oscillation { a, b } => format!(
                "You have been alternating between `{a}` and `{b}`, returning to each one after \
                 the other, without the results changing."
            ),
            Runaway::Handoff { subchat, times } => format!(
                "You have handed work to the sub-agent `{subchat}` {times} times in this one turn, \
                 without doing anything with what it sent back."
            ),
            Runaway::PseudoCalls { names } => format!(
                "Your last reply wrote tool calls out as text{} (`<invoke>` / `<function_calls>` \
                 markup) instead of calling the tools. Text like that is not a tool call: nothing \
                 ran, and any results you wrote after it were imagined.",
                named(names)
            ),
            Runaway::RepeatedText { chars } => format!(
                "Your last reply repeated the same text over and over until it was cut off at \
                 {chars} characters."
            ),
        };
        format!(
            "{evidence}\n\nThis run has been stopped and your tools have been withdrawn — repeating \
             it cannot produce a different answer. Do not try again. Reply with: what you were \
             trying to do, what actually happened, what you think is blocking it, and what the \
             person reading this should try instead. If part of the task was finished before this, \
             say which part."
        )
    }
}

/// Said once to a reply that wrote tool calls as text, its tools still there. Whether it meant them is the model's to say:
/// such text may be a page or a file it was quoting.
pub const FAKE_CALL_NUDGE: &str = "Your last reply wrote a tool call out as text. Text like that is not a tool call: nothing ran, \
    and any result you wrote after it was imagined. If you meant to use a tool, call it now the proper way, not as text. If you \
    were only quoting or showing it, finish your answer without it.";

/// One observed call, reduced to what the detector needs.
#[derive(Debug, Clone)]
struct Step {
    tool: String,
    /// Hash of `(tool, arguments, result)`.
    triple: u64,
    /// `Some` when the result was an error, holding the (clipped) error text.
    error: Option<String>,
}

/// Delegation calls to one sub-agent, in one turn, before the leader is stopped
/// (0.14.1). Generous on purpose: briefing three specialists and following each
/// one up twice is ordinary leader work, and the panel is the product. Seven is
/// where "coordinating" has become "asking again".
const MAX_HANDOFFS_PER_TURN: usize = 7;

/// The tools that hand work to a sub-agent.
fn delegation_target(tool: &str, arguments: &str) -> Option<String> {
    if !matches!(tool, "spawn_subagent" | "send_subchat_message") {
        return None;
    }
    let args: serde_json::Value = serde_json::from_str(arguments).ok()?;
    // `send_subchat_message` names the subchat; `spawn_subagent` names a zone,
    // which is the right key for it — spawning eight one-shot agents from the
    // same zone in one turn is the same pattern as messaging one eight times.
    let key = args
        .get("subchat_id")
        .or_else(|| args.get("zone"))
        .or_else(|| args.get("zone_id"))
        .and_then(|v| v.as_str())
        .unwrap_or("(unnamed)");
    Some(key.to_string())
}

/// Per-turn state. Created fresh for every turn — a repeat across two turns is
/// the user asking twice, not an agent looping.
///
/// The repeat, stuck-error and oscillation rules warn first: the first time one
/// trips, a note telling the model what it repeated and what came back is
/// queued ([`LoopGuard::take_warnings`]) and the turn goes on. Only a model
/// that keeps going after the warning, to about twice the warning's count, is
/// stopped.
#[derive(Debug, Default)]
pub struct LoopGuard {
    recent: VecDeque<Step>,
    /// Every triple of the turn, and how often each came again since the last one that was new: a circle of any length.
    seen: HashSet<u64>,
    again: HashMap<u64, usize>,
    /// One of those waits.
    waited: bool,
    /// Delegation calls per target this turn.
    handoffs: HashMap<String, usize>,
    /// The patterns already warned about, by key (see each rule).
    warned: HashSet<u64>,
    /// Warnings not yet handed to the loop.
    warnings: Vec<String>,
    /// Failures in a row per tool this turn, for the escalation ladder.
    fail_streak: HashMap<String, usize>,
    /// The turn offers `write`, so the ladder's stop for `edit` can name it as the way out.
    pub write_offered: bool,
}

/// A call that lets time pass: the same result again is what waiting looks like, so it is told once, and
/// stopped only at `WAIT_LIMIT`.
fn waits(tool: &str, arguments: &str) -> bool {
    let says = |words: &[&str]| words.iter().any(|w| arguments.to_lowercase().contains(w));
    match tool {
        "bash" | "wsl_exec" | "execute_code" => says(&["sleep", "timeout /t"]),
        t if t.starts_with("terminal") => says(&["\"wait", "\"until"]),
        t => t.contains("wait"),
    }
}

fn key_of(parts: &[&dyn std::fmt::Debug]) -> u64 {
    let mut h = DefaultHasher::new();
    format!("{parts:?}").hash(&mut h);
    h.finish()
}

impl LoopGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// The warnings queued since the last call, as notes for the model.
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// Warn the first time `key` reaches `warn_at`; stop once it has been warned
    /// and reaches `stop_at`.
    fn trip(&mut self, key: u64, times: usize, warn_at: usize, stop_at: usize, warning: impl FnOnce() -> String, stop: Runaway) -> Option<Runaway> {
        if times < warn_at {
            return None;
        }
        if self.warned.insert(key) {
            self.warnings.push(warning());
            return None;
        }
        (times >= stop_at).then_some(stop)
    }

    /// Record an executed call and say whether the turn should stop.
    ///
    /// `error` carries the failure text when the result was an error — the
    /// caller already classifies that (`tool_usage::result_is_error`), and
    /// re-deriving it here would be a second opinion that can disagree.
    pub fn observe(&mut self, tool: &str, arguments: &str, result: &str, error: bool) -> Runaway {
        let mut hasher = DefaultHasher::new();
        tool.hash(&mut hasher);
        arguments.hash(&mut hasher);
        // Every read and search is numbered on through the turn (`ref`), which made the same result look new each time.
        crate::tools::citations::renumber_refs(result.to_string(), &mut 1).hash(&mut hasher);

        let step = Step {
            tool: tool.to_string(),
            triple: hasher.finish(),
            error: error.then(|| clip(result)),
        };
        let brief = clip_to(result, WARN_KEEP);

        if self.seen.insert(step.triple) {
            self.again.clear();
            self.waited = false;
        } else {
            self.waited |= waits(tool, arguments);
            *self.again.entry(step.triple).or_insert(0) += 1;
        }
        self.recent.push_back(step);
        while self.recent.len() > WINDOW {
            self.recent.pop_front();
        }

        let verdict = self
            .stuck_error()
            .or_else(|| self.repeat(&brief))
            .or_else(|| self.oscillation())
            .or_else(|| self.handoff(tool, arguments))
            .unwrap_or(Runaway::None);
        self.ladder(tool, &brief, error);
        verdict
    }

    /// The per-tool escalation ladder (14 Dec): failures of one tool in a row,
    /// whatever the errors say. First is the plain error; the second adds a hint;
    /// the third tells the model to stop using the tool this turn and report. Each
    /// rung adds something new, since repeating the same correction changes
    /// nothing. Skipped when a rule above already queued a note this step.
    fn ladder(&mut self, tool: &str, brief: &str, failed: bool) {
        if !failed {
            self.fail_streak.remove(tool);
            return;
        }
        let n = self.fail_streak.entry(tool.to_string()).or_insert(0);
        *n += 1;
        let n = *n;
        // The same error again is the stuck-error rule's: it warns at three.
        let same = self.recent.iter().rev().take(2).map(|s| s.error.as_ref()).collect::<Vec<_>>();
        if !self.warnings.is_empty() || (same.len() == 2 && same[0] == same[1]) {
            return;
        }
        let note = match n {
            2 => format!(
                "# `{tool}` failed again\nIt has failed twice in a row (last: {brief}). Before \
                 the next try: read the file or the error again, check the path and the \
                 arguments, or use a different tool for the same job."
            ),
            // Stopping `edit` alone leaves no way to change the file (15 Dec): point to
            // a whole-file rewrite, which has its own ladder.
            3 if tool == "edit" && self.write_offered => format!(
                "# Stop using `edit` this turn\n`edit` has failed three times in a row (last: \
                 {brief}). Do not call it again in this turn. To change the file, `read` it \
                 again for its current contents, then rewrite the whole file with `write`. If \
                 that fails too, say what you were trying to do and what failed."
            ),
            3 => format!(
                "# Stop using `{tool}` this turn\n`{tool}` has failed three times in a row (last: \
                 {brief}). Do not call it again in this turn. Say what you were trying to do and \
                 what failed, and carry on with the rest of the task by other means."
            ),
            _ => return,
        };
        self.warnings.push(note);
    }

    /// The delegation cap. Unlike the other three rules this one is a plain
    /// count rather than a pattern: a leader that keeps re-briefing the same
    /// sub-agent sends a *different* message each time, so nothing repeats and
    /// nothing alternates — and the turn can run its whole budget as two agents
    /// pass the same task back and forth.
    fn handoff(&mut self, tool: &str, arguments: &str) -> Option<Runaway> {
        let target = delegation_target(tool, arguments)?;
        let count = self.handoffs.entry(target.clone()).or_insert(0);
        *count += 1;
        (*count >= MAX_HANDOFFS_PER_TURN).then(|| Runaway::Handoff {
            subchat: target,
            times: *count,
        })
    }

    /// The same failure, consecutively. Checked first: when a call is both
    /// repeating and failing, the error is the more useful thing to report.
    /// Keyed by tool and error text, so the repeat rule can tell this failure
    /// was already warned about and not warn about it twice.
    fn stuck_error(&mut self) -> Option<Runaway> {
        let last = self.recent.back()?;
        let error = last.error.clone()?;
        let tool = last.tool.clone();
        let times = self
            .recent
            .iter()
            .rev()
            .take_while(|s| s.error.as_ref() == Some(&error) && s.tool == tool)
            .count();
        let warning = || format!(
            "# Same error again\n`{tool}` has failed {times} times in a row with the same error: {}\n\
             Trying it the same way again will fail the same way. Read the error and change \
             approach — a different command, path or tool — or, if it cannot work here, say so \
             and carry on with the rest. If the same failure keeps coming back, this turn will be \
             stopped.",
            clip_to(&error, WARN_KEEP)
        );
        let stop = Runaway::StuckError { tool: tool.clone(), error: error.clone(), times };
        self.trip(key_of(&[&"error", &tool, &error]), times, ERROR_WARN, ERROR_LIMIT, warning, stop)
    }

    fn repeat(&mut self, brief: &str) -> Option<Runaway> {
        let last = self.recent.back()?;
        let (triple, tool) = (last.triple, last.tool.clone());
        // A repeated failure the error rule has already warned about.
        let error_warned = last
            .error
            .as_ref()
            .is_some_and(|e| self.warned.contains(&key_of(&[&"error", &tool, e])));
        let lately = self.recent.iter().filter(|s| s.triple == triple).count();
        let times = lately.max(self.again.get(&triple).map_or(0, |n| n + 1));
        if self.waited {
            if times >= REPEAT_WARN && self.warned.insert(key_of(&[&"waits"])) {
                self.warnings.push(format!(
                    "# Nothing has changed yet\nYou have waited and looked {times} times, and it is still the same. If it is \
                     still going, wait longer each time. If it can't be waited for here, say how it stands and what to look at later."
                ));
            }
            return (times >= WAIT_LIMIT).then_some(Runaway::Repeat { tool, times });
        }
        // Three or more going round (two are `oscillation`'s), told of once and not once for each.
        let round = self.again.len();
        // Each as often as the others, so nothing else is going on. A long one may be a list gone through again: one round more.
        let (circle, long) = (round > 2 && self.again.values().all(|n| n + 2 >= times), usize::from(round > WINDOW));
        if round > 2 && times >= if circle { CIRCLE_WARN + long } else { REPEAT_WARN } && self.warned.insert(triple) {
            self.warned.extend(self.again.keys());
            self.warnings.push(format!(
                "# Going round in circles\nYou keep making the same {round} calls (the last was `{tool}`), and each \
                 gives the same result every time. Another round will not change them. Read what they returned, then \
                 do something different, or say what is missing. Going on like this will stop this turn."
            ));
            return None;
        }
        let shown = if brief.trim().is_empty() { "(nothing)".to_string() } else { brief.to_string() };
        let warning = || format!(
            "# Same call, same result\nYou have now made this exact `{tool}` call {times} times, \
             with the same arguments, and got the same result each time: {shown}\n\
             Running it again will return the same thing. Change approach: a different query, \
             pattern, path or command. If what you are looking for is not there, take that as the \
             answer and move on. Repeating the call again and again will stop this turn."
        );
        if error_warned {
            self.warned.insert(triple);
        }
        let stop = if circle { Runaway::Circle { tool: tool.clone(), calls: round } } else { Runaway::Repeat { tool: tool.clone(), times } };
        let enough = circle && round > 3 && times >= CIRCLE_ROUNDS + long && self.again.values().sum::<usize>() >= CIRCLE_LIMIT;
        self.trip(triple, times, REPEAT_WARN, if enough { times } else { REPEAT_LIMIT }, warning, stop)
    }

    /// A, B, A, B at the end of the window: warned at four, stopped at eight.
    /// Requires the two triples to differ, or this would fire on a plain repeat
    /// the other rule already owns.
    fn oscillation(&mut self) -> Option<Runaway> {
        let s: Vec<&Step> = self.recent.iter().rev().collect();
        if self.waited || s.len() < 4 || s[0].triple == s[1].triple {
            return None;
        }
        let len = 2 + (2..s.len()).take_while(|&i| s[i].triple == s[i - 2].triple).count();
        let (a, b) = (s[1].tool.clone(), s[0].tool.clone());
        let key = key_of(&[&"osc", &s[0].triple.min(s[1].triple), &s[0].triple.max(s[1].triple)]);
        let warning = || format!(
            "# Going back and forth\nYou have been alternating between `{a}` and `{b}`, getting \
             the same results each time round. Doing it again will not change them. Stop and \
             rethink: read the last results closely, then try something different. Going round \
             the same loop again will stop this turn."
        );
        let stop = Runaway::Oscillation { a: a.clone(), b: b.clone() };
        self.trip(key, len, OSCILLATION_WARN, OSCILLATION_LIMIT, warning, stop)
    }
}

/// ` (`a`, `b`)` for a label, or nothing when no name was readable.
fn named(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    format!(" (`{}`)", names.join("`, `"))
}

/// How often the reply guard looks again, in characters of new text: often
/// enough to stop a loop within a second of streaming, rarely enough that a
/// 100K reply is scanned a few dozen times rather than once per token.
const REPLY_CHECK_EVERY: usize = 2_000;
/// Fake calls in one reply before it is cut mid-stream. One or two can be a
/// model quoting the format; three unfenced ones is a model trying to use it.
const PSEUDO_CALLS_LIMIT: usize = 3;
/// A reply shorter than this is never judged repetitive. Long, varied answers
/// are fine at any length; only repetition past this size is stopped.
const REPEAT_MIN: usize = 16_000;
/// How much of the reply's tail the repetition rules look at.
const REPEAT_WINDOW: usize = 24_000;

/// Watches one streamed reply's text (0.23.3). The loop guard above sees tool
/// calls, so a reply that loops *inside itself* — fake calls written as text,
/// the same block over and over — was invisible to it and could stream for
/// minutes. Fresh per streamed reply.
#[derive(Debug, Default)]
pub struct ReplyGuard {
    checked: usize,
}

impl ReplyGuard {
    /// Look at the reply so far. `real_calls`: the stream already carried a real
    /// tool call, so markup in the text is not standing in for one. `done`: the
    /// reply has ended, which is when a single fake call is judged.
    pub fn check(&mut self, text: &str, real_calls: bool, done: bool) -> Runaway {
        if !done && text.len() < self.checked + REPLY_CHECK_EVERY {
            return Runaway::None;
        }
        self.checked = text.len();
        if !real_calls {
            let (calls, names, mostly) = pseudo_calls(text);
            if calls >= PSEUDO_CALLS_LIMIT || (done && calls > 0 && mostly) {
                return Runaway::PseudoCalls { names };
            }
        }
        if text.len() >= REPEAT_MIN && repeating(text) {
            return Runaway::RepeatedText { chars: text.chars().count() };
        }
        Runaway::None
    }
}

/// The text with fenced code blocks and inline code spans blanked out, so XML
/// a model is *showing* is never read as XML it is *writing*.
fn outside_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fenced = false;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
            out.push('\n');
            continue;
        }
        if fenced {
            out.push('\n');
            continue;
        }
        // Inline spans: drop whatever sits between paired backticks.
        for (i, part) in line.split('`').enumerate() {
            if i % 2 == 0 {
                out.push_str(part);
            }
        }
    }
    out
}

/// Mistral's and LM Studio's calls in a text, from the marker to the end of the arguments. A marker with no call behind it is
/// only being talked about (T467).
fn marked_calls(t: &str) -> Vec<std::ops::Range<usize>> {
    static CALL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"\[TOOL_(?:CALLS|REQUEST)\]\s*(?:\[\s*|[\w.:-]+(?:\[[A-Z_]+\][\w.:-]*)*\s*)?(\{)\s*["}]"#).unwrap()
    });
    // A model breaks a line inside a string as it is, which JSON doesn't allow.
    let one_line = t.replace(['\n', '\r', '\t'], " ");
    let (mut calls, mut at) = (Vec::new(), 0);
    while let Some(c) = CALL.captures_at(t, at) {
        let json = c.get(1).unwrap().start();
        let mut args = serde_json::Deserializer::from_str(&one_line[json..]).into_iter::<serde::de::IgnoredAny>();
        let end = match args.next() {
            Some(Ok(_)) => json + args.byte_offset(),
            Some(Err(e)) if e.is_eof() => t.len(),
            _ => t[json..].find('\n').map_or(t.len(), |n| json + n),
        };
        let start = c.get(0).unwrap().start();
        let rest = t[end..].trim_start();
        let end = if rest.starts_with("[END_TOOL_REQUEST]") { t.len() - rest.len() + "[END_TOOL_REQUEST]".len() } else { end };
        calls.push(start..end);
        at = end;
    }
    calls
}

/// Calls written between tags, each from its first tag to where what it asks for begins. A tag with no call in it is only
/// being talked about, as a marker is.
fn tagged_calls(t: &str) -> Vec<std::ops::Range<usize>> {
    static CALL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r#"(?:<(?:tool_call|tool_use|function_calls)>\s*)?<invoke\s+\w+\s*=\s*["'][^<>]*?(?:/>|>\s*(?:</?\w|\{))"#,
            r#"|<(?:tool_call|tool_use|function_calls)>\s*(?:\[?\s*\{\s*["'}]"#,
            r#"|<(?:function|name|tool|tool_name|server_name|id|input|parameters?|arguments|args|arg_key)\b"#,
            r#"|[\w.:-]+(?:[({]|\s*<arg_key>|</tool_call>))"#,
        ))
        .unwrap()
    });
    CALL.find_iter(t).map(|m| m.range()).collect()
}

/// Fake tool calls in a reply: how many, the tool names they give, and whether
/// the markup is most of the reply (rather than a line at the end of an answer).
fn pseudo_calls(text: &str) -> (usize, Vec<String>, bool) {
    const CLOSES: [&str; 4] = ["</invoke>", "</tool_call>", "</tool_use>", "</function_calls>"];
    let t = outside_code(text);
    let (marked, tagged) = (marked_calls(&t), tagged_calls(&t));
    let calls = marked.len() + tagged.len();
    if calls == 0 {
        return (0, Vec::new(), false);
    }
    let mut names: Vec<String> = Vec::new();
    for call in &tagged {
        let name = t[call.clone()]
            .split_once("<invoke")
            .and_then(|(_, part)| part.split_once("name=\""))
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(n, _)| n.trim().to_string())
            .filter(|n| !n.is_empty() && n.len() < 80);
        if let Some(n) = name {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    // To the end of the last call's own tags; one that was never closed takes the rest.
    let closed = tagged.last().map(|m| {
        // The match may hold the closing tag already.
        let mut end = if t[..m.end].ends_with("/>") { Some(m.end) } else { CLOSES.iter().filter_map(|p| t[m.start..].find(p).map(|i| m.start + i + p.len())).min() }.unwrap_or(t.len());
        while let Some(p) = CLOSES.iter().find(|p| t[end..].trim_start().starts_with(**p)) {
            end = t.len() - t[end..].trim_start().len() + p.len();
        }
        end
    });
    let first = tagged.first().into_iter().chain(marked.first()).map(|m| m.start).min().unwrap_or(0);
    let last = closed.into_iter().chain(marked.last().map(|m| m.end)).max().unwrap_or(t.len()).max(first);
    let markup = t[first..last].trim().len();
    let prose = t[..first].trim().len() + t[last..].trim().len();
    (calls, names, markup >= prose)
}

/// The reply's tail repeating: exactly (one block, three or more times, over
/// 4,000+ characters), or nearly (three quarters of its longer lines are lines
/// already seen in the window — a loop with a counter in it).
fn repeating(text: &str) -> bool {
    let mut start = text.len().saturating_sub(REPEAT_WINDOW);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let w = &text[start..];
    let n = w.len();

    // Exact: find the tail's previous occurrence; its distance is the period.
    let mut s = n.saturating_sub(256);
    while !w.is_char_boundary(s) {
        s += 1;
    }
    let mut e = n.saturating_sub(1);
    while !w.is_char_boundary(e) {
        e -= 1;
    }
    if let Some(prev) = w[..e].rfind(&w[s..]) {
        let p = s - prev;
        let m = (2 * p).max(4_000);
        let b = w.as_bytes();
        if m + p <= n && b[n - m - p..n - p] == b[n - m..] {
            return true;
        }
    }

    // Near: long lines, mostly repeats.
    let lines: Vec<&str> = w.lines().map(str::trim).filter(|l| l.len() >= 24).collect();
    if lines.len() < 60 {
        return false;
    }
    let distinct: std::collections::HashSet<&str> = lines.iter().copied().collect();
    distinct.len() * 4 < lines.len()
}

/// What to say of a stopped reply whose calls would have run with the setting for that on (off, as text can quote anyone).
pub fn could_have_run(reply: &str, tools: &[crate::llm::types::Tool]) -> Option<&'static str> {
    let calls = crate::llm::repair::rescue_text_calls(&crate::llm::thinking::strip_thinking_blocks(reply), tools);
    (!calls.is_empty()).then_some("To have such calls run, turn on \"Run tool calls written as text\" in Settings → Chat, under \"Fix broken tool calls\"")
}

/// Why a reply full of fake calls happened, when the zone's setup explains it
/// (0.23.3): the zone offers no tools, or not the ones the model is writing.
/// `offered` are the tool names this step sent; `cli` names the CLI the zone
/// runs on (Claude Code, Codex), if any.
pub fn tool_mismatch(names: &[String], offered: &[String], cli: Option<&str>) -> Option<String> {
    let through = cli.map(|c| format!(" {c}")).unwrap_or_default();
    if offered.is_empty() {
        return Some(format!(
            "This zone offers no tools, so{through} has none to call, yet the model is writing tool \
             calls. Turn on the zone's tools, or tell it in the zone's prompt not to use any."
        ));
    }
    let strip = |n: &str| n.strip_prefix("mcp__multizone__").unwrap_or(n).to_string();
    let missing: Vec<String> = names.iter().map(|n| strip(n)).filter(|n| !offered.contains(n)).collect();
    if missing.is_empty() {
        return cli.map(|c| {
            format!("The zone offers these tools, but the model wrote them as text: {c} may not be passing them through.")
        });
    }
    let mut list: Vec<&str> = offered.iter().map(String::as_str).take(8).collect();
    if offered.len() > 8 {
        list.push("…");
    }
    let builtins = cli.is_some()
        && missing.iter().any(|n| matches!(n.as_str(), "Bash" | "Read" | "Write" | "Edit" | "Glob" | "Grep" | "Task" | "WebFetch" | "WebSearch" | "TodoWrite"));
    Some(format!(
        "The zone's tools don't match what the model is calling: it wrote `{}`, which this zone does not offer \
         (it offers {}).{}",
        missing.join("`, `"),
        list.join(", "),
        if builtins { format!("{through}'s own tools are off in MultiZone; the zone's tools reach it in their place.") } else { String::new() }
    ))
}

fn clip(s: &str) -> String {
    clip_to(s, ERROR_KEEP)
}

fn clip_to(s: &str, keep: usize) -> String {
    if s.chars().count() <= keep {
        return s.to_string();
    }
    s.chars().take(keep).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> LoopGuard {
        LoopGuard::new()
    }

    /// Each read comes with the turn's next citation number: that is no new result.
    #[test]
    fn the_same_file_read_over_and_over_is_a_loop() {
        let (mut g, mut next) = (guard(), 1);
        let stopped = (0..REPEAT_LIMIT).any(|_| {
            let r = crate::tools::citations::renumber_refs(r#"{"ref":1,"source":"a.md","content":"x"}"#.into(), &mut next);
            g.observe("read", "{}", &r, false).is_some()
        });
        assert!(stopped && next > REPEAT_LIMIT as u32);
    }

    /// Ordinary work must never trip this. The cost of a false positive is a
    /// turn killed mid-task, which is worse than the loop it prevented.
    #[test]
    fn varied_work_is_never_a_loop() {
        let mut g = guard();
        for i in 0..20 {
            let v = g.observe("read", &format!("{{\"path\":\"f{i}.rs\"}}"), &format!("body {i}"), false);
            assert_eq!(v, Runaway::None, "step {i}");
        }
    }

    /// The ladder: plain error, then a hint, then "stop using it", with
    /// different errors each time (so the stuck-error rule stays out of it).
    #[test]
    fn ladder_climbs_per_tool_and_resets_on_success() {
        let mut g = guard();
        g.observe("edit", "{\"a\":1}", "no such file: a", true);
        assert!(g.take_warnings().is_empty(), "first failure is just the error");
        g.observe("edit", "{\"a\":2}", "old_text not found in b", true);
        let w = g.take_warnings();
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("failed again") && w[0].contains("check the path"));
        g.observe("edit", "{\"a\":3}", "permission denied c", true);
        let w = g.take_warnings();
        assert_eq!(w.len(), 1);
        assert!(w[0].contains("Stop using `edit`"));
        // A success clears the streak; another tool is counted on its own.
        g.observe("edit", "{\"a\":4}", "ok", false);
        g.observe("edit", "{\"a\":5}", "err x", true);
        g.observe("read", "{}", "err y", true);
        assert!(g.take_warnings().is_empty());
    }

    /// The stop for `edit` is not a dead end when `write` is offered: it names a
    /// fresh `read` and a whole-file `write`, and both go through untouched.
    #[test]
    fn the_edit_stop_points_to_read_then_write() {
        let mut g = guard();
        g.write_offered = true;
        let mut w = Vec::new();
        for (i, err) in ["old_text not found", "old_text matches 2 places", "no such text"].iter().enumerate() {
            g.observe("edit", &format!("{{\"n\":{i}}}"), err, true);
            w = g.take_warnings();
        }
        assert!(w.last().is_some_and(|w| w.contains("Stop using `edit`") && w.contains("rewrite the whole file with `write`")), "{w:?}");
        assert_eq!(g.observe("read", "{\"path\":\"a.rs\"}", "fn a() {}", false), Runaway::None);
        assert_eq!(g.observe("write", "{\"path\":\"a.rs\"}", "Wrote a.rs", false), Runaway::None);
        assert!(g.take_warnings().is_empty());
        // Without `write` the stop keeps its general wording.
        let mut g = guard();
        for i in 0..3 {
            g.observe("edit", &format!("{{\"n\":{i}}}"), &format!("err {i}"), true);
            w = g.take_warnings();
        }
        assert!(w.last().is_some_and(|w| w.contains("Stop using `edit`") && !w.contains("`write`")), "{w:?}");
    }

    /// A model that ignores the stop and repeats the same failing edit is still
    /// stopped by the stuck-error rule.
    #[test]
    fn an_edit_runaway_after_the_stop_is_still_stopped() {
        let mut g = guard();
        g.write_offered = true;
        let err = "{\"error\":\"old_text not found\"}";
        let mut verdict = Runaway::None;
        for i in 0..ERROR_LIMIT {
            verdict = g.observe("edit", &format!("{{\"n\":{i}}}"), err, true);
        }
        assert!(matches!(verdict, Runaway::StuckError { ref tool, .. } if tool == "edit"), "{verdict:?}");
    }

    /// Same file, same bytes, four times: a warning naming the call and what
    /// came back, and the turn goes on.
    #[test]
    fn four_identical_calls_draw_one_warning() {
        let mut g = guard();
        for i in 0..REPEAT_LIMIT - 1 {
            assert_eq!(g.observe("grep", "{\"pattern\":\"x\"}", "", false), Runaway::None, "call {i}");
            let w = g.take_warnings();
            if i + 1 == REPEAT_WARN {
                assert_eq!(w.len(), 1, "warned on call {}", i + 1);
                assert!(w[0].contains("`grep` call 4 times"), "{}", w[0]);
                assert!(w[0].contains("(nothing)"), "{}", w[0]);
                assert!(w[0].contains("Change approach"), "{}", w[0]);
            } else {
                assert!(w.is_empty(), "call {}: {w:?}", i + 1);
            }
        }
    }

    /// A model that keeps repeating after the warning is stopped, at twice the
    /// warning's count.
    #[test]
    fn repeating_after_the_warning_stops_the_turn() {
        let mut g = guard();
        for _ in 0..REPEAT_LIMIT - 1 {
            assert_eq!(g.observe("read", "{\"path\":\"a\"}", "same", false), Runaway::None);
        }
        match g.observe("read", "{\"path\":\"a\"}", "same", false) {
            Runaway::Repeat { tool, times } => {
                assert_eq!(tool, "read");
                assert_eq!(times, REPEAT_LIMIT);
            }
            other => panic!("expected a repeat, got {other:?}"),
        }
        assert_eq!(g.take_warnings().len(), 1, "one warning before the stop");
    }

    /// The warning gets the model to change approach: no stop follows.
    #[test]
    fn a_model_that_changes_approach_after_the_warning_carries_on() {
        let mut g = guard();
        for _ in 0..REPEAT_WARN {
            g.observe("grep", "{\"pattern\":\"x\"}", "", false);
        }
        assert_eq!(g.take_warnings().len(), 1);
        for i in 0..20 {
            assert_eq!(g.observe("grep", &format!("{{\"pattern\":\"y{i}\"}}"), "hit", false), Runaway::None);
        }
    }

    /// The same arguments returning something different each time is progress —
    /// a directory being written to, a log being tailed, a build running.
    #[test]
    fn the_same_call_with_changing_results_is_progress() {
        let mut g = guard();
        for i in 0..8 {
            let v = g.observe("bash", "{\"cmd\":\"ls\"}", &format!("{i} files"), false);
            assert_eq!(v, Runaway::None);
        }
    }

    /// Three identical errors warn with the error; six stop the turn with it.
    #[test]
    fn the_same_error_warns_at_three_and_stops_at_six() {
        let mut g = guard();
        let err = "{\"error\":\"cargo: command not found\"}";
        for i in 0..ERROR_LIMIT - 1 {
            assert_eq!(g.observe("bash", &format!("{{\"cmd\":\"cargo {i}\"}}"), err, true), Runaway::None);
            let w = g.take_warnings();
            assert_eq!(w.len(), usize::from(i + 1 == ERROR_WARN), "call {}: {w:?}", i + 1);
            if let Some(w) = w.first() {
                assert!(w.contains("failed 3 times") && w.contains("command not found"), "{w}");
            }
        }
        match g.observe("bash", "{\"cmd\":\"cargo r\"}", err, true) {
            Runaway::StuckError { tool, error, times } => {
                assert_eq!(tool, "bash");
                assert_eq!(times, ERROR_LIMIT);
                assert!(error.contains("command not found"));
            }
            other => panic!("expected a stuck error, got {other:?}"),
        }
    }

    /// One repeated failure is warned about once, by the error rule, not again
    /// by the repeat rule a call later.
    #[test]
    fn a_repeated_failure_is_warned_about_once() {
        let mut g = guard();
        for _ in 0..ERROR_LIMIT - 1 {
            assert_eq!(g.observe("bash", "same", "{\"error\":\"no\"}", true), Runaway::None);
        }
        assert_eq!(g.take_warnings().len(), 1);
    }

    /// Different arguments each time, so the repeat rule cannot see it — this is
    /// the case the error rule exists for.
    #[test]
    fn a_successful_call_between_failures_resets_the_error_run() {
        let mut g = guard();
        let err = "{\"error\":\"nope\"}";
        g.observe("bash", "a", err, true);
        g.observe("bash", "b", err, true);
        g.observe("read", "c", "fine", false);
        assert_eq!(g.observe("bash", "d", err, true), Runaway::None);
    }

    /// Two different errors alternating are not a stuck error — the agent is
    /// getting new information, even if it is not using it well.
    #[test]
    fn different_errors_are_not_a_stuck_error() {
        let mut g = guard();
        g.observe("bash", "a", "{\"error\":\"one\"}", true);
        g.observe("bash", "b", "{\"error\":\"two\"}", true);
        assert_eq!(g.observe("bash", "c", "{\"error\":\"three\"}", true), Runaway::None);
    }

    #[test]
    fn an_alternating_pair_is_warned_then_caught() {
        let mut g = guard();
        for _ in 0..OSCILLATION_LIMIT / 2 - 1 {
            assert_eq!(g.observe("edit", "x", "wrote", false), Runaway::None);
            assert_eq!(g.observe("bash", "test", "failed", false), Runaway::None);
        }
        let w = g.take_warnings();
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("alternating between `edit` and `bash`"), "{}", w[0]);
        g.observe("edit", "x", "wrote", false);
        match g.observe("bash", "test", "failed", false) {
            Runaway::Oscillation { a, b } => {
                assert_eq!(a, "edit");
                assert_eq!(b, "bash");
            }
            other => panic!("expected an oscillation, got {other:?}"),
        }
    }

    /// The calls after which it warned and at which it stopped, of `rounds` rounds of `period` calls that never change.
    fn circle(period: usize, rounds: usize) -> (Vec<usize>, Option<usize>) {
        let (mut g, mut warned) = (guard(), vec![]);
        for n in 0..period * rounds {
            let v = g.observe(["smart_fetch", "bash"][n % period % 2], &format!("{}", n % period), "the same", false);
            warned.extend(g.take_warnings().iter().map(|_| n + 1));
            if v.is_some() {
                // The card blames the circle, not whichever call happened to be the last (T490).
                assert!(v.label().contains(&format!("same {period} calls kept going round")), "{}", v.label());
                return (warned, Some(n + 1));
            }
        }
        (warned, None)
    }

    /// Page, page, command, over and over: neither a repeat within the window nor two that alternate, it ran to the step limit.
    #[test]
    fn a_longer_circle_is_warned_once_then_caught() {
        // Told at, stopped at.
        for (period, told, stopped) in [(3, 7, 22), (4, 9, 19), (5, 11, 20), (6, 13, 21), (7, 15, 22), (8, 17, 25), (12, 25, 37), (13, 40, 53), (20, 61, 81)] {
            assert_eq!(circle(period, 50), (vec![told], Some(stopped)), "{period} calls");
        }
    }

    /// The same call twice in a round: read, grep, read, grep, run.
    #[test]
    fn a_circle_that_passes_one_thing_twice_is_caught_too() {
        let (mut g, mut told) = (guard(), 0);
        let at = (1..60).find(|n| {
            let (tool, args) = [("read", "a"), ("grep", "x"), ("read", "a"), ("grep", "x"), ("bash", "test")][(n - 1) % 5];
            let v = g.observe(tool, args, "the same", false);
            told += g.take_warnings().len();
            v.is_some()
        });
        assert!(at.is_some_and(|n| n < 25) && told > 0, "{at:?}, told {told} times");
    }

    /// A build, a page or a schedule looked at until it is done, with nothing new for a long time: told, and stopped only at the limit.
    #[test]
    fn waiting_that_is_meant_is_not_stopped() {
        let bash = |c: &str| ("bash", format!("{{\"command\":\"{c}\"}}"));
        let rounds: Vec<Vec<(&str, String)>> = vec![
            vec![bash("sleep 30 && gh run view 7")],
            vec![bash("sleep 30"), bash("gh run view 7")],
            vec![bash("Start-Sleep 30"), bash("gh run view 7"), bash("tail build.log")],
            vec![("terminal_read", r#"{"id":"t","wait_for":"done"}"#.into()), bash("ls out"), bash("cat status"), bash("tail build.log")],
            vec![("compete_wait", "{}".into())],
        ];
        for round in rounds {
            let (mut g, mut told) = (guard(), vec![]);
            for n in 0..30 {
                for (tool, args) in &round {
                    assert_eq!(g.observe(tool, args, "still running", false), Runaway::None, "round {n} of {round:?}");
                    told.extend(g.take_warnings());
                }
            }
            assert!(told.len() == 1 && told[0].contains("Nothing has changed yet"), "{told:?}");
            let mut on = guard();
            let end = (1..=WAIT_LIMIT + 1).find(|_| round.iter().any(|(tool, args)| on.observe(tool, args, "still running", false).is_some()));
            assert_eq!(end, Some(WAIT_LIMIT), "{round:?}");
            // Done at last, and then the same thing over and over without waiting: that is judged as ever.
            g.observe("bash", "x", "done", false);
            assert!((0..REPEAT_LIMIT).any(|_| g.observe("bash", "x", "done", false).is_some()));
        }
    }

    #[test]
    fn a_circle_in_which_anything_is_new_goes_on() {
        // Tests run after each fix; the same files read again meanwhile.
        let mut g = guard();
        for n in 0..60 {
            for (tool, args, result) in [("read", "a.rs".into(), "fn a"), ("edit", format!("fix {n}"), "ok"), ("bash", "test".into(), "2 failed")] {
                assert_eq!(g.observe(tool, &args, result, false), Runaway::None);
            }
        }
        // Three things looked at until one changes, which takes a while each time.
        let mut g = guard();
        for n in 0..60 {
            for (tool, result) in [("status", format!("{}%", n / 6)), ("log", "quiet".into()), ("bash", String::new())] {
                assert_eq!(g.observe(tool, "{}", &result, false), Runaway::None, "round {n}");
            }
        }
        // Five checks after each fix, all as before for three rounds, until one of them changes.
        let mut g = guard();
        for n in 0..60 {
            for t in 0..5 {
                let result = if t == 4 { format!("{} failed", n / 3) } else { "ok".into() };
                assert_eq!(g.observe("bash", &format!("test {t}"), &result, false), Runaway::None, "round {n}");
            }
        }
        // A list of files, read three times.
        let mut g = guard();
        for n in 0..90 {
            assert_eq!(g.observe("read", &format!("{}", n % 30), "text", false), Runaway::None);
        }
        assert!(g.take_warnings().is_empty());
    }

    /// A→B→A→B where the second B differs is the ordinary edit/test cycle that
    /// is actually getting somewhere.
    #[test]
    fn an_edit_test_cycle_that_makes_progress_is_left_alone() {
        let mut g = guard();
        g.observe("edit", "x", "wrote", false);
        g.observe("bash", "test", "3 failed", false);
        g.observe("edit", "y", "wrote", false);
        assert_eq!(g.observe("bash", "test", "1 failed", false), Runaway::None);
    }

    /// The window slides: four repeats spread far enough apart are not a loop.
    #[test]
    fn repeats_outside_the_window_do_not_accumulate() {
        let mut g = guard();
        for round in 0..4 {
            g.observe("read", "a", "same", false);
            for i in 0..5 {
                g.observe("other", &format!("{round}-{i}"), "x", false);
            }
        }
        // The window holds at most 12 steps, so at most two of those repeats can
        // be in it at once.
        assert_eq!(g.observe("other", "final", "x", false), Runaway::None);
    }

    /// A leader briefing three specialists and following each up twice is
    /// ordinary work — the panel is the product, and stopping it would be worse
    /// than the loop.
    #[test]
    fn a_leader_briefing_several_sub_agents_is_not_a_handoff_loop() {
        let mut g = guard();
        for round in 0..3 {
            for agent in ["scout", "implementer", "reviewer"] {
                let args = format!("{{\"subchat_id\":\"{agent}\",\"message\":\"round {round}\"}}");
                assert_eq!(
                    g.observe("send_subchat_message", &args, &format!("ok {round}"), false),
                    Runaway::None,
                );
            }
        }
    }

    /// Different message every time, different answer every time — no triple
    /// repeats and nothing alternates, so this is invisible to the other three
    /// rules while the turn burns its whole budget passing one task back and
    /// forth.
    #[test]
    fn re_briefing_one_sub_agent_all_turn_is_stopped() {
        let mut g = guard();
        let mut last = Runaway::None;
        for i in 0..MAX_HANDOFFS_PER_TURN {
            let args = format!("{{\"subchat_id\":\"impl\",\"message\":\"attempt {i}\"}}");
            last = g.observe("send_subchat_message", &args, &format!("tried {i}"), false);
        }
        match last {
            Runaway::Handoff { subchat, times } => {
                assert_eq!(subchat, "impl");
                assert_eq!(times, MAX_HANDOFFS_PER_TURN);
            }
            other => panic!("expected a handoff stop, got {other:?}"),
        }
    }

    /// Reading and listing are how a leader *uses* what came back. Counting
    /// them would punish the behaviour this cap is trying to encourage.
    #[test]
    fn reading_a_sub_agent_is_not_delegating_to_it() {
        assert!(delegation_target("read_subchat", "{\"subchat_id\":\"a\"}").is_none());
        assert!(delegation_target("collect_subagents", "{}").is_none());
        assert!(delegation_target("read", "{\"path\":\"a\"}").is_none());
        assert_eq!(
            delegation_target("send_subchat_message", "{\"subchat_id\":\"a\"}"),
            Some("a".to_string())
        );
    }

    #[test]
    fn the_note_states_the_evidence_and_forbids_another_attempt() {
        let r = Runaway::Repeat { tool: "read".into(), times: 4 };
        let note = r.note();
        assert!(note.contains("`read` 4 times"), "{note}");
        assert!(note.contains("Do not try again"), "{note}");
        assert!(r.label().contains("read"));
    }

    #[test]
    fn a_long_error_is_clipped_before_it_is_repeated_back() {
        let mut g = guard();
        let err = "x".repeat(5000);
        for _ in 0..ERROR_LIMIT - 1 {
            g.observe("t", "a", &err, true);
        }
        assert!(g.take_warnings()[0].chars().count() < 1000, "the warning quotes it clipped too");
        match g.observe("t", "a", &err, true) {
            Runaway::StuckError { error, .. } => assert!(error.chars().count() <= ERROR_KEEP + 1),
            other => panic!("expected a stuck error, got {other:?}"),
        }
    }

    /// Streams `text` through a fresh reply guard the way `consume_stream` does,
    /// in small deltas, and returns the first verdict with how far it had got.
    fn stream(text: &str) -> (Runaway, usize) {
        let mut g = ReplyGuard::default();
        let mut so_far = String::new();
        for ch in text.chars().collect::<Vec<_>>().chunks(40) {
            so_far.extend(ch);
            let v = g.check(&so_far, false, false);
            if v.is_some() {
                return (v, so_far.len());
            }
        }
        (g.check(&so_far, false, true), so_far.len())
    }

    fn fake_call(i: usize) -> String {
        format!(
            "<function_calls>\n<invoke name=\"Bash\">\n<parameter name=\"command\">ls dir{i}</parameter>\n</invoke>\n</function_calls>\n<function_results>\nfile{i}.txt\n</function_results>\n\nLet me look further.\n\n"
        )
    }

    /// A long, varied answer — far past every size threshold — is never cut.
    #[test]
    fn a_long_varied_answer_is_left_alone() {
        let text: String = (0..900)
            .map(|i| format!("Paragraph {i}: the {} widget feeds the {} queue, see section {}.\n", i * 7, i * 13 % 97, i / 3))
            .collect();
        assert!(text.len() > 60_000);
        assert_eq!(stream(&text).0, Runaway::None);
    }

    /// Showing the call format in a code block, or naming a tag inline, is an
    /// answer about XML, not a fake call.
    #[test]
    fn xml_in_code_fences_or_inline_code_is_not_a_fake_call() {
        let mut text = String::from("Here is how a tool call is written, with the `<invoke>` tag:\n\n");
        for i in 0..6 {
            text.push_str(&format!("```xml\n{}```\n\nAnd variant {i} above.\n\n", fake_call(i)));
        }
        assert_eq!(stream(&text).0, Runaway::None);
    }

    #[test]
    fn three_fake_calls_stop_the_reply_mid_stream() {
        let text: String = (0..800).map(fake_call).collect();
        let (v, at) = stream(&text);
        assert_eq!(v, Runaway::PseudoCalls { names: vec!["Bash".into()] });
        assert!(at <= REPLY_CHECK_EVERY + 40, "stopped at {at} of {}", text.len());
        assert!(v.label().contains("`Bash`"), "{}", v.label());
    }

    /// One fake call that is the whole reply is judged when the reply ends; one
    /// at the end of a real answer is left for the person to read.
    #[test]
    fn a_reply_that_is_only_a_fake_call_is_caught_at_the_end() {
        let lone = format!("I'll check.\n{}", fake_call(0));
        assert!(matches!(stream(&lone).0, Runaway::PseudoCalls { .. }));
        let answer = format!("{}\n{}", "The build is fine and every test passes. ".repeat(20), fake_call(0));
        assert_eq!(stream(&answer).0, Runaway::None);
    }

    #[test]
    fn lm_studios_and_mistrals_markers_are_fake_calls_too() {
        for text in [r#"[TOOL_REQUEST]{"name": "read", "arguments": {}}[END_TOOL_REQUEST]"#, r#"[TOOL_CALLS]read[ARGS]{"path": "a"}"#] {
            assert!(matches!(ReplyGuard::default().check(text, false, true), Runaway::PseudoCalls { .. }), "{text}");
        }
    }

    /// T467: the setting that would have run it is named, where it would have.
    #[test]
    fn a_stopped_call_names_the_setting_that_runs_it() {
        let read = crate::llm::types::Tool {
            tool_type: "function".into(),
            function: crate::llm::types::ToolFunction { name: "read".into(), description: String::new(), parameters: serde_json::json!({ "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"] }) },
        };
        let said = could_have_run(r#"[TOOL_CALLS]read[ARGS]{"path": "a"}"#, std::slice::from_ref(&read)).unwrap();
        let tab = include_str!("../../../src/components/Settings/tabs/ChatTab.tsx");
        assert!(said.split('"').skip(1).step_by(2).all(|label| tab.contains(&format!("label=\"{label}\""))), "{said}");
        for (text, tools) in [(r#"[TOOL_CALLS]write[ARGS]{"path": "a"}"#, vec![read]), (r#"[TOOL_CALLS]read[ARGS]{"path": "a"}"#, vec![])] {
            assert_eq!(could_have_run(text, &tools), None, "{text}");
        }
    }

    /// T467: an answer about the format was stopped as if it were a call, because nothing closes Mistral's.
    #[test]
    fn a_marker_an_answer_only_names_is_no_call() {
        let named = "Mistral's models write [TOOL_CALLS] and then the call; LM Studio's write [TOOL_REQUEST] before it and [END_TOOL_REQUEST] after it. ".to_string();
        let form = "[TOOL_CALLS]name[ARGS]{…} is the newer form, [TOOL_CALLS] [{…}] the older one, and [TOOL_REQUEST]{json}[END_TOOL_REQUEST] the other. ";
        let after = "Each server reads them out of the text and gives you the call. ";
        for text in ["[TOOL_CALLS]".into(), named.clone(), named.clone() + &after.repeat(3), (named + form + after).repeat(40)] {
            assert_eq!(stream(&text).0, Runaway::None, "{text}");
        }
        // Shown once in an answer that goes on, as with the tags; and written in earnest, whatever comes after it.
        let call = r#"[TOOL_CALLS]read[ARGS]{"path": "a [TOOL_CALLS] b"}"#;
        assert_eq!(stream(&format!("Like this:\n{call}\n{}", after.repeat(3))).0, Runaway::None);
        for call in [call, r#"[TOOL_CALLS] [{"name": "read", "arguments": {}}]"#, r#"[TOOL_CALLS]read[CALL_ID]a1b2[ARGS]{"path": "a"}"#, r#"[TOOL_CALLS]read{"path": "a"}"#, "[TOOL_REQUEST]\n{\"name\": \"read\"}\n[END_TOOL_REQUEST]", "[TOOL_CALLS]write[ARGS]{\"path\": \"a\",\n\"text\": \"one\ntwo and cut o"] {
            assert!(matches!(stream(&format!("Let me look.\n{call}")).0, Runaway::PseudoCalls { .. }), "{call}");
            assert!(matches!(ReplyGuard::default().check(&format!("{after}{call}\n{after}{call}\n{after}{call}\n{after}").repeat(9), false, false), Runaway::PseudoCalls { .. }), "{call}");
        }
    }

    /// T469: the same of the tags.
    #[test]
    fn a_tag_an_answer_only_names_is_no_call() {
        let named = "Hermes models write <tool_call> and then JSON, closed by </tool_call>; others use <tool_use>, or <invoke name=\"…\"> inside <function_calls>. ";
        let form = "It looks like <tool_call>{json}</tool_call>, or <invoke> with its parameters. ";
        for text in ["<tool_call>".to_string(), named.into(), "Both <tool_call> and <tool_use> are tags.".into(), format!("{named}{form}").repeat(40)] {
            assert_eq!(stream(&text).0, Runaway::None, "{text}");
        }
        for call in [
            "<tool_call>\n{\"name\": \"read\", \"arguments\": {}}\n</tool_call>",
            "<tool_call>\n<function=read>\n<parameter=path>\na\n</parameter>\n</function>\n</tool_call>",
            "<tool_call>read\n<arg_key>path</arg_key>\n<arg_value>a</arg_value>\n</tool_call>",
            "<tool_call>now</tool_call>",
            "<tool_call>[{\"name\": \"read\"}]",
            "<tool_use>\n<tool_name>read</tool_name>\n</tool_use>",
            "<invoke name=\"read\">\n<parameter name=\"path\">a</parameter>\n</invoke>",
            "<invoke name=\"read\"/>",
            "<function_calls>{\"name\": \"read\"}</function_calls>",
        ] {
            assert!(matches!(stream(&format!("Let me look.\n{call}")).0, Runaway::PseudoCalls { .. }), "{call}");
            assert_eq!(pseudo_calls(&format!("{call}\n").repeat(3)).0, 3, "{call}");
            let (n, _, mostly) = pseudo_calls(&format!("{}\n{call}\n{named}", named.repeat(6)));
            assert_eq!((n, mostly), (1, false), "at the end of an answer about them: {call}");
        }
    }

    /// Markup next to a real tool call is not standing in for one.
    #[test]
    fn markup_beside_a_real_call_is_not_a_fake_call() {
        let text: String = (0..5).map(fake_call).collect();
        assert_eq!(ReplyGuard::default().check(&text, true, true), Runaway::None);
    }

    #[test]
    fn the_same_block_over_and_over_is_stopped() {
        let block = "I need to verify the configuration before continuing. Checking the settings file again to be sure that nothing changed since the last time I looked at it.\n".repeat(3);
        let text = block.repeat(200);
        let (v, at) = stream(&text);
        assert!(matches!(v, Runaway::RepeatedText { .. }), "{v:?}");
        assert!(at < 25_000, "stopped at {at}");
    }

    /// A loop with a counter in it never repeats exactly; its lines still do.
    #[test]
    fn a_loop_with_a_counter_is_stopped() {
        let text: String = (0..2000)
            .map(|i| format!("Attempt {i}:\nRunning the command again to see whether it works now.\nIt did not work, so I will try once more.\n"))
            .collect();
        assert!(matches!(stream(&text).0, Runaway::RepeatedText { .. }));
    }

    #[test]
    fn a_mismatch_names_what_the_zone_lacks() {
        let none = tool_mismatch(&["Bash".into()], &[], Some("Claude Code")).unwrap();
        assert!(none.contains("offers no tools"), "{none}");
        let wrong = tool_mismatch(&["Bash".into()], &["read".into(), "write".into()], Some("Claude Code")).unwrap();
        assert!(wrong.contains("`Bash`") && wrong.contains("read, write"), "{wrong}");
        assert!(wrong.contains("Claude Code's own tools"), "{wrong}");
        let offered = tool_mismatch(&["mcp__multizone__read".into()], &["read".into()], Some("Claude Code")).unwrap();
        assert!(offered.contains("may not be passing them through"), "{offered}");
        assert_eq!(tool_mismatch(&["read".into()], &["read".into()], None), None);
    }

}
