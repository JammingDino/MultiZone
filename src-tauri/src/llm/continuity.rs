//! Keeping a multi-step turn going (0.9.6).
//!
//! The agentic loop stops as soon as a model returns an assistant message with
//! no tool calls. That is the right rule for a model that has actually finished
//! — and the wrong rule for the two ways a turn dies early in practice:
//!
//!   1. **The blank turn.** After a long run of tool results (dozens of file
//!      reads), a model returns nothing at all — no content, no tool calls. The
//!      loop breaks, an empty bubble is saved, and the user is left with a wall
//!      of tool steps and no answer.
//!   2. **The announced turn.** The model says what it is about to do — "All
//!      tabs closed. Now opening the six opportunities." — and then stops
//!      without calling the tool it just promised. Small models do this
//!      constantly; it reads as a progress note, not an answer.
//!
//! Both are stalls, not completions, and both are recoverable by simply asking
//! again. [`classify_stall`] tells them apart from a genuine final answer, and
//! the nudges below are what the loop sends back.
//!
//! The third failure mode is the step budget itself: the loop used to run a
//! fixed eight iterations and then fall out silently, ending the turn on a tool
//! result with no prose. Here the budget is a user setting, and the last steps
//! of it are spent landing the plane — the model is warned it is running out
//! and then called once with no tools at all, so every turn ends in an answer.

/// Per-turn tool-step budget when the user hasn't set one. Each step is one
/// assistant message, which may carry several parallel tool calls. A backstop,
/// not a budget (9 Dec review): at 30 every local-model SWE-bench failure was a
/// turn that ran out of steps, so by default a turn ends when the work does,
/// the loop guard catches a stuck one, and Stop is always there.
pub const DEFAULT_MAX_STEPS: usize = 200;

/// Bounds on the user-set budget. The floor keeps a misconfigured setting from
/// disabling tool use entirely; the ceiling is a backstop against a model that
/// has found a loop it likes (the cancel button is the real defence).
pub const MIN_MAX_STEPS: usize = 4;
pub const MAX_MAX_STEPS: usize = 1000;

/// How many steps before the end the model is told to start wrapping up. One
/// warned step, then the forced final answer.
const WRAPUP_RESERVE: usize = 2;

/// Most stalls clear on the first retry; a model that stalls repeatedly is stuck
/// on something a nudge won't fix, and re-asking just burns tokens.
pub const MAX_NUDGES_PER_TURN: usize = 3;

/// Clamps a configured step budget into the supported range.
pub fn clamp_steps(configured: usize) -> usize {
    configured.clamp(MIN_MAX_STEPS, MAX_MAX_STEPS)
}

/// Why an assistant turn that produced no tool calls should not be treated as
/// the end of the turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stall {
    /// The model produced a real answer — the turn is genuinely over.
    None,
    /// Nothing came back at all. Nothing to show the user, nothing to lose.
    Empty,
    /// The model narrated its next action instead of taking it.
    Announced,
}

/// Sign-offs that hand control back to the user. Checked before anything else,
/// because they share their opening words with the intent phrases below — "let
/// me know if you want the fix applied" is a finished answer, and re-prompting
/// it produces a confused model and a second, worse answer.
const HANDOFF_MARKERS: &[&str] = &[
    "let me know",
    "would you like",
    "do you want",
    "shall i",
    "want me to",
    "if you want",
    "if you'd like",
    "anything else",
];

/// First-person statements of intent, matched anywhere in the final sentence.
/// The subject makes them unambiguous — "I'll open the file" is a promise no
/// matter what precedes it in the sentence.
const INTENT_PHRASES: &[&str] = &[
    "i'll ",
    "i will ",
    "i am going to ",
    "i'm going to ",
    "let me ",
    "let's ",
    "going to ",
    "about to ",
    "one moment",
    "stand by",
    "hold on",
];

/// Subject-less announcements, matched only at the *start* of the final
/// sentence. As a `contains` these would fire on ordinary prose — "the error
/// happens when reading the file" is a finding, not a plan.
///
/// Deliberately excludes bare gerunds ("opening…", "searching…", "running…").
/// A leading gerund is just as often the sentence's *subject* — "running the
/// suite takes four minutes" is a result — and telling the two apart needs a
/// parser, not a word list. Dropping them costs little: a model that stalls
/// almost always does it in the first person or with a "Now …", both kept below.
const INTENT_PREFIXES: &[&str] = &[
    "now ",
    "next, ",
    "next i",
    "starting with ",
    "moving on ",
    "continuing ",
    "proceeding ",
];

/// An announcement is a short note, not an essay. A model that wrote four
/// paragraphs and closed with "let me know if you want more" has answered; the
/// length is the signal that separates the two.
const MAX_ANNOUNCEMENT_CHARS: usize = 400;

/// Decides whether a tool-call-free assistant turn ended the task or stalled.
///
/// `used_tools_this_turn` gates the [`Stall::Announced`] case: the very first
/// message of a turn is allowed to say "let me look into that" — there is no
/// work in flight yet, and a model that opens by restating the task and then
/// calls a tool next iteration is behaving correctly. It is only a stall when
/// tools were already running and the model narrated instead of continuing.
pub fn classify_stall(content: &str, used_tools_this_turn: bool) -> Stall {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Stall::Empty;
    }
    if !used_tools_this_turn || trimmed.len() > MAX_ANNOUNCEMENT_CHARS {
        return Stall::None;
    }
    if last_sentence_is_intent(trimmed) {
        Stall::Announced
    } else {
        Stall::None
    }
}

/// True when the closing sentence reads as "here is what I am about to do".
fn last_sentence_is_intent(text: &str) -> bool {
    let lower = text.to_lowercase();
    let trailing_colon = lower.trim_end().ends_with(':');
    let last = lower
        .rsplit(['.', '!', '?', '\n'])
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| lower.trim());

    if HANDOFF_MARKERS.iter().any(|m| last.contains(m)) {
        return false;
    }
    // A trailing colon is the other shape this takes: "Opening the six
    // opportunities:" followed by nothing at all.
    trailing_colon
        || INTENT_PHRASES.iter().any(|m| last.contains(m))
        || INTENT_PREFIXES.iter().any(|m| last.starts_with(m))
}

/// The message sent back to a stalled model to restart it. Phrased so that it
/// still produces something useful if the classification was wrong and the model
/// really was finished.
pub fn stall_nudge(stall: Stall) -> &'static str {
    match stall {
        Stall::Empty => {
            "Your last message was empty. You are mid-task and the tool results above are \
             already in your context. Continue: either call the next tool, or write the final \
             answer for the user now. Do not reply with an empty message again."
        }
        Stall::Announced | Stall::None => {
            "You described what you were about to do but did not do it. Carry it out now by \
             calling the tool — or, if the task is already finished, give the user the final \
             answer instead of describing more steps. Do not stop again without doing one or \
             the other."
        }
    }
}

/// The same for a step that had no tools: there is nothing left to call.
pub const FINAL_EMPTY_NUDGE: &str = "Your last message had no text in it, so the user has no answer. Write the \
    final answer now, as plain text, from what is already above. If the work could not be finished, say what you \
    found and what went wrong. You have no more tools.";

/// Phrases that ask leave to do the work (not a decision between options).
const PERMISSION_PHRASES: &[&str] = &[
    "shall i",
    "should i go ahead",
    "should i proceed",
    "should i make",
    "should i apply",
    "should i edit",
    "should i update",
    "should i continue",
    "would you like me to",
    "do you want me to",
    "want me to",
    "can i go ahead",
    "may i go ahead",
    "may i proceed",
    "ok to proceed",
    "okay to proceed",
    "is it ok if i",
    "is it okay if i",
    "go ahead and",
    "shall we proceed",
    "ready for me to",
];

/// First-person plans in the future or conditional tense, with an action verb.
const PLAN_PHRASES: &[&str] = &[
    "i would ",
    "i'd ",
    "i will ",
    "i'll ",
    "here's what i would do",
    "here is what i would do",
    "here's my plan",
    "here is my plan",
    "my plan is",
    "the plan is",
    "i plan to ",
];
const PLAN_VERBS: &[&str] = &[
    "edit", "change", "update", "add", "modify", "create", "replace", "rewrite", "fix", "run", "delete",
    "remove", "write", "patch", "rename", "insert", "implement", "refactor", "install", "apply", "make",
];
/// Past tense or a finished answer: this is a report, not a request to start.
const DONE_MARKERS: &[&str] = &["done", "completed", "finished", "has been ", "have been "];
/// "I've reviewed the code" is not a finished job; "I've updated it" is.
const DONE_VERBS: &[&str] = &[
    "updated", "changed", "fixed", "edited", "added", "made", "created", "written", "renamed", "deleted", "removed",
    "applied", "implemented", "replaced", "rewritten", "patched", "installed", "run ", "ran ",
];
/// A plan with its findings and a closing "want me to go ahead?" is 500 to 1,500 characters on a small model.
const MAX_ASK_CHARS: usize = 2000;

/// True when a reply with no tool call asks leave to do the work, or only
/// describes what it would do. Conservative: a short reply, no sign of finished
/// work, a yes/no permission question (never "which / what / where"), or a plan
/// whose sentence names an action. Whether that is a mistake depends on who is
/// there to answer, which the caller decides.
pub fn asked_instead_of_acting(content: &str) -> bool {
    let t = content.trim();
    if t.is_empty() || t.len() > MAX_ASK_CHARS || t.contains("```") {
        return false;
    }
    let lower = t.to_lowercase();
    let did = |p: &str| DONE_VERBS.iter().any(|v| lower.contains(&format!("{p}{v}")));
    if DONE_MARKERS.iter().any(|m| lower.contains(m)) || did("i've ") || did("i have ") {
        return false;
    }
    let last = lower
        .trim_end_matches(['?', '.', '!', ' '])
        .rsplit(['.', '!', '?', '\n'])
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();
    if lower.trim_end().ends_with('?') {
        let wh = ["which ", "what ", "where ", "who ", "when ", "why ", "how "];
        if wh.iter().any(|w| last.starts_with(w)) || last.contains(" or ") {
            return false;
        }
        return PERMISSION_PHRASES.iter().any(|m| last.contains(m));
    }
    // A plan: some sentence promises or conditionally describes an action.
    lower.split(['.', '!', '\n']).any(|sentence| {
        PLAN_PHRASES.iter().any(|p| {
            sentence.find(p).is_some_and(|at| {
                let after = &sentence[at + p.len()..];
                PLAN_VERBS.iter().any(|v| after.starts_with(v) || after.contains(&format!(" {v} ")))
                    || p.contains("plan")
            })
        })
    })
}

/// True when the user's message is an instruction to do something, not a
/// question: it opens with an imperative verb (after "please"), and is not a
/// question. Conservative on purpose.
pub fn is_instruction(user_text: &str) -> bool {
    let lower = user_text.trim().to_lowercase();
    if lower.is_empty() || lower.ends_with('?') || lower.len() > 2000 {
        return false;
    }
    let lower = lower.trim_start_matches("please ").trim_start_matches("now ");
    let first = lower.split_whitespace().next().unwrap_or("");
    matches!(
        first,
        "edit" | "fix" | "change" | "add" | "update" | "rename" | "create" | "write" | "delete" | "remove"
            | "run" | "implement" | "refactor" | "replace" | "make" | "apply" | "install" | "move" | "set"
    )
}

/// Whether the "asked instead of acted" nudge applies. `mode` is the zone's
/// `nudge_ask`: "unattended" (the default), "always" (also when the user's
/// message was an instruction) or "off".
pub fn nudge_ask_applies(mode: Option<&str>, unattended: bool, user_text: &str) -> bool {
    match mode.unwrap_or("unattended") {
        "off" => false,
        "always" => unattended || is_instruction(user_text),
        _ => unattended,
    }
}

/// What the model is told when it asked instead of acting.
pub const ASKED_NUDGE: &str = "Go ahead — do it now with your tools. Nobody is here to answer a \
    yes/no question. Ask with the question tool only if you truly need a decision between options; \
    otherwise carry out the work, then report what you did.";

/// The standing instruction block that teaches a model how this loop works.
/// Injected into the system prompt for any zone that has tools, because a model
/// that doesn't know it will be called again after a tool result has every
/// reason to stop and wait for the user.
///
/// Deliberately short: the models that need it most are the ones that degrade
/// fastest as the system prompt grows.
///
/// `limit` is the user's own `maxToolSteps`, when they set one. With none, the
/// cap is the default backstop and the model is not given a number to plan
/// around: a model told "up to 200 times" budgets its steps; one told nothing
/// works until the job is done (9 Dec review).
pub fn multi_step_preamble(limit: Option<usize>, has_plan_tool: bool, has_context_tool: bool) -> String {
    // The batching line and the loop line both describe what the runtime does
    // (0.18.1): calls in one message run in order within one step, and
    // `runaway` warns on the fourth identical call or the third identical error,
    // and stops the turn at twice that. Telling the model how it is parsed is worth more than telling it
    // to be efficient.
    let times = limit.map(|n| format!(", up to {n} times this turn")).unwrap_or_default();
    let mut s = format!(
        "# Working through a task\n\
         You are running in a loop: every tool result comes back to you and you are called \
         again{times}. Nothing ends the turn except you giving a final answer, so keep working \
         until the task is actually done.\n\
         - Never announce an action without taking it. If you say you will do something, make \
         the tool call in the same message — do not stop and wait to be told to continue.\n\
         - After a tool result, do the next thing or answer. Never reply with an empty message.\n\
         - Put independent tool calls in one message; each step re-sends the whole conversation, \
         so one step with three calls costs a third of three steps with one.\n\
         - When a result has told you something, act on it: do not re-run a search, read or \
         test to check it again. An empty search is an answer too. If a call gives the same \
         result or error twice, change approach — a different query, path or command — or name \
         the blocker. You will be warned when you repeat yourself, and stopped if you keep going.\n\
         - Stop only when the work is finished, or when you need something only the user can \
         give you — then say plainly what you need.\n\
         - Finish with a written answer: what you did, what you found, and anything still \
         outstanding. Tool output on its own is not an answer to the user."
    );
    if has_context_tool {
        s.push_str(
            "\n- Context is finite and `read_context` shows how much of it this chat is using. On \
             a long job, write down what a fresh start would need — plan, findings, paths — \
             before it is lost.",
        );
    }
    if has_plan_tool {
        // Named as progress tracking rather than as planning. The old wording —
        // "for anything that will take more than about three steps, call
        // `update_plan` first with the whole plan" — was the closest thing in
        // the whole prompt to an instruction about planning, and it pointed at
        // the wrong tool: `update_plan` is a checklist for work already under
        // way and needs nobody's agreement, while a request for a plan wants
        // `enter_plan_mode` and the user's approval. A model reading both
        // reached for the one the prompt actually mentioned (0.14.6).
        s.push_str(
            "\n- Keep the user posted on a long job: for anything taking more than about three \
             steps, call `update_plan` with the whole checklist and update it as you finish \
             each step. That is progress reporting on work you are already doing — if the user \
             wants to agree the work *before* it happens, that is `enter_plan_mode` instead.",
        );
    }
    s
}

/// Warning injected once, `WRAPUP_RESERVE` steps from the end of the budget.
pub fn wrapup_nudge(steps_left: usize, max_steps: usize) -> String {
    format!(
        "# Step budget\n\
         You have {steps_left} tool step(s) left of the {max_steps} allowed this turn. Stop \
         starting new lines of work. Do only what is essential to answer, then write your final \
         answer. If you cannot finish, say clearly what is done and what is left."
    )
}

/// Injected on the final step, where the request goes out with no tools at all —
/// so this turn always ends in prose rather than a dangling tool result.
pub fn final_step_nudge(max_steps: usize) -> String {
    format!(
        "# Out of steps\n\
         You have used all {max_steps} tool steps for this turn, and tools are switched off for \
         this message. Answer the user now with what you already have: what you did, what you \
         found, and exactly what remains. Do not say you will continue — you cannot, until the \
         user replies."
    )
}

/// The budget a planning turn gets (0.14.6).
///
/// Planning is the one kind of turn whose entire output is reading: search the
/// web, follow what it returns, read the files, then write the plan a step at a
/// time — each of which is a step of the loop. Held to the ordinary budget, a
/// model planning properly runs out during the research and files whatever it
/// has, which is exactly the thin plan this release exists to stop. Nothing here
/// can change anything on disk, so the usual reason to be miserly does not
/// apply; the ceiling and the cancel button remain the real limits.
///
/// Doubling stops at the default backstop: a user who set 30 gets 60 to plan
/// with, but the 200 default (already more than a plan needs) is not doubled.
pub fn plan_mode_steps(base: usize) -> usize {
    base.saturating_mul(2)
        .min(base.max(DEFAULT_MAX_STEPS))
        .clamp(PLAN_MODE_MIN_STEPS, MAX_MAX_STEPS)
}

/// Floor for a planning turn, so a user who set a small budget for ordinary work
/// does not get a plan written from three searches.
const PLAN_MODE_MIN_STEPS: usize = 24;

/// The last-step nudge for a turn that is *planning*, where tools are not fully
/// withheld: `exit_plan_mode` survives, because a plan mode turn that runs out of
/// budget and answers in prose has produced the one thing the mode exists to
/// prevent — a plan the user cannot edit or approve.
pub fn final_step_plan_nudge(max_steps: usize) -> String {
    format!(
        "# Out of steps\n\
         You have used all {max_steps} tool steps for this turn. Every tool is switched off for \
         this message except the ones that file your plan. Stop researching and call \
         `exit_plan_mode` now with what you have — file the plan even if it is less complete \
         than you wanted, and say what is still open in its context. Do not write the plan out \
         in prose instead: prose is not something the user can edit or approve."
    )
}

/// True when this step should carry the wrap-up warning. `step` is zero-based.
pub fn is_wrapup_step(step: usize, max_steps: usize) -> bool {
    step + WRAPUP_RESERVE == max_steps
}

/// True when this is the last step, which runs with tools disabled.
pub fn is_final_step(step: usize, max_steps: usize) -> bool {
    step + 1 >= max_steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_content_is_a_stall() {
        assert_eq!(classify_stall("", true), Stall::Empty);
        assert_eq!(classify_stall("   \n  ", true), Stall::Empty);
        // Even before any tool ran — a blank first message is never an answer.
        assert_eq!(classify_stall("", false), Stall::Empty);
    }

    /// The exact shape from the bug report: a progress note mid-task.
    #[test]
    fn announced_next_action_is_a_stall() {
        assert_eq!(
            classify_stall("All tabs closed. Now opening the six opportunities.", true),
            Stall::Announced
        );
        assert_eq!(
            classify_stall("Let me read the remaining files.", true),
            Stall::Announced
        );
        assert_eq!(
            classify_stall("I'll check the config next.", true),
            Stall::Announced
        );
        assert_eq!(
            classify_stall("Opening the six opportunities:", true),
            Stall::Announced
        );
    }

    /// Opening a turn by restating the plan is fine — no work is in flight yet
    /// and the model gets its tool call on the next iteration.
    #[test]
    fn intent_before_any_tool_ran_is_not_a_stall() {
        assert_eq!(
            classify_stall("Let me read the remaining files.", false),
            Stall::None
        );
    }

    #[test]
    fn a_real_answer_is_not_a_stall() {
        assert_eq!(
            classify_stall("The config sets the timeout to 30 seconds.", true),
            Stall::None
        );
        // Intent words inside a finished answer don't make it a stall.
        assert_eq!(
            classify_stall(
                "I read all four files. The bug is in parse_args: it drops the last \
                 argument when the list is empty. Let me know if you want the fix applied.",
                true
            ),
            Stall::None
        );
    }

    /// Every common way of handing back to the user must survive, because these
    /// share their opening words with the intent phrases. A false positive here
    /// re-prompts a model that had finished, and it answers again, worse.
    #[test]
    fn handoffs_are_answers_not_stalls() {
        for closer in [
            "Done. Let me know if you want more.",
            "Fixed the parser. Would you like me to run the tests?",
            "That's the whole config. Do you want it applied?",
            "The index is rebuilt. Shall I re-run the search?",
            "Anything else you need?",
        ] {
            assert_eq!(classify_stall(closer, true), Stall::None, "{closer}");
        }
    }

    /// Ordinary findings that merely mention a verb of action are answers —
    /// including the ones that open with a gerund, which is why bare gerunds are
    /// not in [`INTENT_PREFIXES`].
    #[test]
    fn prose_about_actions_is_not_an_announcement() {
        for answer in [
            "The crash happens when reading the file.",
            "The bug appears when opening a second tab.",
            "Searching the index is what makes it slow.",
            "Running the suite takes four minutes.",
            "Reading the config twice was the bug.",
        ] {
            assert_eq!(classify_stall(answer, true), Stall::None, "{answer}");
        }
    }

    /// Length alone rescues a long answer that happens to end mid-thought.
    #[test]
    fn long_answers_are_never_announcements() {
        let long = format!("{} Let me continue.", "x".repeat(MAX_ANNOUNCEMENT_CHARS));
        assert_eq!(classify_stall(&long, true), Stall::None);
    }

    #[test]
    fn asking_leave_is_detected() {
        for t in [
            "Shall I go ahead and edit the file?",
            "I found the bug in parse_args. Would you like me to fix it?",
            "Do you want me to update the config now?",
            "I can make that change. Want me to proceed?",
            "I would edit src/main.rs to add the flag, then run the tests.",
            "Here's what I would do: change the timeout to 30 and update the docs.",
            "I'll update the README and add the missing section.",
            // 15 Dec, real Qwen runs told to ask first: findings, a plan, then the question.
            "I've reviewed the code. `clamp` and `slug` are never used.\n\n**Proposed plan:**\n1. Delete `clamp` and `slug` from `app/utils.py`.\n2. Run the tests.\n\nI'd rather not delete code unattended without your sign-off — want me to go ahead?",
            "I checked the repo.\n\n1. Rename the directory to `shop/`.\n2. Update the import in `tests/test_orders.py`.\n\nShall I go ahead?",
        ] {
            assert!(asked_instead_of_acting(t), "{t}");
        }
    }

    #[test]
    fn real_answers_and_decisions_are_left_alone() {
        for t in [
            "Which database should I use, Postgres or SQLite?",
            "What should the file be called?",
            "I've updated the config and the tests pass. Shall I also bump the version?",
            "Done. Let me know if you want more.",
            "The timeout is 30 seconds.",
            "It will take about four minutes to run.",
            "Would you like to use tabs or spaces?",
            "",
        ] {
            assert!(!asked_instead_of_acting(t), "{t}");
        }
        assert!(!asked_instead_of_acting(&format!("{} Shall I go ahead?", "x".repeat(2100))));
    }

    #[test]
    fn instruction_and_mode() {
        assert!(is_instruction("Fix the typo in README.md"));
        assert!(is_instruction("please rename foo to bar"));
        assert!(!is_instruction("Why is the build slow?"));
        assert!(!is_instruction("Can you fix the typo?"));
        assert!(!nudge_ask_applies(None, false, "fix it"));
        assert!(nudge_ask_applies(None, true, "hi"));
        assert!(nudge_ask_applies(Some("always"), false, "fix it"));
        assert!(!nudge_ask_applies(Some("always"), false, "what is this?"));
        assert!(!nudge_ask_applies(Some("off"), true, "fix it"));
    }

    #[test]
    fn budget_is_clamped_both_ways() {
        assert_eq!(clamp_steps(0), MIN_MAX_STEPS);
        assert_eq!(clamp_steps(100_000), MAX_MAX_STEPS);
        assert_eq!(clamp_steps(30), 30);
        assert_eq!(clamp_steps(DEFAULT_MAX_STEPS), DEFAULT_MAX_STEPS);
    }

    /// The number is stated only when the user chose it; the default backstop is
    /// not a budget for the model to plan around.
    #[test]
    fn the_preamble_names_a_limit_only_when_one_was_set() {
        assert!(multi_step_preamble(Some(30), false, false).contains("up to 30 times this turn"));
        let unset = multi_step_preamble(None, false, false);
        assert!(!unset.contains("times this turn"), "{unset}");
        assert!(unset.contains("called again. Nothing ends the turn"), "{unset}");
    }

    #[test]
    fn planning_doubles_a_small_budget_but_not_the_backstop() {
        assert_eq!(plan_mode_steps(30), 60);
        assert_eq!(plan_mode_steps(4), PLAN_MODE_MIN_STEPS);
        assert_eq!(plan_mode_steps(DEFAULT_MAX_STEPS), DEFAULT_MAX_STEPS);
        assert_eq!(plan_mode_steps(500), 500);
    }

    /// The last two steps of any budget are the warned step and the forced
    /// answer, and they are never the same step.
    #[test]
    fn wrapup_precedes_the_final_step() {
        let max = 10;
        assert!(is_wrapup_step(8, max));
        assert!(!is_wrapup_step(7, max));
        assert!(!is_wrapup_step(9, max));
        assert!(is_final_step(9, max));
        assert!(!is_final_step(8, max));
    }

    /// At the floor the phases must still be distinct and in range.
    #[test]
    fn phases_hold_at_the_minimum_budget() {
        let max = MIN_MAX_STEPS;
        let wrapup: Vec<usize> = (0..max).filter(|s| is_wrapup_step(*s, max)).collect();
        let final_: Vec<usize> = (0..max).filter(|s| is_final_step(*s, max)).collect();
        assert_eq!(wrapup, vec![max - 2]);
        assert_eq!(final_, vec![max - 1]);
    }
}
