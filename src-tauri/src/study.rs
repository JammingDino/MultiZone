//! Study mode — a project for learning a body of material rather than working
//! on it. NotebookLM is the reference for the source handling; the difference
//! is that the sources never leave the machine.
//!
//! Three things live here:
//!
//! - **The mode.** A per-project flag. A chat in a study project answers from
//!   the project's own sources and nothing else: the web tools are withheld —
//!   from the request and again at the executor, as plan mode does — and the
//!   prompt makes "the sources don't cover this" an answer rather than a
//!   failure. A study tool that quietly fills a gap from the model's own
//!   knowledge is worse than none, because the gap is invisible exactly where
//!   the learner is least able to catch it.
//!
//! - **The study state.** Flashcard decks, quizzes and cheat sheets the model
//!   generates are stored per project, not left in the transcript: every card
//!   carries an SM-2 schedule, every quiz answer is kept, and a cheat sheet is
//!   a document both the model and the learner can revise. That record is what
//!   makes this a study tool rather than a chat with a document.
//!
//! - **The scheduler.** SM-2, which is old, simple and good enough. Four
//!   grades rather than six, because nobody can tell a 3 from a 4 at speed.

use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::llm::types::Tool;
use crate::tools::{ToolContext, ToolId};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// A deck or quiz larger than this is a chapter transcribed, not a set
/// someone can sit down and work through.
pub const MAX_ITEMS: usize = 40;
/// Per-field ceiling. A card's back is an answer, not an essay.
const MAX_FIELD_CHARS: usize = 2_000;
/// A cheat sheet fits on a page or two. Past this it is the notes again.
pub const MAX_SHEET_CHARS: usize = 30_000;
const DAY_MS: i64 = 86_400_000;
/// A card graded "Again" comes back in the same sitting, not tomorrow.
const RELEARN_MS: i64 = 10 * 60_000;
const MIN_EASE: f64 = 1.3;

/// The web tools a study chat does not get. The sources are the project's;
/// a search engine is somebody else's.
pub(crate) const WITHHELD: &[&str] = &[
    "smart_search",
    "smart_fetch",
    "smart_crawl",
    "http_request",
    "web_search",
    "extract_url",
];

pub fn withholds(name: &str) -> bool {
    WITHHELD.contains(&name)
}

// ─── The mode ────────────────────────────────────────────────────────────────

/// The project this chat studies, if its project is marked for study.
pub async fn study_project_for_chat(db: &SqlitePool, chat_id: &str) -> Option<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT p.id FROM chats c JOIN projects p ON p.id = c.project_id
         WHERE c.id = ?1 AND p.study_mode = 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

/// Apply study mode to a built toolset. Returns whether the chat is studying.
///
/// The web tools go; the project's knowledge search comes in whether or not
/// the chat ticked "use knowledge", because in a study project the sources are
/// the point; and the study tools are added. Called beside `apply_plan_mode`
/// at every place the toolset is rebuilt.
pub async fn apply(db: &SqlitePool, chat_id: &str, ctx: &ToolContext, tools: &mut Vec<Tool>) -> bool {
    let Some(project_id) = study_project_for_chat(db, chat_id).await else {
        return false;
    };
    tools.retain(|t| !withholds(&t.function.name));
    if crate::knowledge::has_index(db, &project_id).await {
        if !tools.iter().any(|t| t.function.name == "search_local_files") {
            tools.push(crate::tools::knowledge::definition());
        }
    } else if ctx.project_dir.is_some() {
        // Not indexed (a fresh install has no embedding model): the sources can
        // still be read, so the zone gets the read-only file tools it lacks.
        for d in [ToolId::FileSystem, ToolId::FileSearch].iter().flat_map(|t| t.definitions(ctx)) {
            let name = &d.function.name;
            if crate::tools::presets::read_only_allows(name) && !tools.iter().any(|t| &t.function.name == name) {
                tools.push(d);
            }
        }
    }
    tools.extend(crate::tools::study::definitions());
    true
}

/// What a withheld web call gets back instead of a result.
pub fn refusal(name: &str) -> String {
    serde_json::json!({
        "error": format!(
            "`{name}` is not available in a study project: answers come from the project's own \
             sources only. If they do not cover the question, say so."
        )
    })
    .to_string()
}

/// The standing instructions for a study chat. `indexed` says whether the
/// project's sources are searchable yet; without an index the honest answer
/// to almost everything is "set the sources up first", and the model has to
/// be told that rather than left to improvise from memory.
pub fn preamble(indexed: bool, has_diagrams: bool) -> String {
    let sources = if indexed {
        "The sources are this project's indexed files. Search them with `search_local_files` \
         before answering anything about the material — every time, even when you think you \
         know — and read a file directly when a passage needs its surroundings."
    } else {
        "This project's sources are not indexed yet, so you cannot search them. Say so, and \
         tell the user to read the files (the Study tab, or Knowledge in the project's \
         settings). Until then read the files in the project directory \
         (`glob`, `grep`, `read`) when you have those tools; you may not answer from memory."
    };
    let mind_map = if has_diagrams {
        "\n- A mind map or concept map: `draw_diagram` with a Mermaid `mindmap`, built from \
         what the sources say."
    } else {
        ""
    };
    format!(
        "# Study mode\n\
         This project is for learning a body of material. {sources}\n\n\
         ## Grounding — the rule that matters most\n\
         - Answer only from the sources. Cite every claim inline with its `[n]` ref. Files the user \
         attaches to a message are sources too.\n\
         - When the sources do not cover something, say exactly that: \"The sources don't cover \
         this.\" Do not fill the gap from your own knowledge — a gap the learner cannot see is \
         worse than one they can. If they then ask for general knowledge explicitly, give it, \
         labelled as not from their sources.\n\
         - When the sources disagree or are ambiguous, show both and say which says what.\n\n\
         ## Study tools\n\
         - `make_flashcards` when the user wants cards, or to revise. One fact per card, the \
         front a question that has one answer. The cards are kept and scheduled for review.\n\
         - `make_quiz` when they want to test themselves. Multiple choice, one correct option, \
         plausible distractors drawn from the same material, an explanation that cites.\n\
         - `make_cheatsheet` when they want a cheat sheet, summary sheet or formula sheet: one \
         dense Markdown page — short headed sections, tables, bullet lists, key formulas — that \
         they keep open beside the chat; an HTML or SVG page (`format`) when a diagram or a \
         colour-coded layout says it better. Pass `set_id` to revise one that exists rather \
         than making a second.\n\
         - `study_progress` to see what has been missed before deciding what to teach or quiz \
         next.{mind_map}\n\
         - `scratchpad_write` to put a diagram or working notes on the project's scratchpad, \
         the page the learner keeps beside the chat: a mind map or timeline goes there as a \
         ```mermaid fence.\n\
         - A study guide, briefing, FAQ or timeline is a well-structured answer in Markdown, \
         cited like any other.\n\
         Search first, then generate: a card or question you cannot cite does not belong in \
         the set.\n\n\
         ## Math in study sets\n\
         Write math as `$…$` inline and `$$…$$` for display in every field — questions, \
         options, answers, explanations, sheets. Tool arguments are JSON, so every LaTeX \
         backslash is doubled: `\"$\\\\frac{{a}}{{b}}$\"`. A single one (`\"$\\frac{{a}}{{b}}$\"`) \
         arrives as a form feed followed by `rac`."
    )
}

// ─── Study tools: mind map, study guide, briefing, FAQ, timeline ────────────

/// A study tool: a turn asked for in a few words, with the instructions that
/// hold it to the sources sent to the model unseen. The deck, quiz and sheet
/// have tools that store what they make. These are answers in Markdown — the
/// mind map and timeline also go on the scratchpad — so what they need is the
/// prompt.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudyTool {
    pub kind: &'static str,
    pub label: &'static str,
    /// What the message says in the chat, `{topic}` filled in.
    pub ask: &'static str,
    /// What the model is told on top, unseen.
    pub instructions: &'static str,
}

const GROUNDED: &str = "Search this project's sources first (`search_local_files`), more than once if \
     the topic is broad, and read a file where a passage needs its surroundings. Use only what the \
     sources say and cite every point with its `[n]`. Where the sources do not cover part of it, \
     write \"The sources don't cover this.\" for that part rather than filling it in.";

pub fn study_tools() -> Vec<StudyTool> {
    vec![
        StudyTool {
            kind: "probe",
            label: "Find my level",
            ask: "Find my level in {topic}.",
            instructions: "Make a level check: call `make_quiz` with `probe: true`. Choose 3 to 5 topics \
                 the sources cover and write them in teaching order, foundations first, because that \
                 order becomes the learner's curriculum. For each topic write exactly three \
                 questions, at difficulty 1 (a basic fact), 2 (using an idea) and 3 (connecting or \
                 applying ideas), each with `topic` set to the topic's short name, the same for all \
                 three. Pass `requires`: for each topic, the other topics a learner must know before \
                 it (`{\"MOSFET\": [\"Doping\"]}`), only real dependencies, so the curriculum is a \
                 graph and topics that don't depend on each other can be learnt in either order. Every question and its right answer must come from the sources, with \
                 `source` set. The app asks them adaptively, harder after a right answer and easier \
                 after a wrong one, so don't list the questions or answers in your reply: say in one \
                 line that the level check is ready.",
        },
        StudyTool {
            kind: "mind_map",
            label: "Mind map",
            ask: "Make a mind map of {topic}.",
            instructions: "Make it a Mermaid `mindmap`: the topic at the root, 3 to 6 main branches, \
                 2 to 4 short leaves on each, every label taken from the sources and written as \
                 plain words (no brackets, parentheses or quotes: a mindmap reads those as node \
                 shapes and fails to draw). Put it on the project's scratchpad with \
                 `scratchpad_write`, in a ```mermaid fence; if you have `draw_diagram`, draw the \
                 same source in the chat too, and if not, don't mention it. A diagram cannot carry \
                 citations, so in your reply list each branch with the `[n]` it came from.",
        },
        StudyTool {
            kind: "study_guide",
            label: "Study guide",
            ask: "Write a study guide for {topic}.",
            instructions: "Write it in Markdown: the key concepts, each explained in two or three \
                 sentences; a glossary of the key terms; then five review questions with short \
                 answers. Every point cited.",
        },
        StudyTool {
            kind: "briefing",
            label: "Briefing",
            ask: "Write a briefing on {topic}.",
            instructions: "Write a briefing document in Markdown: an executive summary of the main \
                 themes and the most important facts first, then a section for each theme, with a \
                 short quote from the sources where it says it best. Every point cited.",
        },
        StudyTool {
            kind: "faq",
            label: "FAQ",
            ask: "Write an FAQ about {topic}.",
            instructions: "Write 6 to 10 questions a learner would ask, as Markdown headings, each \
                 answered from the sources in one to three sentences with its citation. Only \
                 questions the sources answer, unless one the learner would surely ask is not \
                 covered: then keep it and say so.",
        },
        StudyTool {
            kind: "timeline",
            label: "Timeline",
            ask: "Make a timeline of {topic}.",
            instructions: "List every dated event the sources give, oldest first, as a Markdown table \
                 (date | event | source) with each source as its `[n]`. Use only dates the sources \
                 state; never infer one. With three or more events, also make them a Mermaid \
                 `timeline` and put it on the project's scratchpad with `scratchpad_write`, in a \
                 ```mermaid fence; if you have `draw_diagram`, draw it in the chat too, and if not, \
                 don't mention it.",
        },
    ]
}

/// The two parts a study tool's turn sends: what the chat shows, and the
/// instructions the model reads. `None` for an unknown kind.
pub fn study_tool_parts(kind: &str, topic: Option<&str>) -> Option<(String, String)> {
    let tool = study_tools().into_iter().find(|t| t.kind == kind)?;
    let topic = topic.map(str::trim).filter(|t| !t.is_empty()).unwrap_or("these sources");
    Some((tool.ask.replace("{topic}", topic), format!("{} {}", tool.instructions, GROUNDED)))
}

// ─── Probe → Plan → Teach ────────────────────────────────────────────────────

/// One question of a level check, with the learner's first answer to it:
/// right or not, and its place in the order the answers were given. Only the
/// first answer counts: the check measures what they knew, not a retry.
#[derive(Debug, Clone)]
pub struct ProbeItem {
    pub id: String,
    pub question: String,
    pub options: Vec<String>,
    pub topic: String,
    pub difficulty: i64,
    pub first: Option<(bool, i64)>,
    /// When that first answer was given (ms): spaced reviews count from it.
    pub answered_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeTopic {
    pub name: String,
    /// known (every answer right), unknown (none right), edge (some of each:
    /// where what they know ends) or untested.
    pub status: &'static str,
    pub asked: usize,
    pub right: usize,
    /// The topics to know first, by name: the curriculum's edges.
    pub requires: Vec<String>,
    /// A known topic's next spaced review (ms), on the cards' intervals.
    pub review_at: Option<i64>,
    /// That review has come due.
    pub due: bool,
}

/// The next question, without its answer: `POST /api/study/questions/:id/answer`
/// says whether it was right.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeQuestion {
    pub id: String,
    pub question: String,
    pub options: Vec<String>,
    pub topic: String,
    pub difficulty: i64,
}

/// A "Teach next" turn: the message shown, and the instructions sent unseen.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeachStep {
    pub topic: String,
    pub text: String,
    pub instructions: String,
    /// A spaced review of a known topic rather than teaching a new one.
    pub review: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeState {
    pub set_id: String,
    pub title: String,
    /// In teaching order, foundations first: the order the questions were written in.
    pub topics: Vec<ProbeTopic>,
    pub asked: usize,
    pub next: Option<ProbeQuestion>,
    pub done: bool,
    /// The curriculum as a Mermaid flowchart, each topic coloured by its status.
    pub curriculum: String,
    /// A known topic due for review first; else the first topic not yet known
    /// whose prerequisites are all known, ready to teach; none while every tested topic is known.
    pub teach: Option<TeachStep>,
}

fn topic_order(items: &[ProbeItem]) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    for i in items {
        if !names.contains(&i.topic.as_str()) {
            names.push(&i.topic);
        }
    }
    names
}

fn topic_status(items: &[&ProbeItem]) -> &'static str {
    let answers: Vec<bool> = items.iter().filter_map(|i| i.first.map(|f| f.0)).collect();
    match (answers.contains(&true), answers.contains(&false)) {
        (false, false) => "untested",
        (true, false) => "known",
        (false, true) => "unknown",
        (true, true) => "edge",
    }
}

/// The next question in one topic. It starts nearest the middle level; after a
/// right answer it goes a level up, after a wrong one a level down. When there
/// is no question at that level it takes the one beyond, unless a level between
/// was answered. With none left the topic is settled: right at the top, wrong at
/// the bottom, or the edge found between two levels.
fn next_in_topic<'a>(items: &[&'a ProbeItem]) -> Option<&'a ProbeItem> {
    let open = items.iter().copied().filter(|i| i.first.is_none());
    match items.iter().filter_map(|i| i.first.map(|(ok, seq)| (seq, ok, i.difficulty))).max() {
        None => open.min_by_key(|i| ((i.difficulty - 2).abs(), i.difficulty)),
        Some((_, ok, d)) => {
            let away = |i: &ProbeItem| if ok { i.difficulty - d } else { d - i.difficulty };
            let next = open.filter(|i| away(i) > 0).min_by_key(|i| away(i))?;
            let crossed = items.iter().any(|i| i.first.is_some() && away(i) > 0 && away(i) < away(next));
            (!crossed).then_some(next)
        }
    }
}

/// The prerequisite edges the model gave (`{topic: [topics it requires]}`),
/// cleaned into a DAG over `names`: unknown names and self-edges are dropped,
/// and so is any edge that would close a cycle, earlier topics' edges kept first.
/// `out[i]` holds the indexes topic `i` requires.
pub fn prerequisite_dag(names: &[&str], requires: &serde_json::Value) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); names.len()];
    // Does `from` already require `to`, directly or through others?
    fn reaches(out: &[Vec<usize>], from: usize, to: usize) -> bool {
        let (mut stack, mut seen) = (vec![from], vec![false; out.len()]);
        while let Some(n) = stack.pop() {
            if n == to {
                return true;
            }
            if !std::mem::replace(&mut seen[n], true) {
                stack.extend(&out[n]);
            }
        }
        false
    }
    for (i, name) in names.iter().enumerate() {
        let Some(reqs) = requires.get(*name).and_then(|v| v.as_array()) else { continue };
        for r in reqs.iter().filter_map(|r| r.as_str()) {
            let Some(j) = names.iter().position(|n| n.eq_ignore_ascii_case(r.trim())) else { continue };
            if j != i && !out[i].contains(&j) && !reaches(&out, j, i) {
                out[i].push(j);
            }
        }
    }
    out
}

/// When a known topic is next due for review, on the cards' spaced intervals:
/// the level check finding it known, and each right Teach next check after,
/// is a "Good" review; a wrong check starts it over. None while not known.
fn review_at(of: &[&ProbeItem], checks: &[&ProbeItem], known: bool) -> Option<i64> {
    if !known {
        return None;
    }
    let mut events: Vec<(i64, bool, i64)> = Vec::new();
    if topic_status(of) == "known" {
        let last = of.iter().filter_map(|i| i.first.map(|f| (f.1, i.answered_at))).max()?;
        events.push((last.0, true, last.1));
    }
    events.extend(checks.iter().filter_map(|i| i.first.map(|(ok, seq)| (seq, ok, i.answered_at))));
    events.sort();
    let fresh = || Schedule { ease: 2.5, interval_days: 0.0, repetitions: 0, lapses: 0 };
    let (mut sched, mut last) = (fresh(), None);
    for (_, ok, at) in events {
        if ok {
            sched = schedule(sched, Grade::Good);
            last = Some(at);
        } else {
            (sched, last) = (fresh(), None);
        }
    }
    last.map(|at| at + (sched.interval_days * DAY_MS as f64) as i64)
}

/// Where a level check stands. Topic by topic, in teaching order: each is
/// probed until it settles, then the next one starts.
pub fn probe_state_of(set_id: &str, title: &str, items: &[ProbeItem], requires: &serde_json::Value, now: i64) -> ProbeState {
    let names = topic_order(items);
    let dag = prerequisite_dag(&names, requires);
    let mut topics = Vec::new();
    let mut next = None;
    for (n, name) in names.iter().enumerate() {
        let (checks, of): (Vec<&ProbeItem>, Vec<&ProbeItem>) =
            items.iter().filter(|i| i.topic == *name).partition(|i| i.difficulty == CHECK_DIFFICULTY);
        if next.is_none() {
            next = next_in_topic(&of);
        }
        // The latest answered Teach next check decides: right, the topic is
        // known now; wrong, it is what the level check found, at best partly known.
        let taught = checks.iter().filter_map(|i| i.first).max_by_key(|f| f.1).map(|f| f.0);
        let status = match (taught, topic_status(&of)) {
            (Some(true), _) => "known",
            (Some(false), "known") => "edge",
            (_, found) => found,
        };
        let review_at = review_at(&of, &checks, status == "known");
        topics.push(ProbeTopic {
            name: name.to_string(),
            status,
            asked: of.iter().filter(|i| i.first.is_some()).count(),
            right: of.iter().filter(|i| matches!(i.first, Some((true, _)))).count(),
            requires: dag[n].iter().map(|&j| names[j].to_string()).collect(),
            review_at,
            due: review_at.is_some_and(|at| at <= now),
        });
    }
    let known = |name: &String| topics.iter().any(|t| &t.name == name && t.status == "known");
    let to_learn = |t: &&ProbeTopic| t.status == "unknown" || t.status == "edge";
    let teach = topics
        .iter()
        .filter(|t| t.due)
        .min_by_key(|t| t.review_at)
        .map(|t| review_step(set_id, &t.name))
        .or_else(|| {
            topics
                .iter()
                .filter(to_learn)
                .find(|t| t.requires.iter().all(known))
                // Prerequisites the check never settled: fall back to the first not known.
                .or_else(|| topics.iter().find(to_learn))
                .map(|t| teach_step(set_id, &t.name, &topics))
        });
    ProbeState {
        set_id: set_id.to_string(),
        title: title.to_string(),
        asked: topics.iter().map(|t| t.asked).sum(),
        curriculum: curriculum_mermaid(&topics, teach.as_ref().map(|t| t.topic.as_str()), requires.is_object()),
        done: next.is_none(),
        next: next.map(|i| ProbeQuestion {
            id: i.id.clone(),
            question: i.question.clone(),
            options: i.options.clone(),
            topic: i.topic.clone(),
            difficulty: i.difficulty,
        }),
        topics,
        teach,
    }
}

/// The curriculum drawn as a graph: each topic marked by what the check found,
/// the one "Teach next" would take marked "next", and an arrow from each
/// prerequisite to the topic needing it. A level check made before
/// prerequisites (`graph` false) is drawn as the chain in teaching order.
pub fn curriculum_mermaid(topics: &[ProbeTopic], next: Option<&str>, graph: bool) -> String {
    let label = |s: &str| s.replace('"', "#quot;").replace('<', "#lt;").replace('>', "#gt;");
    let mut out = String::from("flowchart TD\n");
    for (i, t) in topics.iter().enumerate() {
        let word = match t.status {
            "known" if t.due => "known · review due",
            "known" => "known",
            "edge" => "partly known",
            "unknown" => "to learn",
            _ => "not checked yet",
        };
        let mark = if next == Some(t.name.as_str()) { " · next" } else { "" };
        out += &format!("  t{i}[\"{}. {}<br/><i>{word}{mark}</i>\"]:::{}\n", i + 1, label(&t.name), t.status);
        if !graph && i > 0 {
            out += &format!("  t{} --> t{i}\n", i - 1);
        }
        for r in &t.requires {
            if let Some(j) = topics.iter().position(|o| &o.name == r) {
                out += &format!("  t{j} --> t{i}\n");
            }
        }
    }
    out += "  classDef known fill:#16a34a33,stroke:#16a34a\n\
            \x20 classDef edge fill:#f59e0b33,stroke:#f59e0b\n\
            \x20 classDef unknown fill:#dc262633,stroke:#dc2626\n\
            \x20 classDef untested stroke-dasharray:4 3\n";
    out
}

/// The difficulty a Teach next check question is stored at, in its level
/// check: never asked by the check itself, and only ever moving its topic to known.
pub const CHECK_DIFFICULTY: i64 = 0;

/// Words that may sit around a typed answer without changing it ("I think C").
const ANSWER_FILLER: &[&str] = &[
    "i", "think", "it's", "its", "it", "is", "i'd", "say", "i'll", "go", "with", "pick", "choose",
    "maybe", "probably", "answer", "my", "the", "option", "choice", "guess", "ok", "okay", "hmm",
];

/// The option a reply names, when the reply is nothing but a letter answer
/// ("B", "b)", "I think C"): one letter A–D and only filler around it.
/// Deliberately narrow, like [`crate::plans::reads_as_approval`]: a reply
/// with anything more ("B, but why not A?") is a message, not an answer.
pub fn reads_as_letter_answer(text: &str) -> Option<i64> {
    let lower = text.to_lowercase().replace(['\u{2019}', '\u{02BC}'], "'");
    if lower.chars().count() > 30 || lower.contains('?') {
        return None;
    }
    let cleaned: String = lower
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' || c.is_whitespace() { c } else { ' ' })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.len() > 6 {
        return None;
    }
    let mut letter = None;
    for w in words {
        match w {
            "a" | "b" | "c" | "d" if letter.is_none() => letter = Some(w.as_bytes()[0] - b'a'),
            _ if ANSWER_FILLER.contains(&w) => {}
            _ => return None,
        }
    }
    letter.map(i64::from)
}

/// The Teach next check question the last turn asked and nobody has answered
/// yet: a `make_quiz` `check_for` result among the tool results since the
/// chat's latest stored user message.
pub async fn pending_check(db: &SqlitePool, chat_id: &str) -> Option<(String, usize)> {
    let results: Vec<(String,)> = sqlx::query_as(
        "SELECT content FROM messages WHERE chat_id = ?1 AND role = 'tool' AND created_at >=
           COALESCE((SELECT MAX(created_at) FROM messages WHERE chat_id = ?1 AND role = 'user'), 0)
         ORDER BY created_at DESC",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await
    .ok()?;
    let id = results.iter().find_map(|(content,)| {
        let parts: Vec<serde_json::Value> = serde_json::from_str(content).ok()?;
        parts.iter().filter_map(|p| p.get("text")?.as_str()).find_map(|t| {
            let r: serde_json::Value = serde_json::from_str(t).ok()?;
            match r.get("questions")?.as_array()?.as_slice() {
                [q] if r.get("set_id").is_some() => q.get("id")?.as_str().map(String::from),
                _ => None,
            }
        })
    })?;
    let (options,): (String,) = sqlx::query_as(
        "SELECT options FROM study_questions q WHERE id = ?1 AND difficulty = ?2
           AND NOT EXISTS (SELECT 1 FROM study_attempts a WHERE a.question_id = q.id)",
    )
    .bind(&id)
    .bind(CHECK_DIFFICULTY)
    .fetch_optional(db)
    .await
    .ok()??;
    let n = serde_json::from_str::<Vec<String>>(&options).map_or(0, |o| o.len());
    Some((id, n))
}

/// The turn that teaches one topic, told what the check found so it builds on
/// what is known and stops before the topics after it. Its check question goes
/// through `make_quiz` with `check_for`, so the answer is recorded against the topic.
pub fn teach_step(set_id: &str, topic: &str, topics: &[ProbeTopic]) -> TeachStep {
    let list = |status: &str| {
        let names: Vec<&str> = topics.iter().filter(|t| t.status == status).map(|t| t.name.as_str()).collect();
        if names.is_empty() { "none".to_string() } else { names.join(", ") }
    };
    TeachStep {
        topic: topic.to_string(),
        text: format!("Teach me {topic}."),
        instructions: format!(
            "The learner's level check found these topics known: {}; partly known: {}; still to learn: {}. \
             Teach \"{topic}\" now, starting from what they already know. One step, not the whole \
             course: explain its core idea in a few short paragraphs, with a worked example if the \
             sources have one, and leave the later topics for later. End with exactly one check \
             question on what you just taught: call `make_quiz` with `check_for: \"{set_id}\"`, \
             `title: \"Check: {topic}\"` and one question, a full sentence ending in a question mark, \
             with four options (A to D), `topic: \"{topic}\"`, its answer, explanation and source. \
             The learner answers it on the card it shows; a right answer marks the topic known. \
             Don't write the question, options or answer in your message. This step is not done until \
             that `make_quiz` call has returned: never say a check question is ready without making \
             the call in this turn, even if you made one earlier in the chat. {GROUNDED}",
            list("known"),
            list("edge"),
            list("unknown"),
        ),
        review: false,
    }
}

/// A spaced review of a topic the learner knew: a short recap and a fresh check
/// question, so a right answer pushes the next review further out.
pub fn review_step(set_id: &str, topic: &str) -> TeachStep {
    TeachStep {
        topic: topic.to_string(),
        text: format!("Review {topic}."),
        instructions: format!(
            "A spaced review: the learner knew \"{topic}\" when it was last checked, and it is due again. \
             Recap its core idea from the sources in two or three sentences, nothing new. Then ask exactly one \
             check question on it: call `make_quiz` with `check_for: \"{set_id}\"`, `title: \"Review: {topic}\"` \
             and one question, a full sentence ending in a question mark, with four options (A to D), \
             `topic: \"{topic}\"`, its answer, explanation and source; not a question asked before. The learner \
             answers it on the card it shows: right, the next review is further off; wrong, the topic is back to \
             learn. Don't write the question, options or answer in your message, and make the call in this turn. {GROUNDED}"
        ),
        review: true,
    }
}

pub async fn probe_state(db: &SqlitePool, set_id: &str) -> AppResult<ProbeState> {
    let set = get_set(db, set_id).await?;
    if set.kind != "probe" {
        return Err(AppError::NotFound(format!("level check {set_id}")));
    }
    probe_state_in(db, &set).await
}

/// [`probe_state`] of a level check the reader has already been let see.
async fn probe_state_in(db: &SqlitePool, set: &StudySet) -> AppResult<ProbeState> {
    let rows: Vec<(String, String, String, String, i64, Option<bool>, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT q.id, q.question, q.options, COALESCE(q.topic, ''), COALESCE(q.difficulty, 2),
           (SELECT a.correct FROM study_attempts a WHERE a.question_id = q.id ORDER BY a.rowid LIMIT 1),
           (SELECT MIN(a.rowid) FROM study_attempts a WHERE a.question_id = q.id),
           (SELECT a.answered_at FROM study_attempts a WHERE a.question_id = q.id ORDER BY a.rowid LIMIT 1)
         FROM study_questions q WHERE q.set_id = ?1 ORDER BY q.ordinal",
    )
    .bind(&set.id)
    .fetch_all(db)
    .await?;
    let items: Vec<ProbeItem> = rows
        .into_iter()
        .map(|(id, question, options, topic, difficulty, correct, seq, at)| ProbeItem {
            id,
            question,
            options: serde_json::from_str(&options).unwrap_or_default(),
            topic,
            difficulty,
            first: correct.zip(seq),
            answered_at: at.unwrap_or(0),
        })
        .collect();
    // A level check keeps the model's prerequisite edges in its (otherwise unused) body.
    let body: Option<String> = sqlx::query_scalar("SELECT body FROM study_sets WHERE id = ?1").bind(&set.id).fetch_one(db).await?;
    let requires = body.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default();
    Ok(probe_state_of(&set.id, &set.title, &items, &requires, now_ts()))
}

// ─── State ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct StudySet {
    pub id: String,
    pub project_id: String,
    pub chat_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub created_at: i64,
    /// Cards in a deck, questions in a quiz.
    pub item_count: i64,
    /// Cards due now (decks only).
    pub due_count: i64,
    /// Questions answered at least once, and of those, how many were right
    /// on the latest attempt (quizzes only).
    pub answered: i64,
    pub correct: i64,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct StudyCard {
    pub id: String,
    pub set_id: String,
    pub ordinal: i64,
    pub front: String,
    pub back: String,
    pub source: Option<String>,
    pub ease: f64,
    pub interval_days: f64,
    pub repetitions: i64,
    pub lapses: i64,
    pub due_at: i64,
    pub last_reviewed_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudyQuestion {
    pub id: String,
    pub set_id: String,
    pub ordinal: i64,
    pub question: String,
    pub options: Vec<String>,
    pub answer_index: i64,
    pub explanation: Option<String>,
    pub source: Option<String>,
    /// The latest answer given, if any.
    pub last_choice: Option<i64>,
    pub attempts: i64,
    pub wrong: i64,
    /// A probe question's topic and difficulty (1 basic, 2 working, 3 deep).
    pub topic: Option<String>,
    pub difficulty: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudySetDetail {
    pub set: StudySet,
    pub cards: Vec<StudyCard>,
    pub questions: Vec<StudyQuestion>,
    /// A cheat sheet's Markdown, and when it last changed (cheat sheets only).
    pub body: Option<String>,
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudyOverview {
    pub project_id: String,
    pub indexed: bool,
    pub due_count: i64,
    pub card_count: i64,
    /// When the next card not yet due comes due, for "nothing due — next in 3h".
    pub next_due_at: Option<i64>,
    pub sets: Vec<StudySet>,
    /// Each indexed source and whether it has been studied (see `coverage`).
    pub sources: Vec<SourceCoverage>,
    /// Level checks with known topics due for a spaced review, most overdue first,
    /// each with the review turn to send to its chat (its `teach`, which puts a due review first).
    pub reviews: Vec<TopicReview>,
    /// When the next topic not yet due comes due.
    pub next_review_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicReview {
    pub set_id: String,
    pub chat_id: Option<String>,
    /// Every topic of the check now due.
    pub topics: Vec<String>,
    pub step: TeachStep,
}

/// How far one source has been studied. A source counts as studied once a
/// card or quiz question names it as its source, or an answer in one of the
/// project's chats cited it: the two things the app can see happen, rather
/// than a guess at what was read.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceCoverage {
    /// As the index stores it, relative to the project directory.
    pub path: String,
    /// Cards and quiz questions made from it.
    pub items: i64,
    /// Answers that cited it.
    pub cited: i64,
    pub studied: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewCard {
    pub front: String,
    pub back: String,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NewQuestion {
    pub question: String,
    pub options: Vec<String>,
    pub answer_index: i64,
    pub explanation: Option<String>,
    pub source: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub difficulty: Option<i64>,
}

fn clip(s: &str) -> String {
    let t = s.trim();
    if t.chars().count() <= MAX_FIELD_CHARS {
        t.to_string()
    } else {
        t.chars().take(MAX_FIELD_CHARS).collect::<String>() + "…"
    }
}

fn opt_clip(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|s| !s.is_empty()).map(clip)
}

const SET_COLS: &str = "s.id, s.project_id, s.chat_id, s.kind, s.title, s.created_at,
    (SELECT COUNT(*) FROM study_cards c WHERE c.set_id = s.id)
      + (SELECT COUNT(*) FROM study_questions q WHERE q.set_id = s.id) AS item_count,
    (SELECT COUNT(*) FROM study_cards c WHERE c.set_id = s.id AND c.due_at <= ?1) AS due_count,
    (SELECT COUNT(DISTINCT a.question_id) FROM study_attempts a
       JOIN study_questions q ON q.id = a.question_id WHERE q.set_id = s.id) AS answered,
    (SELECT COUNT(*) FROM study_questions q WHERE q.set_id = s.id AND (
       SELECT a.correct FROM study_attempts a WHERE a.question_id = q.id
       ORDER BY a.answered_at DESC LIMIT 1) = 1) AS correct";

/// A set made in a chat under a lock its viewer hasn't opened: left out of
/// every project-wide read, so locking a chat locks what came out of it.
const VISIBLE_SET: &str = "(s.chat_id IS NULL OR s.kind = 'scratchpad' OR s.chat_id NOT IN (SELECT value FROM json_each(?3)))";

/// The locked chats a reader may not see: the window's (`None`) or a model's
/// turn in a chat (`Some`), which sees no other chat's lock even while open.
async fn hidden_for(db: &SqlitePool, viewer: Option<&str>) -> AppResult<String> {
    match viewer {
        Some(chat_id) => crate::chat_lock::hidden_chats_json_for(db, chat_id).await,
        None => crate::chat_lock::hidden_chats_json(db).await,
    }
}

pub async fn get_set(db: &SqlitePool, set_id: &str) -> AppResult<StudySet> {
    get_set_as(db, set_id, None).await
}

/// [`get_set`] for a reader; see [`hidden_for`].
pub async fn get_set_as(db: &SqlitePool, set_id: &str, viewer: Option<&str>) -> AppResult<StudySet> {
    let hidden = hidden_for(db, viewer).await?;
    sqlx::query_as::<_, StudySet>(&format!("SELECT {SET_COLS} FROM study_sets s WHERE s.id = ?2 AND {VISIBLE_SET}"))
        .bind(now_ts())
        .bind(set_id)
        .bind(hidden)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("study set {set_id}")))
}

pub async fn overview(db: &SqlitePool, project_id: &str) -> AppResult<StudyOverview> {
    overview_as(db, project_id, None, true).await
}

/// Without `sources`, for a count of what is due: those read all the project's chats.
pub async fn overview_without_sources(db: &SqlitePool, project_id: &str) -> AppResult<StudyOverview> {
    overview_as(db, project_id, None, false).await
}

async fn overview_as(db: &SqlitePool, project_id: &str, viewer: Option<&str>, with_sources: bool) -> AppResult<StudyOverview> {
    let now = now_ts();
    let hidden = hidden_for(db, viewer).await?;
    let sets = sqlx::query_as::<_, StudySet>(&format!(
        "SELECT {SET_COLS} FROM study_sets s WHERE s.project_id = ?2 AND {VISIBLE_SET} ORDER BY s.created_at DESC"
    ))
    .bind(now)
    .bind(project_id)
    .bind(&hidden)
    .fetch_all(db)
    .await?;
    let (due_count, card_count): (i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(due_at <= ?1), 0), COUNT(*) FROM study_cards WHERE project_id = ?2
         AND set_id NOT IN (SELECT id FROM study_sets WHERE kind <> 'scratchpad' AND chat_id IN (SELECT value FROM json_each(?3)))",
    )
    .bind(now)
    .bind(project_id)
    .bind(&hidden)
    .fetch_one(db)
    .await?;
    let next_due_at: Option<i64> = sqlx::query_scalar(
        "SELECT MIN(due_at) FROM study_cards WHERE project_id = ?2 AND due_at > ?1
         AND set_id NOT IN (SELECT id FROM study_sets WHERE kind <> 'scratchpad' AND chat_id IN (SELECT value FROM json_each(?3)))",
    )
    .bind(now)
    .bind(project_id)
    .bind(&hidden)
    .fetch_one(db)
    .await?;
    let (mut reviews, mut next_review_at) = (Vec::new(), None::<i64>);
    for set in sets.iter().filter(|s| s.kind == "probe") {
        let st = probe_state_in(db, set).await?;
        let later = st.topics.iter().filter(|t| !t.due).filter_map(|t| t.review_at).min();
        next_review_at = next_review_at.into_iter().chain(later).min();
        if let Some(step) = st.teach.filter(|t| t.review) {
            let topics = st.topics.iter().filter(|t| t.due).map(|t| t.name.clone()).collect();
            let since = st.topics.iter().filter_map(|t| t.review_at.filter(|_| t.due)).min();
            reviews.push((since, TopicReview { set_id: set.id.clone(), chat_id: set.chat_id.clone(), topics, step }));
        }
    }
    reviews.sort_by_key(|r| r.0);
    let reviews = reviews.into_iter().map(|r| r.1).collect();
    Ok(StudyOverview {
        project_id: project_id.to_string(),
        indexed: crate::knowledge::has_index(db, project_id).await,
        due_count,
        card_count,
        next_due_at,
        sets,
        sources: if with_sources { coverage(db, project_id, viewer).await? } else { Vec::new() },
        reviews,
        next_review_at,
    })
}

/// Every indexed source of the project, with what has been made from it and
/// how often answers cited it. Computed on demand from the cards, questions
/// and the project's chats, so nothing has to remember to record it.
///
/// shortcut: every overview re-reads the project's assistant and tool messages;
/// fine for a study project's few chats, worth a recorded citation table if an
/// overview of a long-lived project starts to show up in timings.
pub async fn coverage(db: &SqlitePool, project_id: &str, viewer: Option<&str>) -> AppResult<Vec<SourceCoverage>> {
    let paths: Vec<String> =
        sqlx::query_scalar("SELECT path FROM kb_documents WHERE project_id = ?1 AND status <> 'removed' ORDER BY path")
            .bind(project_id)
            .fetch_all(db)
            .await?;
    let hidden = hidden_for(db, viewer).await?;
    let item_sources: Vec<String> = sqlx::query_scalar(
        "SELECT source FROM study_cards WHERE project_id = ?1 AND source IS NOT NULL AND set_id NOT IN (SELECT id FROM study_sets WHERE kind <> 'scratchpad' AND chat_id IN (SELECT value FROM json_each(?2)))
         UNION ALL SELECT source FROM study_questions WHERE project_id = ?1 AND source IS NOT NULL AND set_id NOT IN (SELECT id FROM study_sets WHERE kind <> 'scratchpad' AND chat_id IN (SELECT value FROM json_each(?2)))",
    )
    .bind(project_id)
    .bind(&hidden)
    .fetch_all(db)
    .await?;
    // A locked chat's citations don't count until it is opened.
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT m.chat_id, m.role, m.content FROM messages m JOIN chats c ON c.id = m.chat_id
         WHERE c.project_id = ?1 AND m.role IN ('assistant', 'tool')
           AND m.chat_id NOT IN (SELECT value FROM json_each(?2))
         ORDER BY m.chat_id, m.created_at, m.rowid",
    )
    .bind(project_id)
    .bind(&hidden)
    .fetch_all(db)
    .await?;
    let mut cited: std::collections::HashMap<String, i64> = Default::default();
    for chat in rows.chunk_by(|a, b| a.0 == b.0) {
        let msgs: Vec<(&str, &str)> = chat.iter().map(|(_, r, c)| (r.as_str(), c.as_str())).collect();
        for (src, n) in cited_sources(&msgs) {
            *cited.entry(src).or_default() += n;
        }
    }
    Ok(paths
        .into_iter()
        .map(|path| {
            let items = item_sources.iter().filter(|s| same_source(s, &path)).count() as i64;
            let cited: i64 = cited.iter().filter(|(s, _)| same_source(s, &path)).map(|(_, n)| n).sum();
            SourceCoverage { studied: items > 0 || cited > 0, path, items, cited }
        })
        .collect())
}

/// Whether a source name the model wrote (a card's `source`, a citation's)
/// means this indexed path: the path or the file's name, ignoring case and
/// anything after it ("notes.md p.3", "notes.md#intro"). A folder named with it
/// must be this file's, so two `notes.md` are not counted as one.
fn same_source(named: &str, path: &str) -> bool {
    let norm = |p: &str| p.trim().replace('\\', "/").to_lowercase();
    let (named, path) = (norm(named), norm(path));
    let file = path.rsplit('/').next().unwrap_or(&path);
    named.match_indices(file).any(|(i, _)| {
        let (head, tail) = named.split_at(i + file.len());
        (i == 0 || named[..i].ends_with('/'))
            && (tail.is_empty() || tail.starts_with([' ', '#', ',', ':', ';', '(']))
            && (path == head
                || path.ends_with(&format!("/{head}"))
                // An absolute path the model copied from a result.
                || ((head.starts_with('/') || head.contains(":/")) && head.ends_with(&format!("/{path}"))))
    })
}

/// In one chat's assistant and tool messages, in order: how many answers cited
/// each source. A tool result names its passages (`ref` and `source`, at the
/// top level or under `results`); an answer cites them as `[n]`.
fn cited_sources(messages: &[(&str, &str)]) -> std::collections::HashMap<String, i64> {
    use serde_json::Value;
    let text_of = |content: &str| -> String {
        serde_json::from_str::<Vec<Value>>(content)
            .map(|parts| parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"))
            .unwrap_or_else(|_| content.to_string())
    };
    let mut refs: std::collections::HashMap<i64, String> = Default::default();
    let mut out: std::collections::HashMap<String, i64> = Default::default();
    for (role, content) in messages {
        let text = text_of(content);
        if *role == "tool" {
            let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
            let one = |p: &Value| p["ref"].as_i64().zip(p["source"].as_str().map(str::to_string));
            refs.extend(one(&v));
            refs.extend(v["results"].as_array().into_iter().flatten().filter_map(one));
            continue;
        }
        let mut seen: Vec<&String> = Vec::new();
        let mut rest = text.as_str();
        while let Some(i) = rest.find('[') {
            rest = &rest[i + 1..];
            let Some(end) = rest.find(']') else { break };
            for n in rest[..end].split(',').filter_map(|n| n.trim().parse::<i64>().ok()) {
                if let Some(src) = refs.get(&n).filter(|s| !seen.contains(s)) {
                    seen.push(src);
                }
            }
        }
        for src in seen {
            *out.entry(src.clone()).or_default() += 1;
        }
    }
    out
}

const CARD_COLS: &str = "id, set_id, ordinal, front, back, source, ease, interval_days, \
    repetitions, lapses, due_at, last_reviewed_at";

async fn questions_of(db: &SqlitePool, set_id: &str) -> AppResult<Vec<StudyQuestion>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(String, String, i64, String, String, i64, Option<String>, Option<String>, Option<i64>, i64, i64, Option<String>, Option<i64>)> =
        sqlx::query_as(
            "SELECT q.id, q.set_id, q.ordinal, q.question, q.options, q.answer_index, q.explanation, q.source,
               (SELECT a.chosen_index FROM study_attempts a WHERE a.question_id = q.id
                  ORDER BY a.answered_at DESC LIMIT 1),
               (SELECT COUNT(*) FROM study_attempts a WHERE a.question_id = q.id),
               (SELECT COUNT(*) FROM study_attempts a WHERE a.question_id = q.id AND a.correct = 0),
               q.topic, q.difficulty
             FROM study_questions q WHERE q.set_id = ?1 ORDER BY q.ordinal",
        )
        .bind(set_id)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, set_id, ordinal, question, options, answer_index, explanation, source, last_choice, attempts, wrong, topic, difficulty)| {
            StudyQuestion {
                id,
                set_id,
                ordinal,
                question,
                options: serde_json::from_str(&options).unwrap_or_default(),
                answer_index,
                explanation,
                source,
                last_choice,
                attempts,
                wrong,
                topic,
                difficulty,
            }
        })
        .collect())
}

pub async fn set_detail(db: &SqlitePool, set_id: &str) -> AppResult<StudySetDetail> {
    set_detail_as(db, set_id, None).await
}

/// [`set_detail`] for a reader; see [`hidden_for`]. A turn whose own chat locks while it runs still gets back
/// the set it just made, rather than "not found" and a second try.
async fn set_detail_as(db: &SqlitePool, set_id: &str, viewer: Option<&str>) -> AppResult<StudySetDetail> {
    let set = get_set_as(db, set_id, viewer).await?;
    let cards = sqlx::query_as::<_, StudyCard>(&format!(
        "SELECT {CARD_COLS} FROM study_cards WHERE set_id = ?1 ORDER BY ordinal"
    ))
    .bind(set_id)
    .fetch_all(db)
    .await?;
    let questions = questions_of(db, set_id).await?;
    let (body, updated_at): (Option<String>, Option<i64>) =
        sqlx::query_as("SELECT body, updated_at FROM study_sets WHERE id = ?1")
            .bind(set_id)
            .fetch_one(db)
            .await?;
    Ok(StudySetDetail { set, cards, questions, body, updated_at })
}

/// Cards due now across the project, most overdue first.
pub async fn due_cards(db: &SqlitePool, project_id: &str, limit: i64) -> AppResult<Vec<StudyCard>> {
    let hidden = crate::chat_lock::hidden_chats_json(db).await?;
    Ok(sqlx::query_as::<_, StudyCard>(&format!(
        "SELECT {CARD_COLS} FROM study_cards WHERE project_id = ?1 AND due_at <= ?2
           AND set_id NOT IN (SELECT id FROM study_sets WHERE kind <> 'scratchpad' AND chat_id IN (SELECT value FROM json_each(?4)))
         ORDER BY due_at, ordinal LIMIT ?3"
    ))
    .bind(project_id)
    .bind(now_ts())
    .bind(limit.clamp(1, 500))
    .bind(hidden)
    .fetch_all(db)
    .await?)
}

async fn insert_set(
    conn: &mut sqlx::SqliteConnection,
    project_id: &str,
    chat_id: Option<&str>,
    kind: &str,
    title: &str,
) -> AppResult<String> {
    let id = new_id();
    let title = match title.trim() {
        "" if kind == "quiz" => "Quiz".to_string(),
        "" if kind == "probe" => "Level check".to_string(),
        "" if kind == "cheatsheet" => "Cheat sheet".to_string(),
        "" => "Flashcards".to_string(),
        t => clip(t),
    };
    sqlx::query(
        "INSERT INTO study_sets (id, project_id, chat_id, kind, title, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(&id)
    .bind(project_id)
    .bind(chat_id)
    .bind(kind)
    .bind(&title)
    .bind(now_ts())
    .execute(conn)
    .await?;
    Ok(id)
}

pub async fn create_deck(
    db: &SqlitePool,
    project_id: &str,
    chat_id: Option<&str>,
    title: &str,
    cards: &[NewCard],
) -> AppResult<StudySetDetail> {
    let cards: Vec<&NewCard> = cards
        .iter()
        .filter(|c| !c.front.trim().is_empty() && !c.back.trim().is_empty())
        .take(MAX_ITEMS)
        .collect();
    if cards.is_empty() {
        return Err(AppError::Invalid("a deck needs at least one card with a front and a back".into()));
    }
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let set_id = insert_set(&mut *tx, project_id, chat_id, "flashcards", title).await?;
    let now = now_ts();
    for (i, c) in cards.iter().enumerate() {
        sqlx::query(
            "INSERT INTO study_cards (id, set_id, project_id, ordinal, front, back, source, due_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
        )
        .bind(new_id())
        .bind(&set_id)
        .bind(project_id)
        .bind(i as i64)
        .bind(clip(&c.front))
        .bind(clip(&c.back))
        .bind(opt_clip(c.source.as_deref()))
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    set_detail_as(db, &set_id, chat_id).await
}

pub async fn create_quiz(
    db: &SqlitePool,
    project_id: &str,
    chat_id: Option<&str>,
    title: &str,
    questions: &[NewQuestion],
) -> AppResult<StudySetDetail> {
    insert_quiz(db, project_id, chat_id, "quiz", title, questions).await
}

/// A model often writes the right option first in every question, so its
/// position gives each answer away. When three or more answers all sit in one
/// place, each question's options are shuffled (and the answer index follows).
fn spread_answers(kept: &mut [(&NewQuestion, Vec<String>, i64)]) {
    use rand::seq::SliceRandom;
    let same = |k: &[(&NewQuestion, Vec<String>, i64)]| k.len() >= 3 && k.iter().all(|q| q.2 == k[0].2);
    let mut rng = rand::rng();
    // A shuffle can land them in one place again; a few tries make that vanishingly rare.
    for _ in 0..8 {
        if !same(kept) {
            return;
        }
        for (_, options, answer) in kept.iter_mut() {
            let right = options[*answer as usize].clone();
            options.shuffle(&mut rng);
            *answer = options.iter().position(|o| *o == right).unwrap_or(0) as i64;
        }
    }
}

/// A level check: a quiz asked adaptively, every question naming its topic
/// and a difficulty from 1 to 3. See [`probe_state`].
pub async fn create_probe(
    db: &SqlitePool,
    project_id: &str,
    chat_id: Option<&str>,
    title: &str,
    questions: &[NewQuestion],
    requires: Option<&serde_json::Value>,
) -> AppResult<StudySetDetail> {
    if let Some(q) = questions.iter().find(|q| {
        q.topic.as_deref().map(str::trim).unwrap_or("").is_empty() || !matches!(q.difficulty, Some(1..=3))
    }) {
        return Err(AppError::Invalid(format!(
            "question \"{}\": a level check needs a topic and a difficulty of 1, 2 or 3 on every question",
            q.question.trim()
        )));
    }
    let title = if title.trim().is_empty() { "Level check" } else { title };
    let made = insert_quiz(db, project_id, chat_id, "probe", title, questions).await?;
    if let Some(r) = requires.filter(|r| r.is_object()) {
        sqlx::query("UPDATE study_sets SET body = ?1 WHERE id = ?2").bind(r.to_string()).bind(&made.set.id).execute(db).await?;
    }
    Ok(made)
}

/// A Teach next check question, added to its level check under the topic it
/// checks (see [`CHECK_DIFFICULTY`]). Returns that question.
pub async fn add_check(db: &SqlitePool, project_id: &str, viewer: Option<&str>, set_id: &str, q: &NewQuestion) -> AppResult<StudyQuestion> {
    let set = get_set_as(db, set_id, viewer).await?;
    // Only a level check of the chat's own project.
    if set.kind != "probe" || set.project_id != project_id {
        return Err(AppError::Invalid(format!("check_for: {set_id} is not a level check")));
    }
    let topics: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT topic FROM study_questions WHERE set_id = ?1 AND topic IS NOT NULL ORDER BY ordinal",
    )
    .bind(set_id)
    .fetch_all(db)
    .await?;
    let topic = q.topic.as_deref().map(str::trim).unwrap_or("");
    if !topics.iter().any(|t| t == topic) {
        return Err(AppError::Invalid(format!(
            "a check question needs `topic`, one of the level check's: {}",
            topics.join(", ")
        )));
    }
    let q = NewQuestion { topic: Some(topic.to_string()), difficulty: Some(CHECK_DIFFICULTY), ..q.clone() };
    let detail =
        insert_quiz_into(db, &set.project_id, viewer, Some(set_id), "probe", "", std::slice::from_ref(&q)).await?;
    Ok(detail.questions.into_iter().last().expect("the question just added"))
}

async fn insert_quiz(
    db: &SqlitePool,
    project_id: &str,
    chat_id: Option<&str>,
    kind: &str,
    title: &str,
    questions: &[NewQuestion],
) -> AppResult<StudySetDetail> {
    insert_quiz_into(db, project_id, chat_id, None, kind, title, questions).await
}

/// `into`: add the questions to that set, after its own, instead of making a new one.
async fn insert_quiz_into(
    db: &SqlitePool,
    project_id: &str,
    chat_id: Option<&str>,
    into: Option<&str>,
    kind: &str,
    title: &str,
    questions: &[NewQuestion],
) -> AppResult<StudySetDetail> {
    let mut kept = Vec::new();
    for q in questions.iter().take(MAX_ITEMS) {
        if q.answer_index < 0 || q.answer_index as usize >= q.options.len() {
            return Err(AppError::Invalid(format!(
                "question \"{}\": answer_index {} is not one of its {} options (0-based)",
                q.question.trim(),
                q.answer_index,
                q.options.len()
            )));
        }
        let options: Vec<String> = q.options.iter().map(|o| clip(o)).collect();
        // Blank options go, and the answer index is counted among those left; a blank answer drops the question.
        if options[q.answer_index as usize].is_empty() {
            continue;
        }
        let answer = options[..q.answer_index as usize].iter().filter(|o| !o.is_empty()).count() as i64;
        let options: Vec<String> = options.into_iter().filter(|o| !o.is_empty()).collect();
        if q.question.trim().is_empty() || options.len() < 2 {
            continue;
        }
        kept.push((q, options, answer));
    }
    if kept.is_empty() {
        return Err(AppError::Invalid("a quiz needs at least one question with two or more options".into()));
    }
    spread_answers(&mut kept);
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let (set_id, first) = match into {
        Some(id) => {
            let after: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(ordinal) + 1, 0) FROM study_questions WHERE set_id = ?1")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
            (id.to_string(), after)
        }
        None => (insert_set(&mut *tx, project_id, chat_id, kind, title).await?, 0),
    };
    let now = now_ts();
    for (i, (q, options, answer)) in kept.iter().enumerate() {
        sqlx::query(
            "INSERT INTO study_questions (id, set_id, project_id, ordinal, question, options, answer_index, explanation, source, created_at, topic, difficulty)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )
        .bind(new_id())
        .bind(&set_id)
        .bind(project_id)
        .bind(first + i as i64)
        .bind(clip(&q.question))
        .bind(serde_json::to_string(options)?)
        .bind(answer)
        .bind(opt_clip(q.explanation.as_deref()))
        .bind(opt_clip(q.source.as_deref()))
        .bind(now)
        .bind(opt_clip(q.topic.as_deref()))
        .bind(q.difficulty)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    set_detail_as(db, &set_id, chat_id).await
}

fn sheet_body(body: &str) -> AppResult<String> {
    let body = body.trim();
    if body.is_empty() {
        return Err(AppError::Invalid("a cheat sheet needs some content".into()));
    }
    Ok(if body.chars().count() <= MAX_SHEET_CHARS {
        body.to_string()
    } else {
        body.chars().take(MAX_SHEET_CHARS).collect::<String>() + "\n\n…"
    })
}

/// An HTML or SVG cheat sheet's body: a Markdown page that is one fenced block,
/// ```html or ```svg. Kept that way, everything that stores, lists, edits,
/// exports and hides a sheet takes it unchanged, and the app draws the fence
/// in a sandboxed frame (src/lib/sheetFrame.ts). The fence is longer than any
/// run of backticks inside, so the content cannot close it early. Refused
/// rather than cut when too long: a cut would lose the closing fence.
pub fn framed_sheet(format: &str, content: &str) -> AppResult<String> {
    if !matches!(format, "html" | "svg") {
        return Err(AppError::Invalid(format!("format must be markdown, html or svg, not {format:?}")));
    }
    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::Invalid("a cheat sheet needs some content".into()));
    }
    if format == "svg" && !content.to_ascii_lowercase().contains("<svg") {
        return Err(AppError::Invalid("an svg sheet needs an <svg> element".into()));
    }
    let longest = content.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    let body = format!("{fence}{format}\n{content}\n{fence}");
    if body.chars().count() > MAX_SHEET_CHARS {
        return Err(AppError::Invalid(format!(
            "the sheet passes {MAX_SHEET_CHARS} characters: make it shorter"
        )));
    }
    Ok(body)
}

pub async fn create_cheatsheet(
    db: &SqlitePool,
    project_id: &str,
    chat_id: Option<&str>,
    title: &str,
    body: &str,
) -> AppResult<StudySetDetail> {
    let body = sheet_body(body)?;
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let set_id = insert_set(&mut *tx, project_id, chat_id, "cheatsheet", title).await?;
    sqlx::query("UPDATE study_sets SET body = ?1, updated_at = created_at WHERE id = ?2")
        .bind(&body)
        .bind(&set_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    set_detail_as(db, &set_id, chat_id).await
}

/// Replace a cheat sheet's content, and its title when one is given. Refused
/// for a set that is not a cheat sheet, or — when `project_id` is given, as it
/// is for the model — one in another project.
///
/// `base` is the body the user's editor opened on. If the page changed since,
/// what was added after it (the model appends to the scratchpad) is kept below
/// the user's text; any other change is refused, so a save never drops a write
/// the user hasn't seen. The model's own revisions pass `None`.
pub async fn update_cheatsheet(
    db: &SqlitePool,
    set_id: &str,
    project_id: Option<&str>,
    viewer: Option<&str>,
    title: Option<&str>,
    body: &str,
    base: Option<&str>,
) -> AppResult<StudySetDetail> {
    let _one_at_a_time = SHEET_WRITES.lock().await;
    let set = get_set_as(db, set_id, viewer).await?;
    if !matches!(set.kind.as_str(), "cheatsheet" | "scratchpad")
        || project_id.is_some_and(|p| p != set.project_id)
    {
        return Err(AppError::NotFound(format!("cheat sheet {set_id}")));
    }
    let merged;
    let body = match base {
        Some(base) => {
            let now: Option<String> = sqlx::query_scalar("SELECT body FROM study_sets WHERE id = ?1")
                .bind(set_id)
                .fetch_one(db)
                .await?;
            let (now, base) = (now.unwrap_or_default(), base.trim_end());
            match now.trim_end().strip_prefix(base) {
                Some("") => body,
                Some(added) => {
                    merged = format!("{}\n\n{}", body.trim_end(), added.trim_start());
                    &merged
                }
                None => {
                    return Err(AppError::Invalid(
                        "this page changed while you were editing it, so your save would undo that: copy your \
                         text, cancel, and edit the new version"
                            .into(),
                    ))
                }
            }
        }
        None => body,
    };
    // The model's page is cut at the limit; the learner's own text never is, silently.
    if project_id.is_none() && body.trim().chars().count() > MAX_SHEET_CHARS {
        return Err(AppError::Invalid(format!(
            "this page is longer than {MAX_SHEET_CHARS} characters, so saving it would cut off the end: shorten it first"
        )));
    }
    let body = sheet_body(body)?;
    let title = title.map(str::trim).filter(|t| !t.is_empty()).map(clip).unwrap_or(set.title);
    sqlx::query("UPDATE study_sets SET body = ?1, title = ?2, updated_at = ?3 WHERE id = ?4")
        .bind(&body)
        .bind(&title)
        .bind(now_ts())
        .bind(set_id)
        .execute(db)
        .await?;
    set_detail_as(db, set_id, viewer).await
}

/// One sheet write at a time: the model's appends and the user's saves read,
/// change and write the whole page, so two at once would lose one.
static SHEET_WRITES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The project's scratchpad: one Markdown page per study project that study
/// mode draws on. A mind map or timeline lands on it as a ```mermaid fence,
/// beside whatever the learner writes there. It is a study set of kind
/// `scratchpad`, made on the first write, and edited like a cheat sheet.
pub async fn scratchpad(db: &SqlitePool, project_id: &str) -> AppResult<Option<StudySetDetail>> {
    let id: Option<String> = sqlx::query_scalar(
        "SELECT id FROM study_sets WHERE project_id = ?1 AND kind = 'scratchpad'
         ORDER BY created_at LIMIT 1",
    )
    .bind(project_id)
    .fetch_optional(db)
    .await?;
    match id {
        Some(id) => Ok(Some(set_detail(db, &id).await?)),
        None => Ok(None),
    }
}

/// Put `content` on the scratchpad under a `## heading`: added at the end, or,
/// with `replace`, as the whole page. An append that would pass the size cap
/// is refused rather than cutting what is already there.
pub async fn write_scratchpad(
    db: &SqlitePool,
    project_id: &str,
    chat_id: Option<&str>,
    heading: &str,
    content: &str,
    replace: bool,
) -> AppResult<StudySetDetail> {
    let content = content.trim();
    if content.is_empty() {
        return Err(AppError::Invalid("there is nothing to put on the scratchpad".into()));
    }
    // Read, append, write: two writes at once (two zones in one study chat,
    // each drawing a diagram) would otherwise each append to the same old page
    // and one would be lost, or, on the first write, make two scratchpads of
    // which only one is ever shown. This process is the database's one writer.
    let _one_at_a_time = SHEET_WRITES.lock().await;
    let section = match heading.trim() {
        "" => content.to_string(),
        h => format!("## {h}\n\n{content}"),
    };
    let existing = scratchpad(db, project_id).await?;
    let kept = existing.as_ref().and_then(|d| d.body.as_deref()).map(str::trim).filter(|b| !b.is_empty());
    let body = match kept {
        Some(old) if !replace => format!("{old}\n\n{section}"),
        _ => section,
    };
    if body.chars().count() > MAX_SHEET_CHARS {
        return Err(AppError::Invalid(format!(
            "the scratchpad would pass {MAX_SHEET_CHARS} characters: write it with replace to start \
             it afresh, or ask the learner to clear some of it"
        )));
    }
    match existing {
        Some(d) => {
            sqlx::query("UPDATE study_sets SET body = ?1, updated_at = ?2 WHERE id = ?3")
                .bind(&body)
                .bind(now_ts())
                .bind(&d.set.id)
                .execute(db)
                .await?;
            set_detail(db, &d.set.id).await
        }
        None => {
            let mut tx = db.begin_with(crate::db::WRITE).await?;
            let set_id = insert_set(&mut *tx, project_id, chat_id, "scratchpad", "Scratchpad").await?;
            sqlx::query("UPDATE study_sets SET body = ?1, updated_at = created_at WHERE id = ?2")
                .bind(&body)
                .bind(&set_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            set_detail(db, &set_id).await
        }
    }
}

/// Before chat `chat_id` is deleted: the study sets made in it are hidden with it only while it is there to be locked, so
/// whoever deletes a locked one says what becomes of them, `answer` "delete" or "keep". Gives those to delete with it.
/// `but`: a project whose sets go anyway.
pub async fn sets_to_delete(db: &SqlitePool, chat_id: &str, answer: Option<&str>, but: Option<&str>) -> AppResult<Vec<String>> {
    if crate::chat_lock::lock_root(db, chat_id).await?.is_none() {
        return Ok(vec![]);
    }
    // A competition's candidates go with it (`undelete::mark`).
    let sets: Vec<String> = sqlx::query_scalar("SELECT id FROM study_sets WHERE chat_id IN (SELECT ?1 UNION SELECT id FROM chats WHERE parent_chat_id = ?1 AND work_dir IS NOT NULL AND initiated_by_zone_id IS NOT NULL) AND kind != 'scratchpad' AND project_id IS NOT ?2").bind(chat_id).bind(but).fetch_all(db).await?;
    match (sets.len(), answer) {
        (0, _) | (_, Some("keep")) => Ok(vec![]),
        (_, Some("delete")) => Ok(sets),
        (n, None) => Err(AppError::Invalid(format!("{n} study set{} came from this locked chat. Delete {} too, or keep {} for anyone to see? Not asked on this device: update MultiZone there. (studySets: \"delete\" or \"keep\")", if n == 1 { "" } else { "s" }, if n == 1 { "it" } else { "them" }, if n == 1 { "it" } else { "them" }))),
        _ => Err(AppError::Invalid("studySets is \"delete\" or \"keep\"".into())),
    }
}

pub async fn delete_set(db: &SqlitePool, set_id: &str) -> AppResult<()> {
    if sqlx::query("DELETE FROM study_sets WHERE id = ?1").bind(set_id).execute(db).await?.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("study set {set_id}")));
    }
    Ok(())
}

// ─── The scheduler ───────────────────────────────────────────────────────────

/// How well a card was recalled. Anki's four buttons, mapped onto SM-2's
/// 0–5 quality scale at 1, 3, 4 and 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grade {
    Again,
    Hard,
    Good,
    Easy,
}

impl Grade {
    fn quality(self) -> f64 {
        match self {
            Grade::Again => 1.0,
            Grade::Hard => 3.0,
            Grade::Good => 4.0,
            Grade::Easy => 5.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Schedule {
    pub ease: f64,
    pub interval_days: f64,
    pub repetitions: i64,
    pub lapses: i64,
}

/// One SM-2 step. A lapse resets the run and comes back within the sitting;
/// a recall grows the interval 1 day → 6 days → interval × ease. "Hard" is
/// SM-2's quality 3, which passes but costs ease; "Easy" gets a 1.3× bonus on
/// top, as Anki does, so it is worth pressing.
const FIRST_EASY_DAYS: f64 = 4.0;

pub fn schedule(prev: Schedule, grade: Grade) -> Schedule {
    let q = grade.quality();
    let ease = (prev.ease + (0.1 - (5.0 - q) * (0.08 + (5.0 - q) * 0.02))).max(MIN_EASE);
    if grade == Grade::Again {
        return Schedule { ease, interval_days: 0.0, repetitions: 0, lapses: prev.lapses + 1 };
    }
    let repetitions = prev.repetitions + 1;
    let mut interval_days = match repetitions {
        // A new card known at sight waits about four days, as Anki's Easy does; ×1.3 of one day rounds back to one.
        1 if grade == Grade::Easy => return Schedule { ease, interval_days: FIRST_EASY_DAYS, repetitions, lapses: prev.lapses },
        1 => 1.0,
        2 => 6.0,
        _ => (prev.interval_days * ease).round(),
    };
    if grade == Grade::Hard && repetitions > 2 {
        interval_days = (prev.interval_days * 1.2).round().max(prev.interval_days + 1.0);
    }
    if grade == Grade::Easy {
        interval_days = (interval_days * 1.3).round();
    }
    Schedule { ease, interval_days, repetitions, lapses: prev.lapses }
}

/// The hour a card's day begins: one graded late in the evening, or past midnight, is due the next morning.
const MORNING: i64 = 4;

/// The morning `days` after the day a card was graded at `now`, by the clock on the wall (so a clock change moves nothing).
fn morning_after(now: chrono::NaiveDateTime, days: f64) -> chrono::NaiveDateTime {
    let hours = chrono::Duration::hours(MORNING);
    (now - hours).date().and_time(chrono::NaiveTime::MIN) + chrono::Duration::days(days.round() as i64) + hours
}

/// When a card graded at `now` comes back, in this computer's time zone; never within the same night.
fn due_at(now: i64, days: f64) -> i64 {
    let here = chrono::DateTime::from_timestamp_millis(now).map(|t| t.with_timezone(&chrono::Local).naive_local());
    let at = here.and_then(|t| crate::schedule::at_local(morning_after(t, days)));
    at.map_or(now + (days * DAY_MS as f64) as i64, |t| t.timestamp_millis()).max(now + MORNING * 3_600_000)
}

pub async fn review_card(db: &SqlitePool, card_id: &str, grade: Grade) -> AppResult<StudyCard> {
    let card = sqlx::query_as::<_, StudyCard>(&format!("SELECT {CARD_COLS} FROM study_cards WHERE id = ?1"))
        .bind(card_id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("study card {card_id}")))?;
    get_set(db, &card.set_id).await?; // hidden with the locked chat it came from
    let next = schedule(
        Schedule {
            ease: card.ease,
            interval_days: card.interval_days,
            repetitions: card.repetitions,
            lapses: card.lapses,
        },
        grade,
    );
    let now = now_ts();
    let due_at = if grade == Grade::Again {
        now + RELEARN_MS
    } else {
        due_at(now, next.interval_days)
    };
    sqlx::query(
        "UPDATE study_cards SET ease = ?1, interval_days = ?2, repetitions = ?3, lapses = ?4,
           due_at = ?5, last_reviewed_at = ?6 WHERE id = ?7",
    )
    .bind(next.ease)
    .bind(next.interval_days)
    .bind(next.repetitions)
    .bind(next.lapses)
    .bind(due_at)
    .bind(now)
    .bind(card_id)
    .execute(db)
    .await?;
    Ok(StudyCard {
        ease: next.ease,
        interval_days: next.interval_days,
        repetitions: next.repetitions,
        lapses: next.lapses,
        due_at,
        last_reviewed_at: Some(now),
        ..card
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerResult {
    pub correct: bool,
    pub answer_index: i64,
    pub explanation: Option<String>,
    pub source: Option<String>,
}

pub async fn answer_question(db: &SqlitePool, question_id: &str, chosen: i64) -> AppResult<AnswerResult> {
    let row: Option<(String, i64, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT project_id, answer_index, explanation, source, set_id FROM study_questions WHERE id = ?1",
    )
    .bind(question_id)
    .fetch_optional(db)
    .await?;
    let (project_id, answer_index, explanation, source, set_id) =
        row.ok_or_else(|| AppError::NotFound(format!("study question {question_id}")))?;
    get_set(db, &set_id).await?;
    let correct = chosen == answer_index;
    sqlx::query(
        "INSERT INTO study_attempts (id, question_id, project_id, chosen_index, correct, answered_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(new_id())
    .bind(question_id)
    .bind(&project_id)
    .bind(chosen)
    .bind(correct)
    .bind(now_ts())
    .execute(db)
    .await?;
    Ok(AnswerResult { correct, answer_index, explanation, source })
}

/// What the model is told when it asks how the learner is doing: the deck
/// totals, and the questions and cards they have actually struggled with —
/// the weak spots, not a score.
///
/// `chat_id` is the chat the model is answering in: no other chat's lock is
/// opened to it, even one the user has open in the window.
pub async fn progress_report(db: &SqlitePool, project_id: &str, chat_id: &str) -> AppResult<serde_json::Value> {
    let ov = overview_as(db, project_id, Some(chat_id), true).await?;
    let hidden = hidden_for(db, Some(chat_id)).await?;
    let missed: Vec<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT q.question, s.title,
           (SELECT COUNT(*) FROM study_attempts a WHERE a.question_id = q.id AND a.correct = 0) AS wrong,
           (SELECT COUNT(*) FROM study_attempts a WHERE a.question_id = q.id) AS total
         FROM study_questions q JOIN study_sets s ON s.id = q.set_id
         WHERE q.project_id = ?1 AND wrong > 0 AND q.set_id NOT IN (SELECT id FROM study_sets WHERE kind <> 'scratchpad' AND chat_id IN (SELECT value FROM json_each(?2)))
         ORDER BY wrong DESC, total LIMIT 15",
    )
    .bind(project_id)
    .bind(&hidden)
    .fetch_all(db)
    .await?;
    let lapsed: Vec<(String, i64)> = sqlx::query_as(
        "SELECT front, lapses FROM study_cards WHERE project_id = ?1 AND lapses > 0
           AND set_id NOT IN (SELECT id FROM study_sets WHERE kind <> 'scratchpad' AND chat_id IN (SELECT value FROM json_each(?2)))
         ORDER BY lapses DESC, ease LIMIT 15",
    )
    .bind(project_id)
    .bind(&hidden)
    .fetch_all(db)
    .await?;
    Ok(serde_json::json!({
        "cards": ov.card_count,
        "cards_due": ov.due_count,
        "sets": ov.sets.iter().map(|s| serde_json::json!({
            "title": s.title,
            "kind": s.kind,
            "items": s.item_count,
            "answered": if s.kind != "flashcards" && s.kind != "cheatsheet" { Some(s.answered) } else { None },
            "correct": if s.kind != "flashcards" && s.kind != "cheatsheet" { Some(s.correct) } else { None },
        })).collect::<Vec<_>>(),
        "missed_questions": missed.iter().map(|(q, set, wrong, total)| serde_json::json!({
            "question": q, "set": set, "wrong": wrong, "attempts": total,
        })).collect::<Vec<_>>(),
        "hard_cards": lapsed.iter().map(|(front, lapses)| serde_json::json!({
            "front": front, "forgotten": lapses,
        })).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Schedule {
        Schedule { ease: 2.5, interval_days: 0.0, repetitions: 0, lapses: 0 }
    }

    #[test]
    fn a_source_named_with_spaces_or_a_folder_counts_for_that_file_only() {
        for named in ["My Lecture 1.pdf", "My Lecture 1.pdf p.3", "my lecture 1.pdf, page 2", "unit 2/My Lecture 1.pdf#intro", "/home/a/proj/unit 2/My Lecture 1.pdf"] {
            assert!(same_source(named, "unit 2/My Lecture 1.pdf"), "{named}");
        }
        assert!(same_source("Été.md", "été.md"));
        assert!(!same_source("unit 1/notes.md", "unit 2/notes.md"), "another folder's file");
        assert!(!same_source("1.pdf", "unit 2/My Lecture 1.pdf"));
        assert!(!same_source("notes.mdx", "notes.md"));
    }

    #[tokio::test]
    async fn deleting_a_locked_chat_asks_what_becomes_of_its_study_sets() {
        let db = pool().await;
        for (id, lock) in [("shut", Some("chat")), ("open", None), ("bare", Some("chat"))] {
            sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES (?1, 'x', ?2, 0, 0)").bind(id).bind(lock).execute(&db).await.unwrap();
        }
        let set = create_cheatsheet(&db, "p", Some("shut"), "S", "words").await.unwrap().set.id;
        create_cheatsheet(&db, "p", Some("open"), "O", "words").await.unwrap();
        let asked = sets_to_delete(&db, "shut", None, None).await.unwrap_err().to_string();
        assert!(asked.contains("1 study set came from this locked chat") && !asked.contains("words") && asked.contains("update MultiZone there"), "{asked}");
        assert!(sets_to_delete(&db, "shut", Some("yes"), None).await.is_err());
        assert_eq!(sets_to_delete(&db, "shut", Some("delete"), None).await.unwrap(), [set]);
        for (chat, answer, but) in [("shut", Some("keep"), None), ("shut", None, Some("p")), ("open", None, None), ("open", Some("delete"), None), ("bare", None, None)] {
            assert!(sets_to_delete(&db, chat, answer, but).await.unwrap().is_empty(), "{chat} {answer:?} {but:?}");
        }
        sqlx::raw_sql("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0);
             INSERT INTO chats (id, title, parent_chat_id, work_dir, initiated_by_zone_id, created_at, updated_at) VALUES ('candidate', 'x', 'bare', '/w', 'z', 0, 0)").execute(&db).await.unwrap();
        let set = create_cheatsheet(&db, "p", Some("candidate"), "C", "words").await.unwrap().set.id;
        assert!(sets_to_delete(&db, "bare", None, None).await.is_err());
        assert_eq!(sets_to_delete(&db, "bare", Some("delete"), None).await.unwrap(), [set]);
    }

    #[tokio::test]
    async fn a_save_too_long_to_keep_is_refused_not_cut() {
        let db = pool().await;
        let id = create_cheatsheet(&db, "p", None, "S", "short").await.unwrap().set.id;
        let long = "x".repeat(MAX_SHEET_CHARS + 10);
        assert!(update_cheatsheet(&db, &id, None, None, None, &long, Some("short")).await.is_err(), "the learner's own text");
        assert_eq!(set_detail(&db, &id).await.unwrap().body.as_deref(), Some("short"));
    }

    #[test]
    fn good_recalls_follow_the_sm2_ladder() {
        let a = schedule(fresh(), Grade::Good);
        assert_eq!(a.interval_days, 1.0);
        let b = schedule(a, Grade::Good);
        assert_eq!(b.interval_days, 6.0);
        let c = schedule(b, Grade::Good);
        assert_eq!(c.interval_days, (6.0 * c.ease).round());
        assert!((c.ease - 2.5).abs() < 1e-9, "Good leaves ease where it was");
    }

    #[test]
    fn again_resets_the_run_and_counts_a_lapse() {
        let learnt = schedule(schedule(schedule(fresh(), Grade::Good), Grade::Good), Grade::Good);
        let lapsed = schedule(learnt, Grade::Again);
        assert_eq!(lapsed.repetitions, 0);
        assert_eq!(lapsed.interval_days, 0.0);
        assert_eq!(lapsed.lapses, 1);
        assert!(lapsed.ease < learnt.ease);
    }

    /// What `review_card` stores, not just what `schedule` computes: Again is
    /// due again within the sitting, and the Goods after it climb the ladder
    /// from the start, 1 day, 6 days, then interval × ease.
    #[tokio::test]
    async fn a_reviewed_card_is_stored_due_soon_after_again_and_further_out_after_each_good() {
        let db = pool().await;
        let deck = create_deck(&db, "p", None, "D", &[NewCard { front: "Q".into(), back: "A".into(), source: None }]).await.unwrap();
        let id = deck.cards[0].id.clone();
        let wait = |c: &StudyCard| c.due_at - c.last_reviewed_at.unwrap();
        let mornings = |c: &StudyCard, days: f64| c.due_at == due_at(c.last_reviewed_at.unwrap(), days);

        let again = review_card(&db, &id, Grade::Again).await.unwrap();
        assert_eq!(wait(&again), RELEARN_MS, "Again comes back within the sitting");
        assert!(RELEARN_MS < DAY_MS / 24, "within the sitting means minutes, not a day");
        assert_eq!((again.repetitions, again.lapses), (0, 1));
        let stored: i64 = sqlx::query_scalar("SELECT due_at FROM study_cards WHERE id = ?1").bind(&id).fetch_one(&db).await.unwrap();
        assert_eq!(stored, again.due_at, "the due time is written, not only returned");

        let (mut waits, mut days) = (Vec::new(), Vec::new());
        for _ in 0..4 {
            let c = review_card(&db, &id, Grade::Good).await.unwrap();
            assert!(mornings(&c, c.interval_days));
            waits.push(wait(&c));
            days.push(c.interval_days);
        }
        assert_eq!(&days[..2], &[1.0, 6.0]);
        assert!(waits.windows(2).all(|w| w[1] > w[0]), "each Good waits longer: {waits:?}");

        // A lapse late in the ladder starts it over.
        let lapsed = review_card(&db, &id, Grade::Again).await.unwrap();
        assert_eq!(wait(&lapsed), RELEARN_MS);
        assert!(mornings(&review_card(&db, &id, Grade::Good).await.unwrap(), 1.0));
    }

    #[test]
    fn a_card_graded_late_in_the_evening_is_due_the_next_morning() {
        let at = |s: &str| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        for (graded, days, due) in [
            ("2026-12-26 23:40", 1.0, "2026-12-27 04:00"),
            ("2026-12-26 08:00", 1.0, "2026-12-27 04:00"),
            ("2026-12-27 00:30", 1.0, "2026-12-27 04:00"), // still that evening
            ("2026-12-26 23:40", 6.0, "2027-01-01 04:00"),
            // Over New Zealand's clock changes, both ways, still by the clock on the wall.
            ("2026-09-26 22:00", 1.0, "2026-09-27 04:00"),
            ("2026-04-04 22:00", 1.0, "2026-04-05 04:00"),
        ] {
            assert_eq!(morning_after(at(graded), days), at(due), "{graded}");
        }
        let now = now_ts();
        for h in 0..24 {
            let wait = due_at(now + h * 3_600_000, 1.0) - (now + h * 3_600_000);
            assert!((4 * 3_600_000..=DAY_MS + 3_600_000).contains(&wait), "never again the same night, never later than before: {wait}");
        }
    }

    #[test]
    fn ease_never_drops_below_the_floor() {
        let mut s = fresh();
        for _ in 0..20 {
            s = schedule(s, Grade::Again);
        }
        assert!((s.ease - MIN_EASE).abs() < 1e-9);
    }

    #[test]
    fn easy_outpaces_good_and_hard_trails_it() {
        let base = schedule(schedule(fresh(), Grade::Good), Grade::Good);
        let hard = schedule(base, Grade::Hard).interval_days;
        let good = schedule(base, Grade::Good).interval_days;
        let easy = schedule(base, Grade::Easy).interval_days;
        assert!(hard < good && good < easy, "hard {hard} good {good} easy {easy}");
        assert!(hard > base.interval_days, "Hard still moves the card forward");
    }

    #[test]
    fn easy_on_a_new_card_waits_four_days_and_later_steps_are_unchanged() {
        let easy = schedule(fresh(), Grade::Easy);
        let good = schedule(fresh(), Grade::Good);
        assert_eq!((easy.interval_days, good.interval_days), (4.0, 1.0));
        assert_eq!(easy.repetitions, 1);
        // The second step is still SM-2's six days (×1.3 for Easy), whichever button came first.
        assert_eq!(schedule(easy, Grade::Good).interval_days, 6.0);
        assert_eq!(schedule(good, Grade::Good).interval_days, 6.0);
        assert_eq!(schedule(good, Grade::Easy).interval_days, 8.0);
    }

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, study_mode, created_at, updated_at) VALUES ('p', 'P', 1, 0, 0)")
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    #[test]
    fn an_answer_cites_the_sources_its_refs_point_at() {
        let tool = |v: serde_json::Value| serde_json::json!([{ "type": "text", "text": v.to_string() }]).to_string();
        let say = |t: &str| serde_json::json!([{ "type": "text", "text": t }]).to_string();
        let search = tool(serde_json::json!({ "results": [{ "ref": 1, "source": "a.md" }, { "ref": 2, "source": "b.md" }] }));
        let read = tool(serde_json::json!({ "ref": 3, "source": "c.md", "content": "x" }));
        let (a1, a2, a3) = (say("A is so [1]. Also [1, 3]."), say("Nothing cited, though [x] and [9] appear."), say("C again [3]"));
        let msgs = [("tool", search.as_str()), ("tool", read.as_str()), ("assistant", a1.as_str()), ("assistant", a2.as_str()), ("assistant", a3.as_str())];
        let got = cited_sources(&msgs);
        assert_eq!(got.get("a.md"), Some(&1), "once per answer, however often it cites it");
        assert_eq!(got.get("c.md"), Some(&2));
        assert_eq!(got.get("b.md"), None, "retrieved but never cited is not studied");
    }

    #[test]
    fn a_source_is_named_by_its_path_or_its_file_name() {
        assert!(same_source("notes/ch1.md", "notes/ch1.md"));
        assert!(same_source("ch1.md", "notes/ch1.md"));
        assert!(same_source("CH1.md p.3", "notes/ch1.md"));
        assert!(same_source("ch1.md#intro", "notes/ch1.md"));
        assert!(!same_source("ch10.md", "notes/ch1.md"));
    }

    #[tokio::test]
    async fn unindexed_sources_can_still_be_read_but_not_written() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('c', 't', 'p', 0, 0)")
            .execute(&db).await.unwrap();
        let names = |tools: &[Tool]| tools.iter().map(|t| t.function.name.clone()).collect::<Vec<_>>();
        let with_dir = ToolContext { project_dir: Some("/tmp/notes".into()), ..Default::default() };

        let mut tools = Vec::new();
        assert!(apply(&db, "c", &with_dir, &mut tools).await);
        let got = names(&tools);
        for n in ["read", "glob", "grep"] {
            assert!(got.iter().any(|g| g == n), "{n} offered: {got:?}");
        }
        assert!(!got.iter().any(|g| g == "write" || g == "edit"), "nothing that writes: {got:?}");

        let mut tools = Vec::new();
        apply(&db, "c", &ToolContext::default(), &mut tools).await;
        assert!(!names(&tools).iter().any(|g| g == "read"), "no directory, nothing to read");

        sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at) VALUES ('d1', 'p', 'notes.md', 'notes.md', 'h', 0)")
            .execute(&db).await.unwrap();
        sqlx::query("INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) VALUES ('k1', 'p', 'd1', 0, 'x', x'00', 0)")
            .execute(&db).await.unwrap();
        let mut tools = Vec::new();
        apply(&db, "c", &with_dir, &mut tools).await;
        let got = names(&tools);
        assert!(got.iter().any(|g| g == "search_local_files") && !got.iter().any(|g| g == "read"), "indexed: search, as before: {got:?}");
    }

    #[tokio::test]
    async fn a_locked_chats_study_sets_cards_and_citations_stay_out_until_it_is_opened() {
        let db = pool().await;
        let chat = "study-locked-chat";
        sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES (?1, 't', 'p', 0, 0)")
            .bind(chat).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at) VALUES ('d1', 'p', 'notes.md', 'notes.md', 'h', 0)")
            .execute(&db).await.unwrap();
        let card = || vec![NewCard { front: "Q".into(), back: "A".into(), source: Some("notes.md".into()) }];
        let deck = create_deck(&db, "p", Some(chat), "Locked deck", &card()).await.unwrap();
        create_deck(&db, "p", None, "Open deck", &card()).await.unwrap();
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = ?1").bind(chat).execute(&db).await.unwrap();

        let ov = overview(&db, "p").await.unwrap();
        assert_eq!(ov.sets.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["Open deck"]);
        assert_eq!((ov.card_count, ov.due_count), (1, 1));
        assert_eq!(ov.sources[0].items, 1, "only the open deck's card counts");
        let brief = overview_without_sources(&db, "p").await.unwrap();
        assert_eq!((brief.card_count, brief.due_count, brief.sources.len()), (1, 1, 0));
        assert_eq!(due_cards(&db, "p", 50).await.unwrap().len(), 1);
        assert!(get_set(&db, &deck.set.id).await.is_err(), "not handed out by its id either");

        crate::chat_lock::tests_support::open_session(chat);
        let ov = overview(&db, "p").await.unwrap();
        assert_eq!((ov.sets.len(), ov.card_count, ov.sources[0].items), (2, 2, 2));
        assert!(get_set(&db, &deck.set.id).await.is_ok());
    }

    /// Marking a card or answering a question hands back its words, so it waits for the lock as the set does.
    #[tokio::test]
    async fn a_locked_chats_cards_and_questions_are_not_answered_until_it_is_opened() {
        let db = pool().await;
        let chat = "study-locked-answers";
        sqlx::query("INSERT INTO chats (id, title, project_id, lock_kind, created_at, updated_at) VALUES (?1, 't', 'p', 'app', 0, 0)")
            .bind(chat).execute(&db).await.unwrap();
        let deck = create_deck(&db, "p", None, "Deck", &[NewCard { front: "Q".into(), back: "A".into(), source: None }]).await.unwrap();
        sqlx::query("UPDATE study_sets SET chat_id = ?1").bind(chat).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO study_questions (id, set_id, project_id, ordinal, question, options, answer_index, explanation, created_at) VALUES ('q', ?1, 'p', 0, 'Q', '[]', 0, 'why', 0)")
            .bind(&deck.set.id).execute(&db).await.unwrap();
        let marks = || async { sqlx::query_scalar::<_, i64>("SELECT (SELECT COUNT(*) FROM study_attempts) + (SELECT COUNT(*) FROM study_cards WHERE last_reviewed_at IS NOT NULL)").fetch_one(&db).await.unwrap() };
        assert!(review_card(&db, &deck.cards[0].id, Grade::Good).await.is_err());
        assert!(answer_question(&db, "q", 0).await.is_err());
        assert_eq!(marks().await, 0, "and nothing is marked");
        crate::chat_lock::tests_support::open_session(chat);
        assert_eq!(review_card(&db, &deck.cards[0].id, Grade::Good).await.unwrap().back, "A");
        assert_eq!(answer_question(&db, "q", 0).await.unwrap().explanation.as_deref(), Some("why"));
        assert_eq!(marks().await, 2);
    }

    /// The screen locks, and the chat with it, while its turn goes on: what the turn makes is handed back to it,
    /// not called missing, or it makes the same set again.
    #[tokio::test]
    async fn a_turn_whose_chat_locks_meanwhile_still_gets_its_sets() {
        let db = pool().await;
        let chat = "study-locks-mid-turn";
        sqlx::query("INSERT INTO chats (id, title, project_id, lock_kind, created_at, updated_at) VALUES (?1, 't', 'p', 'app', 0, 0)")
            .bind(chat).execute(&db).await.unwrap();
        let me = Some(chat);
        create_deck(&db, "p", me, "D", &[NewCard { front: "Q".into(), back: "A".into(), source: None }]).await.unwrap();
        let q = |difficulty| NewQuestion { question: "Q".into(), options: vec!["a".into(), "b".into()], answer_index: 0, explanation: None, source: None, topic: Some("A".into()), difficulty: Some(difficulty) };
        let probe = create_probe(&db, "p", me, "P", &[q(1), q(2)], None).await.unwrap();
        add_check(&db, "p", me, &probe.set.id, &q(2)).await.unwrap();
        let sheet = create_cheatsheet(&db, "p", me, "S", "one").await.unwrap();
        update_cheatsheet(&db, &sheet.set.id, Some("p"), me, None, "two", None).await.unwrap();
        assert_eq!(progress_report(&db, "p", chat).await.unwrap()["sets"].as_array().unwrap().len(), 3);
        assert!(set_detail(&db, &probe.set.id).await.is_err(), "and to no one else");
        assert!(add_check(&db, "p", Some("another"), &probe.set.id, &q(2)).await.is_err());
    }

    /// Open in the window is the user reading it: a model answering in
    /// another chat still sees none of it, while one in a branch of it does.
    #[tokio::test]
    async fn a_model_in_another_chat_does_not_see_an_opened_locks_study_data() {
        let db = pool().await;
        let (a, branch, b) = ("study-open-a", "study-open-a-branch", "study-open-b");
        for (id, parent) in [(a, None), (branch, Some(a)), (b, None)] {
            sqlx::query("INSERT INTO chats (id, title, project_id, parent_chat_id, created_at, updated_at) VALUES (?1, 't', 'p', ?2, 0, 0)")
                .bind(id).bind(parent).execute(&db).await.unwrap();
        }
        let card = || vec![NewCard { front: "Q".into(), back: "A".into(), source: None }];
        let deck = create_deck(&db, "p", Some(a), "A's deck", &card()).await.unwrap();
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = ?1").bind(a).execute(&db).await.unwrap();
        crate::chat_lock::tests_support::open_session(a);

        assert_eq!(overview(&db, "p").await.unwrap().sets.len(), 1, "the window sees it while open");
        let in_b = progress_report(&db, "p", b).await.unwrap();
        assert_eq!((in_b["cards"].as_i64(), in_b["sets"].as_array().unwrap().len()), (Some(0), 0));
        assert!(get_set_as(&db, &deck.set.id, Some(b)).await.is_err());
        let in_branch = progress_report(&db, "p", branch).await.unwrap();
        assert_eq!(in_branch["cards"].as_i64(), Some(1));
        assert!(get_set_as(&db, &deck.set.id, Some(a)).await.is_ok());
    }

    #[tokio::test]
    async fn coverage_marks_a_source_studied_once_a_card_names_it() {
        let db = pool().await;
        for (id, path) in [("d1", "notes.md"), ("d2", "other.md")] {
            sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at) VALUES (?1, 'p', ?2, ?2, 'h', 0)")
                .bind(id).bind(path).execute(&db).await.unwrap();
        }
        create_deck(&db, "p", None, "D", &[NewCard { front: "Q".into(), back: "A".into(), source: Some("notes.md".into()) }]).await.unwrap();
        let cov = overview(&db, "p").await.unwrap().sources;
        assert_eq!(cov, vec![
            SourceCoverage { path: "notes.md".into(), items: 1, cited: 0, studied: true },
            SourceCoverage { path: "other.md".into(), items: 0, cited: 0, studied: false },
        ]);
    }

    #[tokio::test]
    async fn a_new_deck_is_due_and_a_review_schedules_it_away() {
        let db = pool().await;
        let deck = create_deck(
            &db,
            "p",
            None,
            "Signals",
            &[
                NewCard { front: "Q1".into(), back: "A1".into(), source: Some("notes.md".into()) },
                NewCard { front: " ".into(), back: "dropped".into(), source: None },
            ],
        )
        .await
        .unwrap();
        assert_eq!(deck.cards.len(), 1, "a card with no front is not a card");
        assert_eq!(overview(&db, "p").await.unwrap().due_count, 1);

        review_card(&db, &deck.cards[0].id, Grade::Good).await.unwrap();
        let ov = overview(&db, "p").await.unwrap();
        assert_eq!(ov.due_count, 0);
        assert!(ov.next_due_at.is_some());
    }

    #[tokio::test]
    async fn quiz_answers_are_kept_and_the_latest_one_scores() {
        let db = pool().await;
        let quiz = create_quiz(
            &db,
            "p",
            None,
            "Ch. 3",
            &[NewQuestion {
                question: "2 + 2?".into(),
                options: vec!["3".into(), "4".into()],
                answer_index: 1,
                explanation: None,
                source: None,
                topic: None,
                difficulty: None,
            }],
        )
        .await
        .unwrap();
        let q = &quiz.questions[0].id;
        assert!(!answer_question(&db, q, 0).await.unwrap().correct);
        assert!(answer_question(&db, q, 1).await.unwrap().correct);

        let set = get_set(&db, &quiz.set.id).await.unwrap();
        assert_eq!((set.answered, set.correct), (1, 1));
        let report = progress_report(&db, "p", "c").await.unwrap();
        assert_eq!(report["missed_questions"][0]["wrong"], 1);
    }

    #[tokio::test]
    async fn an_answer_index_out_of_range_is_refused_not_stored() {
        let db = pool().await;
        let err = create_quiz(
            &db,
            "p",
            None,
            "",
            &[NewQuestion {
                question: "?".into(),
                options: vec!["a".into(), "b".into()],
                answer_index: 2,
                explanation: None,
                source: None,
                topic: None,
                difficulty: None,
            }],
        )
        .await;
        assert!(err.is_err());
        assert!(overview(&db, "p").await.unwrap().sets.is_empty());
    }

    #[tokio::test]
    async fn a_cheatsheet_is_kept_and_revised_in_place() {
        let db = pool().await;
        let sheet = create_cheatsheet(&db, "p", None, " ", "## Ohm\n$V = IR$").await.unwrap();
        assert_eq!(sheet.set.title, "Cheat sheet");
        assert_eq!(sheet.body.as_deref(), Some("## Ohm\n$V = IR$"));

        let revised = update_cheatsheet(&db, &sheet.set.id, Some("p"), None, Some("Circuits"), "## Ohm\n$I = V/R$", None)
            .await
            .unwrap();
        assert_eq!(revised.set.title, "Circuits");
        assert_eq!(revised.body.as_deref(), Some("## Ohm\n$I = V/R$"));
        assert_eq!(overview(&db, "p").await.unwrap().sets.len(), 1, "revised, not duplicated");

        assert!(update_cheatsheet(&db, &sheet.set.id, Some("other"), None, None, "x", None).await.is_err());
        assert!(update_cheatsheet(&db, &sheet.set.id, None, None, None, "  ", None).await.is_err());
        let quiz = create_quiz(
            &db,
            "p",
            None,
            "",
            &[NewQuestion {
                question: "?".into(),
                options: vec!["a".into(), "b".into()],
                answer_index: 0,
                explanation: None,
                source: None,
                topic: None,
                difficulty: None,
            }],
        )
        .await
        .unwrap();
        assert!(update_cheatsheet(&db, &quiz.set.id, None, None, None, "x", None).await.is_err(), "a quiz is not a sheet");
    }

    #[tokio::test]
    async fn an_html_or_svg_sheet_is_kept_as_a_cheat_sheet_in_a_fence_it_cannot_close() {
        let db = pool().await;
        let chat = "html-sheet-chat";
        sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES (?1, 't', 'p', 0, 0)")
            .bind(chat).execute(&db).await.unwrap();
        // Content that tries to end the fence and carry on as Markdown.
        let html = "<table><tr><td>V = IR</td></tr></table>\n```\n\n<script>alert(1)</script>";
        let body = framed_sheet("html", html).unwrap();
        assert_eq!(body, format!("````html\n{html}\n````"), "a fence longer than any run inside");
        let sheet = create_cheatsheet(&db, "p", Some(chat), "Circuits", &body).await.unwrap();
        let read = get_set(&db, &sheet.set.id).await.unwrap();
        assert_eq!(read.kind, "cheatsheet");
        assert_eq!(set_detail(&db, &sheet.set.id).await.unwrap().body.as_deref(), Some(body.as_str()));

        assert!(framed_sheet("svg", "<svg viewBox='0 0 1 1'/>").unwrap().starts_with("```svg\n<svg"));
        assert!(framed_sheet("svg", "<p>not a picture</p>").is_err());
        assert!(framed_sheet("pdf", "x").is_err());
        assert!(framed_sheet("html", "  ").is_err());
        assert!(framed_sheet("html", &"x".repeat(MAX_SHEET_CHARS)).is_err(), "refused, not cut open");

        // Locked with its chat, like every other set.
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = ?1").bind(chat).execute(&db).await.unwrap();
        assert!(overview(&db, "p").await.unwrap().sets.is_empty());
        assert!(get_set(&db, &sheet.set.id).await.is_err());
    }

    #[tokio::test]
    async fn concurrent_scratchpad_writes_keep_every_section() {
        let db = pool().await;
        let (a, b) = tokio::join!(
            write_scratchpad(&db, "p", None, "A", "first", false),
            write_scratchpad(&db, "p", None, "B", "second", false),
        );
        a.unwrap();
        b.unwrap();
        let body = scratchpad(&db, "p").await.unwrap().unwrap().body.unwrap();
        assert!(body.contains("first") && body.contains("second"), "{body}");
        let (a, b) = tokio::join!(
            write_scratchpad(&db, "p", None, "C", "third", false),
            write_scratchpad(&db, "p", None, "D", "fourth", false),
        );
        a.unwrap();
        b.unwrap();
        let body = scratchpad(&db, "p").await.unwrap().unwrap().body.unwrap();
        assert!(["first", "second", "third", "fourth"].iter().all(|w| body.contains(w)), "{body}");
    }

    #[tokio::test]
    async fn the_scratchpad_is_one_page_per_project_that_diagrams_are_added_to() {
        let db = pool().await;
        assert!(scratchpad(&db, "p").await.unwrap().is_none(), "made on the first write");
        assert!(write_scratchpad(&db, "p", None, "x", "  ", false).await.is_err());

        let map = "```mermaid\nmindmap\n  root((Cells))\n```";
        let pad = write_scratchpad(&db, "p", None, "Mind map: cells", map, false).await.unwrap();
        assert_eq!(pad.set.kind, "scratchpad");
        assert_eq!(pad.set.title, "Scratchpad");
        assert_eq!(pad.body.as_deref(), Some(format!("## Mind map: cells\n\n{map}").as_str()));

        let pad2 = write_scratchpad(&db, "p", None, "Timeline", "```mermaid\ntimeline\n```", false).await.unwrap();
        assert_eq!(pad2.set.id, pad.set.id, "one page, added to");
        let body = pad2.body.unwrap();
        assert!(body.starts_with("## Mind map: cells") && body.ends_with("## Timeline\n\n```mermaid\ntimeline\n```"));
        assert!(scratchpad(&db, "other").await.unwrap().is_none(), "per project");

        let fresh = write_scratchpad(&db, "p", None, "", "only this", true).await.unwrap();
        assert_eq!(fresh.body.as_deref(), Some("only this"));

        // The learner edits it like a sheet; an append past the cap is refused, not cut.
        let edited = update_cheatsheet(&db, &pad.set.id, None, None, None, "mine", None).await.unwrap();
        assert_eq!(edited.body.as_deref(), Some("mine"));
        let big = "x".repeat(MAX_SHEET_CHARS);
        assert!(write_scratchpad(&db, "p", None, "", &big, false).await.is_err());
        assert_eq!(scratchpad(&db, "p").await.unwrap().unwrap().body.as_deref(), Some("mine"));
        assert_eq!(overview(&db, "p").await.unwrap().sets.len(), 1);

        // A save from an editor opened on "mine" keeps what the model added since, below the edit.
        write_scratchpad(&db, "p", None, "Mind map", "```mermaid\nmindmap\n```", false).await.unwrap();
        let saved = update_cheatsheet(&db, &pad.set.id, None, None, None, "mine, edited", Some("mine")).await.unwrap();
        assert_eq!(saved.body.as_deref(), Some("mine, edited\n\n## Mind map\n\n```mermaid\nmindmap\n```"));
        // Nothing added since: a plain save.
        let plain = update_cheatsheet(&db, &pad.set.id, None, None, None, "short", saved.body.as_deref()).await.unwrap();
        assert_eq!(plain.body.as_deref(), Some("short"));
        // Rewritten since (replace), not added to: refused, the page left as it is.
        write_scratchpad(&db, "p", None, "", "fresh page", true).await.unwrap();
        assert!(update_cheatsheet(&db, &pad.set.id, None, None, None, "short, edited", Some("short")).await.is_err());
        assert_eq!(scratchpad(&db, "p").await.unwrap().unwrap().body.as_deref(), Some("fresh page"));
    }

    #[tokio::test]
    async fn answers_all_written_first_are_spread_out() {
        let db = pool().await;
        let q = |n: usize, answer_index| NewQuestion {
            question: format!("Question {n}?"),
            options: (0..4).map(|i| format!("q{n} option {i}")).collect(),
            answer_index,
            explanation: None,
            source: None,
            topic: None,
            difficulty: None,
        };
        let firsts: Vec<_> = (0..6).map(|n| q(n, 0)).collect();
        let quiz = create_quiz(&db, "p", None, "Q", &firsts).await.unwrap();
        let at: Vec<_> = quiz.questions.iter().map(|g| g.answer_index).collect();
        assert!(at.iter().any(|&i| i != at[0]), "not all in one place: {at:?}");
        for (n, g) in quiz.questions.iter().enumerate() {
            assert_eq!(g.options[g.answer_index as usize], format!("q{n} option 0"), "the answer follows its option");
        }
        // Answers already in different places are left as written.
        let mixed: Vec<_> = (0..4).map(|n| q(n, n as i64)).collect();
        let quiz = create_quiz(&db, "p", None, "Q", &mixed).await.unwrap();
        assert_eq!(quiz.questions.iter().map(|g| g.answer_index).collect::<Vec<_>>(), [0, 1, 2, 3]);
        assert_eq!(quiz.questions[1].options[0], "q1 option 0");
    }

    #[tokio::test]
    async fn a_blank_option_does_not_move_the_answer() {
        let db = pool().await;
        let q = |options: &[&str], answer_index| NewQuestion {
            question: "Capital of France?".into(),
            options: options.iter().map(|o| o.to_string()).collect(),
            answer_index,
            explanation: None,
            source: None,
            topic: None,
            difficulty: None,
        };
        let quiz = create_quiz(&db, "p", None, "Q", &[q(&["", "Paris", "Lyon"], 1)]).await.unwrap();
        let got = &quiz.questions[0];
        assert_eq!(got.options[got.answer_index as usize], "Paris");
        // The answer itself blank: the question is dropped, not answered by its neighbour.
        assert!(create_quiz(&db, "p", None, "Q", &[q(&["Paris", "", "Lyon"], 1)]).await.is_err());
    }

    #[tokio::test]
    async fn study_mode_withholds_the_web_and_adds_the_study_tools() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('c', 't', 'p', 0, 0)")
            .execute(&db)
            .await
            .unwrap();
        let mut tools = vec![crate::tools::smart_search::definition(), crate::tools::datetime::definition()];
        assert!(apply(&db, "c", &ToolContext::default(), &mut tools).await);
        let names: Vec<_> = tools.iter().map(|t| t.function.name.as_str()).collect();
        assert!(!names.contains(&"smart_search"));
        assert!(names.contains(&"get_current_datetime"));
        assert!(names.contains(&"make_flashcards") && names.contains(&"make_quiz"));
        assert!(names.contains(&"make_cheatsheet"));
    }

    #[test]
    fn a_study_tool_asks_in_a_line_and_holds_the_model_to_the_sources() {
        let kinds: Vec<&str> = study_tools().iter().map(|t| t.kind).collect();
        assert_eq!(kinds, ["probe", "mind_map", "study_guide", "briefing", "faq", "timeline"]);
        for k in kinds {
            let (ask, told) = study_tool_parts(k, Some(" photosynthesis ")).unwrap();
            assert!(ask.contains("photosynthesis") && !ask.contains('{'), "{ask}");
            assert!(told.contains("search_local_files") && told.contains("The sources don't cover this."), "{k}: {told}");
        }
        assert_eq!(study_tool_parts("faq", None).unwrap().0, "Write an FAQ about these sources.");
        assert!(study_tool_parts("mind_map", None).unwrap().1.contains("Mermaid `mindmap`"));
        assert!(study_tool_parts("timeline", None).unwrap().1.contains("never infer"));
        assert!(study_tool_parts("essay", None).is_none());
        assert!(study_tool_parts("probe", None).unwrap().1.contains("`probe: true`"));
    }

    fn item(id: &str, topic: &str, difficulty: i64) -> ProbeItem {
        ProbeItem { id: id.into(), question: id.into(), options: vec!["a".into(), "b".into()], topic: topic.into(), difficulty, first: None, answered_at: 0 }
    }

    /// Answer the question `next` points at, as the nth answer given.
    fn answer(items: &mut [ProbeItem], id: &str, right: bool, nth: i64) {
        items.iter_mut().find(|i| i.id == id).unwrap().first = Some((right, nth));
    }

    #[test]
    fn a_level_check_goes_up_after_right_and_down_after_wrong_topic_by_topic() {
        let mut items = vec![
            item("a1", "Doping", 1), item("a2", "Doping", 2), item("a3", "Doping", 3),
            item("b1", "BJT", 1), item("b2", "BJT", 2), item("b3", "BJT", 3),
            item("c1", "MOSFET", 1), item("c2", "MOSFET", 2), item("c3", "MOSFET", 3),
        ];
        let next = |items: &[ProbeItem]| probe_state_of("s", "L", items, &serde_json::Value::Null, 0).next.map(|q| q.id);
        assert_eq!(next(&items).as_deref(), Some("a2"), "it starts in the middle of the first topic");
        answer(&mut items, "a2", true, 1);
        assert_eq!(next(&items).as_deref(), Some("a3"), "right: a level up");
        answer(&mut items, "a3", true, 2);
        assert_eq!(next(&items).as_deref(), Some("b2"), "right at the top: known, next topic");
        answer(&mut items, "b2", false, 3);
        assert_eq!(next(&items).as_deref(), Some("b1"), "wrong: a level down");
        answer(&mut items, "b1", true, 4);
        assert_eq!(next(&items).as_deref(), Some("c2"), "right below a wrong: the edge is found");
        answer(&mut items, "c2", false, 5);
        answer(&mut items, "c1", false, 6);
        let st = probe_state_of("s", "L", &items, &serde_json::Value::Null, 0);
        assert!(st.done && st.next.is_none());
        assert_eq!(st.asked, 6, "six of nine questions locate three edges");
        let status: Vec<_> = st.topics.iter().map(|t| (t.name.as_str(), t.status)).collect();
        assert_eq!(status, [("Doping", "known"), ("BJT", "edge"), ("MOSFET", "unknown")]);
        let teach = st.teach.expect("something to teach");
        assert_eq!(teach.topic, "BJT", "the first topic not known, in teaching order");
        assert_eq!(teach.text, "Teach me BJT.");
        assert!(teach.instructions.contains("known: Doping") && teach.instructions.contains("still to learn: MOSFET"));
        assert!(teach.instructions.contains("check question") && teach.instructions.contains("question mark") && teach.instructions.contains("The sources don't cover this."));
        assert!(teach.instructions.contains("`check_for: \"s\"`") && teach.instructions.contains("`topic: \"BJT\"`"));

        // Teach next's check question: wrong keeps BJT to learn; right makes it known and Teach next moves on.
        let mut items = [items, vec![item("k1", "BJT", CHECK_DIFFICULTY), item("k2", "BJT", CHECK_DIFFICULTY)]].concat();
        answer(&mut items, "k1", false, 7);
        let st = probe_state_of("s", "L", &items, &serde_json::Value::Null, 0);
        assert_eq!((st.topics[1].status, st.asked, st.teach.unwrap().topic.as_str()), ("edge", 6, "BJT"), "a check is never asked by the level check");
        answer(&mut items, "k2", true, 8);
        let st = probe_state_of("s", "L", &items, &serde_json::Value::Null, 0);
        assert_eq!(st.topics[1].status, "known");
        assert_eq!(st.teach.unwrap().topic, "MOSFET", "Teach next moves on");
        assert!(st.curriculum.contains("2. BJT<br/><i>known</i>") && st.curriculum.contains("to learn · next"), "{}", st.curriculum);
    }

    #[test]
    fn a_topic_without_a_middle_question_is_not_settled_by_one_answer() {
        let next = |items: &[ProbeItem]| probe_state_of("s", "L", items, &serde_json::Value::Null, 0).next.map(|q| q.id);
        let mut items = vec![item("a1", "Doping", 1), item("a3", "Doping", 3)];
        answer(&mut items, "a1", true, 1);
        assert_eq!(next(&items).as_deref(), Some("a3"), "an easy one right says nothing about the hard one");
        answer(&mut items, "a3", false, 2);
        assert_eq!(next(&items), None);
        assert_eq!(probe_state_of("s", "L", &items, &serde_json::Value::Null, 0).topics[0].status, "edge");
    }

    #[test]
    fn the_curriculum_marks_each_topic_and_the_next_one() {
        let mut items = vec![item("a2", "Doping", 2), item("b2", "Say \"hi\" <now>", 2)];
        answer(&mut items, "a2", true, 1);
        let st = probe_state_of("s", "L", &items, &serde_json::Value::Null, 0);
        assert!(!st.done && st.teach.is_none(), "nothing to teach while every checked topic is known");
        assert!(st.curriculum.starts_with("flowchart TD\n"));
        assert!(st.curriculum.contains("t0[\"1. Doping<br/><i>known</i>\"]:::known"), "{}", st.curriculum);
        assert!(st.curriculum.contains("t0 --> t1"));
        assert!(st.curriculum.contains("Say #quot;hi#quot; #lt;now#gt;"), "labels are escaped: {}", st.curriculum);
        answer(&mut items, "b2", false, 2);
        let st = probe_state_of("s", "L", &items, &serde_json::Value::Null, 0);
        assert!(st.curriculum.contains("to learn · next</i>\"]:::unknown"), "{}", st.curriculum);
    }

    #[test]
    fn prerequisites_are_a_dag_of_known_topics() {
        let names = ["A", "B", "C", "D"];
        let req = serde_json::json!({ "B": ["A", "nope", "B"], "C": ["b"], "A": ["C"], "D": "A" });
        // In teaching order: A needs C, B needs A, so C needing B would close a cycle and is dropped.
        assert_eq!(prerequisite_dag(&names, &req), vec![vec![2], vec![0], vec![], vec![]]);
        assert_eq!(prerequisite_dag(&names, &serde_json::Value::Null), vec![Vec::<usize>::new(); 4]);
    }

    /// Teach next takes the first topic not known whose prerequisites are all
    /// known, and the curriculum draws the edges rather than a chain.
    #[test]
    fn teach_next_waits_for_a_topics_prerequisites() {
        let mut items = vec![item("a2", "Doping", 2), item("b2", "MOSFET", 2), item("c2", "Diode", 2)];
        answer(&mut items, "a2", true, 1);
        answer(&mut items, "b2", false, 2);
        answer(&mut items, "c2", false, 3);
        let req = serde_json::json!({ "MOSFET": ["Diode"], "Diode": ["Doping"] });
        let st = probe_state_of("s", "L", &items, &req, 0);
        assert_eq!(st.topics[1].requires, ["Diode"]);
        assert_eq!(st.teach.unwrap().topic, "Diode", "MOSFET needs Diode, which isn't known yet");
        assert!(st.curriculum.contains("t2 --> t1") && st.curriculum.contains("t0 --> t2"), "{}", st.curriculum);
        assert!(!st.curriculum.contains("t0 --> t1"), "no chain in the model's order: {}", st.curriculum);
    }

    /// A known topic comes back for review on the cards' intervals, counted
    /// from when it was last shown known; a due review comes before new topics.
    #[test]
    fn a_known_topic_comes_due_for_review() {
        let t0 = 1_000 * DAY_MS;
        let mut items = vec![item("a2", "Doping", 2), item("b2", "BJT", 2), item("k1", "Doping", CHECK_DIFFICULTY), item("k2", "Doping", CHECK_DIFFICULTY)];
        answer(&mut items, "a2", true, 1);
        answer(&mut items, "b2", false, 2);
        items[0].answered_at = t0;
        let null = serde_json::Value::Null;
        let st = probe_state_of("s", "L", &items, &null, t0 + DAY_MS - 1);
        assert_eq!((st.topics[0].review_at, st.topics[0].due), (Some(t0 + DAY_MS), false), "first review a day on");
        assert_eq!(st.topics[1].review_at, None, "only a known topic is reviewed");
        let teach = st.teach.unwrap();
        assert_eq!((teach.topic.as_str(), teach.review), ("BJT", false));
        let st = probe_state_of("s", "L", &items, &null, t0 + DAY_MS);
        assert!(st.topics[0].due && st.curriculum.contains("known · review due"));
        let teach = st.teach.unwrap();
        assert_eq!((teach.topic.as_str(), teach.text.as_str(), teach.review), ("Doping", "Review Doping.", true), "a due review first");
        assert!(teach.instructions.contains("`check_for: \"s\"`"));
        // Right on review: six days on from that answer. Wrong: back to partly known, no review.
        answer(&mut items, "k1", true, 3);
        items[2].answered_at = t0 + 2 * DAY_MS;
        let st = probe_state_of("s", "L", &items, &null, t0 + 3 * DAY_MS);
        assert_eq!((st.topics[0].review_at, st.topics[0].due), (Some(t0 + 8 * DAY_MS), false));
        answer(&mut items, "k2", false, 4);
        let st = probe_state_of("s", "L", &items, &null, t0 + 9 * DAY_MS);
        assert_eq!((st.topics[0].status, st.topics[0].review_at), ("edge", None));
        assert_eq!(st.teach.unwrap().topic, "Doping");
    }

    #[tokio::test]
    async fn a_level_check_is_stored_and_read_back_from_the_first_answers() {
        let db = pool().await;
        let q = |topic: &str, d: i64| NewQuestion {
            question: format!("{topic} {d}"),
            options: vec!["right".into(), "wrong".into()],
            answer_index: 0,
            explanation: None,
            source: None,
            topic: Some(topic.into()),
            difficulty: Some(d),
        };
        let bad = NewQuestion { topic: None, ..q("x", 1) };
        assert!(create_probe(&db, "p", None, "", &[q("A", 2), bad], None).await.is_err(), "every question needs a topic");
        let probe = create_probe(&db, "p", None, "", &[q("A", 1), q("A", 2), q("A", 3)], None).await.unwrap();
        assert_eq!((probe.set.kind.as_str(), probe.set.title.as_str()), ("probe", "Level check"));
        let st = probe_state(&db, &probe.set.id).await.unwrap();
        let first = st.next.unwrap();
        assert_eq!(first.difficulty, 2);
        // Options may be shuffled on save (65d159d), so pick by text, not position.
        let at = |text: &str| first.options.iter().position(|o| o == text).unwrap() as i64;
        answer_question(&db, &first.id, at("wrong")).await.unwrap();
        answer_question(&db, &first.id, at("right")).await.unwrap(); // a retry does not change what the check found
        let st = probe_state(&db, &probe.set.id).await.unwrap();
        assert_eq!(st.next.unwrap().difficulty, 1, "wrong first time: a level down");
        assert_eq!(st.topics[0].status, "unknown");
        let quiz = create_quiz(&db, "p", None, "Q", &[q("A", 1)]).await.unwrap();
        assert!(probe_state(&db, &quiz.set.id).await.is_err(), "a quiz is not a level check");

        // Teach next's check question, stored in the level check under its topic.
        assert!(add_check(&db, "p", None, &probe.set.id, &q("Z", 2)).await.is_err(), "the topic must be one of the check's");
        assert!(add_check(&db, "p", None, &quiz.set.id, &q("A", 2)).await.is_err(), "only into a level check");
        assert!(add_check(&db, "other", None, &probe.set.id, &q("A", 2)).await.is_err(), "only into the chat's own project's");
        let check = add_check(&db, "p", None, &probe.set.id, &q("A", 2)).await.unwrap();
        assert_eq!((check.ordinal, check.difficulty), (3, Some(CHECK_DIFFICULTY)));
        answer_question(&db, &check.id, 0).await.unwrap();
        let st = probe_state(&db, &probe.set.id).await.unwrap();
        assert_eq!(st.topics[0].status, "known", "a right answer to the check marks the topic known");
        assert!(st.teach.is_none());
    }

    #[test]
    fn a_letter_answer_is_a_short_reply_naming_one_option() {
        for (reply, want) in [("B", 1), ("b)", 1), ("I think C", 2), ("(a)", 0), ("D.", 3), ("it's b", 1), ("my answer is d", 3), ("A!", 0)] {
            assert_eq!(reads_as_letter_answer(reply), Some(want), "{reply}");
        }
        for reply in ["E", "B?", "A or B", "b because the base current", "a bit lost", "thanks", "", "BC", "option b, then explain why the others are wrong"] {
            assert_eq!(reads_as_letter_answer(reply), None, "{reply}");
        }
    }

    /// The check the last turn asked, while unanswered; nothing once it has
    /// been answered, or once the user has written since.
    #[tokio::test]
    async fn a_pending_check_is_the_last_turns_unanswered_one() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c','t',0,0)").execute(&db).await.unwrap();
        let say = |id: &'static str, role: &'static str, content: String, at: i64| {
            let db = db.clone();
            async move {
                sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'c', ?2, ?3, ?4)")
                    .bind(id).bind(role).bind(content).bind(at).execute(&db).await.unwrap();
            }
        };
        let q = |topic: &str, difficulty: i64| NewQuestion {
            question: "Q".into(), options: vec!["a".into(), "b".into(), "c".into()], answer_index: 1,
            explanation: None, source: None, topic: Some(topic.into()), difficulty: Some(difficulty),
        };
        let probe = create_probe(&db, "p", None, "", &[q("A", 2)], None).await.unwrap();
        let check = add_check(&db, "p", None, &probe.set.id, &q("A", 2)).await.unwrap();
        let result = |id: &str| serde_json::json!([{ "type": "text", "text": serde_json::json!({ "set_id": probe.set.id, "kind": "quiz", "questions": [{ "id": id }] }).to_string() }]).to_string();
        say("u1", "user", "[]".into(), 10).await;
        assert_eq!(pending_check(&db, "c").await, None, "no check asked");
        say("t1", "tool", result(&probe.questions[0].id), 11).await;
        assert_eq!(pending_check(&db, "c").await, None, "a level check's own question is not a Teach next check");
        say("t2", "tool", result(&check.id), 12).await;
        assert_eq!(pending_check(&db, "c").await, Some((check.id.clone(), 3)));
        say("u2", "user", "[]".into(), 13).await;
        assert_eq!(pending_check(&db, "c").await, None, "asked before the user's latest message");
        say("t3", "tool", result(&check.id), 14).await;
        answer_question(&db, &check.id, 1).await.unwrap();
        assert_eq!(pending_check(&db, "c").await, None, "already answered");
    }
}
