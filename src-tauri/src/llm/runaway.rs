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
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};

/// How many recent calls are considered. Long enough to see an oscillation with
/// a couple of unrelated calls mixed in, short enough that four repeats spread
/// across a genuinely varied twenty-step run do not read as a loop.
const WINDOW: usize = 12;
/// Identical triples in the window before the turn is stopped.
const REPEAT_LIMIT: usize = 4;
/// Consecutive identical failures before the turn is stopped.
const ERROR_LIMIT: usize = 3;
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
            Runaway::Repeat { .. } => "repeat",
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
#[derive(Debug, Default)]
pub struct LoopGuard {
    recent: VecDeque<Step>,
    /// Delegation calls per target this turn.
    handoffs: HashMap<String, usize>,
}

impl LoopGuard {
    pub fn new() -> Self {
        Self::default()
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
        result.hash(&mut hasher);

        let step = Step {
            tool: tool.to_string(),
            triple: hasher.finish(),
            error: error.then(|| clip(result)),
        };

        self.recent.push_back(step);
        while self.recent.len() > WINDOW {
            self.recent.pop_front();
        }

        self.stuck_error()
            .or_else(|| self.repeat())
            .or_else(|| self.oscillation())
            .or_else(|| self.handoff(tool, arguments))
            .unwrap_or(Runaway::None)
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
    fn stuck_error(&self) -> Option<Runaway> {
        let last = self.recent.back()?;
        let error = last.error.as_ref()?;
        let times = self
            .recent
            .iter()
            .rev()
            .take_while(|s| s.error.as_ref() == Some(error) && s.tool == last.tool)
            .count();
        (times >= ERROR_LIMIT).then(|| Runaway::StuckError {
            tool: last.tool.clone(),
            error: error.clone(),
            times,
        })
    }

    fn repeat(&self) -> Option<Runaway> {
        let last = self.recent.back()?;
        let times = self.recent.iter().filter(|s| s.triple == last.triple).count();
        (times >= REPEAT_LIMIT).then(|| Runaway::Repeat {
            tool: last.tool.clone(),
            times,
        })
    }

    /// A, B, A, B over the last four calls. Requires the two triples to differ,
    /// or this would fire on a plain repeat the other rule already owns.
    fn oscillation(&self) -> Option<Runaway> {
        if self.recent.len() < 4 {
            return None;
        }
        let s: Vec<&Step> = self.recent.iter().rev().take(4).collect();
        let (b, a) = (s[0], s[1]);
        if a.triple == b.triple || s[2].triple != b.triple || s[3].triple != a.triple {
            return None;
        }
        Some(Runaway::Oscillation {
            a: a.tool.clone(),
            b: b.tool.clone(),
        })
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

/// Fake tool calls in a reply: how many, the tool names they give, and whether
/// the markup is most of the reply (rather than a line at the end of an answer).
fn pseudo_calls(text: &str) -> (usize, Vec<String>, bool) {
    const OPENS: [&str; 4] = ["<invoke", "<tool_call>", "<tool_use>", "<function_calls>"];
    const CLOSES: [&str; 4] = ["</invoke>", "</tool_call>", "</tool_use>", "</function_calls>"];
    let t = outside_code(text);
    let count = |p: &str| t.matches(p).count();
    let invokes = count("<invoke");
    // `<function_calls>` wraps invokes; on its own (no invoke inside) it is one call.
    let calls = invokes + count("<tool_call>") + count("<tool_use>")
        + if invokes == 0 { count("<function_calls>") } else { 0 };
    if calls == 0 {
        return (0, Vec::new(), false);
    }
    let mut names: Vec<String> = Vec::new();
    for part in t.split("<invoke").skip(1) {
        let name = part
            .split_once("name=\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(n, _)| n.trim().to_string())
            .filter(|n| !n.is_empty() && n.len() < 80);
        if let Some(n) = name {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    let first = OPENS.iter().filter_map(|p| t.find(p)).min().unwrap_or(0);
    let last = CLOSES.iter().filter_map(|p| t.rfind(p).map(|i| i + p.len())).max().unwrap_or(t.len()).max(first);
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
    if s.chars().count() <= ERROR_KEEP {
        return s.to_string();
    }
    s.chars().take(ERROR_KEEP).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> LoopGuard {
        LoopGuard::new()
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

    /// Same file, same bytes, four times.
    #[test]
    fn four_identical_calls_stop_the_turn() {
        let mut g = guard();
        for _ in 0..3 {
            assert_eq!(g.observe("read", "{\"path\":\"a\"}", "same", false), Runaway::None);
        }
        match g.observe("read", "{\"path\":\"a\"}", "same", false) {
            Runaway::Repeat { tool, times } => {
                assert_eq!(tool, "read");
                assert_eq!(times, 4);
            }
            other => panic!("expected a repeat, got {other:?}"),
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

    #[test]
    fn three_identical_errors_in_a_row_stop_the_turn_with_the_error() {
        let mut g = guard();
        let err = "{\"error\":\"cargo: command not found\"}";
        assert_eq!(g.observe("bash", "{\"cmd\":\"cargo b\"}", err, true), Runaway::None);
        assert_eq!(g.observe("bash", "{\"cmd\":\"cargo t\"}", err, true), Runaway::None);
        match g.observe("bash", "{\"cmd\":\"cargo r\"}", err, true) {
            Runaway::StuckError { tool, error, times } => {
                assert_eq!(tool, "bash");
                assert_eq!(times, 3);
                assert!(error.contains("command not found"));
            }
            other => panic!("expected a stuck error, got {other:?}"),
        }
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
    fn an_alternating_pair_is_caught() {
        let mut g = guard();
        g.observe("edit", "x", "wrote", false);
        g.observe("bash", "test", "failed", false);
        g.observe("edit", "x", "wrote", false);
        match g.observe("bash", "test", "failed", false) {
            Runaway::Oscillation { a, b } => {
                assert_eq!(a, "edit");
                assert_eq!(b, "bash");
            }
            other => panic!("expected an oscillation, got {other:?}"),
        }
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
        g.observe("t", "a", &err, true);
        g.observe("t", "a", &err, true);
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
