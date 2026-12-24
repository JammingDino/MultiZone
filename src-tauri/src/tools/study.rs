//! `make_flashcards`, `make_quiz`, `make_cheatsheet`, `scratchpad_write`, `study_progress` — the
//! study tools. See `crate::study` for the mode they belong to.
//!
//! Not a zone tool group: they are offered by the mode, to every chat in a
//! study project and to no other, the way plan mode's tools are. A deck made
//! outside a study project would have nowhere to be reviewed.
//!
//! The results carry `cards` / `questions`, never `results`, so the citation
//! renumbering in `citations.rs` leaves them alone: a card's `source` names a
//! file, and is not a `[n]` the answer cites.

use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use crate::study::{self, NewCard, NewQuestion};
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub fn definitions() -> Vec<Tool> {
    vec![
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "make_flashcards".into(),
                description: "Make a deck of flashcards from the project's sources. The deck is \
                    shown to the user, kept, and scheduled for spaced-repetition review. Search \
                    the sources first; every card should be something they say."
                    .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string", "description": "Short name for the deck, e.g. the topic or chapter." },
                        "cards": {
                            "type": "array",
                            "minItems": 1,
                            "maxItems": study::MAX_ITEMS,
                            "items": {
                                "type": "object",
                                "properties": {
                                    "front": { "type": "string", "description": "A question or cue with one answer." },
                                    "back": { "type": "string", "description": "The answer, briefly. Markdown and $math$ are fine (backslashes doubled in JSON)." },
                                    "source": { "type": "string", "description": "The source file it came from." }
                                },
                                "required": ["front", "back"]
                            }
                        }
                    },
                    "required": ["title", "cards"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "make_quiz".into(),
                description: "Make a multiple-choice quiz from the project's sources. The user \
                    answers it in the app and every answer is recorded. One correct option per \
                    question; distractors should be plausible to someone who half-knows the material."
                    .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "probe": { "type": "boolean", "description": "A level check: the app asks the questions adaptively, one topic at a time, to find where the learner's knowledge ends. Every question then needs `topic` and `difficulty`." },
                        "requires": { "type": "object", "additionalProperties": { "type": "array", "items": { "type": "string" } }, "description": "With `probe`: each topic's prerequisites, the other topics to know before it, by topic name. Makes the curriculum a graph; cycles are dropped." },
                        "check_for": { "type": "string", "description": "A level check's set id, when ending a Teach next step: one check question, with its `topic`, added to that check. A right answer marks the topic known." },
                        "questions": {
                            "type": "array",
                            "minItems": 1,
                            "maxItems": study::MAX_ITEMS,
                            "items": {
                                "type": "object",
                                "properties": {
                                    "question": { "type": "string", "description": "Markdown; math as $…$ with backslashes doubled in JSON." },
                                    "options": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 6, "description": "Math in an option goes in $…$ too — never bare LaTeX." },
                                    "answer_index": { "type": "integer", "description": "0-based index of the correct option." },
                                    "explanation": { "type": "string", "description": "Why it is right, shown after answering." },
                                    "source": { "type": "string", "description": "The source file it came from." },
                                    "topic": { "type": "string", "description": "Level checks: the topic's short name, the same on each of its questions." },
                                    "difficulty": { "type": "integer", "enum": [1, 2, 3], "description": "Level checks: 1 a basic fact, 2 using an idea, 3 connecting or applying ideas." }
                                },
                                "required": ["question", "options", "answer_index"]
                            }
                        }
                    },
                    "required": ["title", "questions"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "make_cheatsheet".into(),
                description: "Make a cheat sheet from the project's sources: one dense Markdown \
                    page the user keeps open beside the chat while they study. Short headed \
                    sections, tables, bullet lists and key formulas; no padding. It is saved to the \
                    project and the user can edit it. Pass `set_id` to revise an existing sheet \
                    in place instead of making another. Markdown suits most sheets; when the \
                    layout is the point (a labelled diagram, a colour-coded formula table, a \
                    grid of cards) set `format` to \"html\" or \"svg\" and write the page \
                    yourself in `content`. It is drawn in a locked frame: self-contained, inline \
                    CSS only, no scripts, no external URLs, fonts or images (data: images are \
                    fine). Leave the background to the app's theme or set one on body."
                    .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string", "description": "Short name, e.g. the topic or chapter." },
                        "format": {
                            "type": "string",
                            "enum": ["markdown", "html", "svg"],
                            "description": "markdown (the default) in `markdown`; html or svg in `content`."
                        },
                        "markdown": {
                            "type": "string",
                            "description": "The whole sheet. `##` headings per section; math as $…$ and $$…$$ with backslashes doubled in JSON; cite sources as (file name) where it helps."
                        },
                        "content": {
                            "type": "string",
                            "description": "For format html: the page's HTML (a body fragment or a whole document) with a <style> block. For svg: one <svg> element with a viewBox."
                        },
                        "set_id": { "type": "string", "description": "An existing cheat sheet to replace, from an earlier make_cheatsheet result." }
                    },
                    "required": ["title"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "scratchpad_write".into(),
                description: "Put something on the project's scratchpad: the one page the learner \
                    keeps beside the chat to draw and work on. A mind map, timeline or other \
                    diagram goes on it as a ```mermaid fence; notes as Markdown. In a `mindmap`, write \
                    labels as plain words: brackets, parentheses and quotes read as node shapes \
                    and stop it drawing. It is added under its heading at the end of the page; \
                    `replace` makes it the whole page."
                    .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string", "description": "The heading it goes under, e.g. \"Mind map: photosynthesis\"." },
                        "content": { "type": "string", "description": "Markdown. A diagram as a ```mermaid fenced block." },
                        "replace": { "type": "boolean", "description": "Replace the whole page instead of adding to it. Only when the learner asks to start it afresh." }
                    },
                    "required": ["title", "content"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "study_progress".into(),
                description: "How the user is doing in this project: decks, cards due, quiz \
                    scores, and the questions and cards they keep getting wrong."
                    .into(),
                parameters: json!({ "type": "object", "properties": {} }),
            },
        },
    ]
}

async fn project_or_refusal(db: &SqlitePool, chat_id: &str) -> Result<String, String> {
    study::study_project_for_chat(db, chat_id).await.ok_or_else(|| {
        json!({ "error": "This chat is not in a study project, so there is nowhere to keep a study set." })
            .to_string()
    })
}

fn invalid(e: impl std::fmt::Display) -> String {
    json!({ "error": e.to_string() }).to_string()
}

pub async fn make_flashcards(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let project_id = match project_or_refusal(db, chat_id).await {
        Ok(p) => p,
        Err(refusal) => return Ok(refusal),
    };
    let title = args.get("title").and_then(Value::as_str).unwrap_or("");
    let cards: Vec<NewCard> = match args.get("cards").cloned().map(serde_json::from_value) {
        Some(Ok(c)) => c,
        Some(Err(e)) => return Ok(invalid(format!("cards: {e}"))),
        None => return Ok(invalid("cards is required")),
    };
    match study::create_deck(db, &project_id, Some(chat_id), title, &cards).await {
        Ok(deck) => Ok(json!({
            "set_id": deck.set.id,
            "kind": "flashcards",
            "title": deck.set.title,
            "cards": deck.cards.iter().map(|c| json!({
                "id": c.id, "front": c.front, "back": c.back, "source": c.source,
            })).collect::<Vec<_>>(),
            "note": "The deck is saved to the project and due for review now. Do not repeat the \
                     cards in your reply; the user can see them.",
        })
        .to_string()),
        Err(e) => Ok(invalid(e)),
    }
}

pub async fn make_quiz(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let project_id = match project_or_refusal(db, chat_id).await {
        Ok(p) => p,
        Err(refusal) => return Ok(refusal),
    };
    let title = args.get("title").and_then(Value::as_str).unwrap_or("");
    let questions: Vec<NewQuestion> = match args.get("questions").cloned().map(serde_json::from_value) {
        Some(Ok(q)) => q,
        Some(Err(e)) => return Ok(invalid(format!("questions: {e}"))),
        None => return Ok(invalid("questions is required")),
    };
    if let Some(set_id) = args.get("check_for").and_then(Value::as_str) {
        let [q] = questions.as_slice() else {
            return Ok(invalid("a check question is exactly one question"));
        };
        // Another chat's lock stays shut to this turn, open in the window or not.
        if let Err(e) = study::get_set_as(db, set_id, Some(chat_id)).await {
            return Ok(invalid(e));
        }
        return Ok(match study::add_check(db, &project_id, Some(chat_id), set_id, q).await {
            Ok(q) => json!({
                "set_id": set_id,
                "kind": "quiz",
                "title": if title.trim().is_empty() { "Check" } else { title },
                "questions": [{
                    "id": q.id, "question": q.question, "options": q.options, "answer_index": q.answer_index,
                    "explanation": q.explanation, "source": q.source, "topic": q.topic,
                }],
                "note": "The check question is shown to the learner as a card to answer; a right answer marks \
                         the topic known in their curriculum. Do not repeat the question, options or answer.",
            })
            .to_string(),
            Err(e) => invalid(e),
        });
    }
    let probe = args.get("probe").and_then(Value::as_bool).unwrap_or(false);
    let made = if probe {
        study::create_probe(db, &project_id, Some(chat_id), title, &questions, args.get("requires")).await
    } else {
        study::create_quiz(db, &project_id, Some(chat_id), title, &questions).await
    };
    match made {
        Ok(quiz) => Ok(json!({
            "set_id": quiz.set.id,
            "kind": quiz.set.kind,
            "title": quiz.set.title,
            "questions": quiz.questions.iter().map(|q| json!({
                "id": q.id,
                "question": q.question,
                "options": q.options,
                "answer_index": q.answer_index,
                "explanation": q.explanation,
                "source": q.source,
                "topic": q.topic,
                "difficulty": q.difficulty,
            })).collect::<Vec<_>>(),
            "note": if probe {
                "The level check is shown to the user, who answers it one question at a time. Do \
                 not reveal or repeat the questions or answers in your reply."
            } else {
                "The quiz is shown to the user to answer. Do not reveal or repeat the answers \
                 in your reply; call `study_progress` later to see how they did."
            },
        })
        .to_string()),
        Err(e) => Ok(invalid(e)),
    }
}

pub async fn make_cheatsheet(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let project_id = match project_or_refusal(db, chat_id).await {
        Ok(p) => p,
        Err(refusal) => return Ok(refusal),
    };
    let title = args.get("title").and_then(Value::as_str).unwrap_or("");
    let format = args.get("format").and_then(Value::as_str).map(str::trim).unwrap_or("markdown");
    let text = |key: &str| args.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    let framed;
    let markdown = match format {
        "" | "markdown" => match text("markdown") {
            Some(m) => m,
            None => return Ok(invalid("markdown is required")),
        },
        // Either field: a model that puts its HTML in `markdown` still gets an HTML sheet.
        _ => match study::framed_sheet(format, text("content").or_else(|| text("markdown")).unwrap_or("")) {
            Ok(body) => {
                framed = body;
                &framed
            }
            Err(e) => return Ok(invalid(e)),
        },
    };
    let set_id = args.get("set_id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let out = match set_id {
        Some(id) => match study::get_set_as(db, id, Some(chat_id)).await {
            Ok(_) => study::update_cheatsheet(db, id, Some(&project_id), Some(chat_id), Some(title), markdown, None).await,
            Err(e) => Err(e),
        },
        None => study::create_cheatsheet(db, &project_id, Some(chat_id), title, markdown).await,
    };
    match out {
        Ok(sheet) => Ok(json!({
            "set_id": sheet.set.id,
            "kind": "cheatsheet",
            "title": sheet.set.title,
            "markdown": sheet.body,
            "revised": set_id.is_some(),
            "note": "The sheet is saved to the project and shown to the user, who can open it in \
                     its own tab. Do not repeat it in your reply.",
        })
        .to_string()),
        Err(e) => Ok(invalid(e)),
    }
}

pub async fn scratchpad_write(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let project_id = match project_or_refusal(db, chat_id).await {
        Ok(p) => p,
        Err(refusal) => return Ok(refusal),
    };
    let title = args.get("title").and_then(Value::as_str).unwrap_or("");
    let Some(content) = args.get("content").and_then(Value::as_str) else {
        return Ok(invalid("content is required"));
    };
    let replace = args.get("replace").and_then(Value::as_bool).unwrap_or(false);
    match study::write_scratchpad(db, &project_id, Some(chat_id), title, content, replace).await {
        Ok(pad) => Ok(json!({
            "set_id": pad.set.id,
            "kind": "scratchpad",
            "chars": pad.body.as_deref().map_or(0, |b| b.chars().count()),
            "note": "It is on the scratchpad, which the learner opens from the Study panel. Do not \
                     repeat it in your reply.",
        })
        .to_string()),
        Err(e) => Ok(invalid(e)),
    }
}

pub async fn progress(db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let project_id = match project_or_refusal(db, chat_id).await {
        Ok(p) => p,
        Err(refusal) => return Ok(refusal),
    };
    Ok(study::progress_report(db, &project_id, chat_id).await?.to_string())
}
