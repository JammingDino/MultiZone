//! Team research (0.23.3): one research run, split across sub-agents.
//!
//! A team run's lead is offered `research_split`. Calling it makes a sub-chat
//! per part on the chat's own zone (a one-off agent spec, as the reviewer's
//! is), arms a part run there on a share of the lead's budget, and runs the
//! parts' turns, at most [`PARALLEL`] at once. Each part's turn is an ordinary
//! research turn: `begin` takes its run, so nothing in the loop changes.
//!
//! When every part is done the pages are merged into the lead's list (a page
//! two parts read gets one number), the parts' notes and answers are moved to
//! those numbers, and the whole lot is the tool's result: the lead reconciles
//! it into the answer, which gets the merged source list as any run does.
//!
//! The budget is split, not multiplied: the parts' shares come out of the
//! lead's budget; at the merge only what a part spent is added back, so the
//! lead is held to its own share and a team costs at most what one agent would.

use crate::commands::messages::{EngineCtx, InputPart, StreamPayload, StreamSink};
use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::research::{self, ResearchRun};
use serde_json::{json, Value};
use std::future::Future;

/// Parts researched at once. shortcut: fixed, not a setting; make it
/// `researchTeamParallel` if a plan's rate limit needs it lower.
pub const PARALLEL: usize = 3;

/// A part's answer, as the lead is given it, is cut to this.
const PART_ANSWER_CHARS: usize = 3000;

/// Run `jobs`, at most `cap` at once, and return their results in order.
pub async fn capped<T, F: Future<Output = T>>(jobs: Vec<F>, cap: usize) -> Vec<T> {
    use futures_util::StreamExt;
    futures_util::stream::iter(jobs).buffered(cap.max(1)).collect().await
}

/// Serve the lead's `research_split` call: the tool result, and the lead run
/// as it now stands. `None` when the chat has no running run.
pub async fn split(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, args: &Value) -> Option<(String, ResearchRun)> {
    let lead = research::running(&ctx.db, chat_id).await?;
    let out = run(ctx, sink, &lead, args)
        .await
        .unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string());
    let lead = research::get(&ctx.db, &lead.id).await.unwrap_or(lead);
    Some((out, lead))
}

/// The questions in a `research_split` call (`{question}` objects or plain strings).
pub fn questions(args: &Value) -> Vec<String> {
    args.get("parts")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| p.get("question").and_then(Value::as_str).or(p.as_str()))
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

fn refuse(why: &str) -> AppResult<String> {
    Ok(json!({ "error": why }).to_string())
}

async fn run(ctx: &EngineCtx, sink: &StreamSink, lead: &ResearchRun, args: &Value) -> AppResult<String> {
    let db = &ctx.db;
    if !research::may_split(db, lead).await {
        return refuse("This run can't split: it isn't team research, or it has split already. Research it yourself.");
    }
    let qs = questions(args);
    if !(research::MIN_PARTS..=research::MAX_PARTS).contains(&qs.len()) {
        return refuse("Give 2-4 parts, each with a `question`; or research it yourself.");
    }
    let k = qs.len();
    let (Some((ss, _)), Some((sf, _))) =
        (research::split_budget(lead.max_searches - lead.searches, k), research::split_budget(lead.max_fetches - lead.fetches, k))
    else {
        return refuse(&format!("Too little budget is left ({}) to split into {k} parts. Research it yourself.", lead.budget().line()));
    };
    // The lead keeps its own share now; at the merge only what the parts spent is added.
    sqlx::query("UPDATE research_runs SET max_searches = max_searches - ?2, max_fetches = max_fetches - ?3, updated_at = ?4 WHERE id = ?1")
        .bind(&lead.id)
        .bind(ss * k as i64)
        .bind(sf * k as i64)
        .bind(now_ts())
        .execute(db)
        .await?;

    // Every part's sub-chat and run first, so the card lists them all at once.
    // A sub-chat on a one-off spec, owned by the chat's zone (any zone, for a
    // chat that has none) so its foreign keys hold — as the reviewer's is.
    let (zone_id, project_id): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT zone_id, project_id FROM chats WHERE id = ?1").bind(&lead.chat_id).fetch_one(db).await?;
    let owner: Option<String> = match zone_id.clone() {
        Some(z) => Some(z),
        None => sqlx::query_scalar("SELECT id FROM zones WHERE chat_id IS NULL ORDER BY created_at LIMIT 1").fetch_optional(db).await?,
    };
    let Some(owner) = owner else {
        return Err(AppError::Invalid("there is no zone to research the parts on".into()));
    };
    let mut subs: Vec<(String, String)> = Vec::new();
    for (i, q) in qs.iter().enumerate() {
        let name = format!("Research part {}", i + 1);
        let spec = json!({
            "name": name,
            "instructions": format!(
                "You research one part of a larger question for the agent that started you. The larger \
                 question: {}\n\nResearch only your part, and answer it plainly with the pages' numbers: \
                 your notes and answer are all the other agent will see.",
                lead.question
            ),
        });
        let sub = new_id();
        let now = now_ts();
        sqlx::query(
            "INSERT INTO chats (id, title, zone_id, project_id, parent_chat_id, initiated_by_zone_id, created_at, updated_at, agent_spec)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)",
        )
        .bind(&sub)
        .bind(format!("↳ {name}"))
        .bind(zone_id.as_deref().unwrap_or(&owner))
        .bind(&project_id)
        .bind(&lead.chat_id)
        .bind(&owner)
        .bind(now)
        .bind(spec.to_string())
        .execute(db)
        .await?;
        let part = research::start(db, &sub, q, Some(ss), Some(sf), Some(false), false).await?;
        sqlx::query("UPDATE research_runs SET parent_run_id = ?2, subchat_id = ?3 WHERE id = ?1")
            .bind(&part.id)
            .bind(&lead.id)
            .bind(&sub)
            .execute(db)
            .await?;
        subs.push((sub, q.clone()));
    }
    sink.notify_chats_changed();
    if let Ok(now) = research::get(db, &lead.id).await {
        sink.emit(&lead.chat_id, StreamPayload::Research { run: &now });
    }

    let jobs: Vec<_> = subs
        .iter()
        .map(|(sub, q)| {
            let parts = vec![InputPart::Text { text: q.clone() }];
            crate::tools::subchat::run_turn_owned(ctx.clone(), sink.clone(), sub.clone(), parts)
        })
        .collect();
    // The parts' progress reaches the lead's card while they run.
    let ticker = async {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
            if let Ok(now) = research::get(db, &lead.id).await {
                sink.emit(&lead.chat_id, StreamPayload::Research { run: &now });
            }
        }
    };
    let results = tokio::select! {
        r = capped(jobs, PARALLEL) => r,
        _ = ticker => unreachable!(),
    };

    // Merge: one page list, the parts' notes and answers on its numbers.
    let now = research::get(db, &lead.id).await?;
    let list = |raw: &str| serde_json::from_str::<Vec<Value>>(raw).unwrap_or_default();
    let (mut sources, mut notes) = (list(&now.sources), list(&now.notes));
    let (mut spent_s, mut spent_f, mut back_s, mut back_f) = (0, 0, 0, 0);
    let mut report = String::new();
    for (i, ((part, (sub, _)), ran)) in now.parts.iter().zip(&subs).zip(results).enumerate() {
        let map = research::merge_sources(&mut sources, &list(&part.sources));
        let finished = ran.is_ok() && part.status == "done";
        report.push_str(&format!("\n\n## Part {}: {}\n", i + 1, part.question));
        if !finished {
            report.push_str("(This part did not finish; use what it has.)\n");
        }
        for n in list(&part.notes) {
            let cited: Vec<i64> = n["sources"].as_array().into_iter().flatten().filter_map(|s| map.get(&s.as_i64()?).copied()).collect();
            let text = n["text"].as_str().unwrap_or("");
            let marks: String = cited.iter().map(|c| format!("[{c}]")).collect();
            report.push_str(&format!("- {text} {marks}\n"));
            notes.push(json!({ "text": format!("Part {}: {text}", i + 1), "sources": cited }));
        }
        let answer = crate::tools::subchat::last_response(db, sub).await.unwrap_or_default();
        let answer = research::renumber(research::without_own_sources(&answer).trim(), &map);
        if !answer.is_empty() {
            let clipped: String = answer.chars().take(PART_ANSWER_CHARS).collect();
            report.push_str(&format!("Its answer: {clipped}\n"));
        }
        spent_s += part.searches;
        spent_f += part.fetches;
        // Only what a part spent is added; its unspent share is not given back (the lead is held to its own).
        back_s += part.searches;
        back_f += part.fetches;
    }
    sqlx::query(
        "UPDATE research_runs SET sources = ?2, notes = ?3, searches = searches + ?4, fetches = fetches + ?5,
         max_searches = max_searches + ?6, max_fetches = max_fetches + ?7, updated_at = ?8 WHERE id = ?1",
    )
    .bind(&lead.id)
    .bind(Value::Array(sources.clone()).to_string())
    .bind(Value::Array(notes).to_string())
    .bind(spent_s)
    .bind(spent_f)
    .bind(back_s)
    .bind(back_f)
    .bind(now_ts())
    .execute(db)
    .await?;
    let after = research::get(db, &lead.id).await?;
    let pages: Vec<String> = sources
        .iter()
        .map(|s| format!("[{}] {} — {}", s["n"], s["title"].as_str().unwrap_or(""), s["url"].as_str().unwrap_or("")))
        .collect();
    Ok(format!(
        "The {k} parts are back. Their pages are numbered for your answer below: cite them as [n]. Reconcile \
         the parts (say where they disagree), fill a real gap with what budget is left ({}), then write the \
         answer.{report}\n## Pages\n{}",
        after.budget().line(),
        pages.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[tokio::test]
    async fn no_more_than_three_parts_run_at_once() {
        let (live, peak) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let jobs: Vec<_> = (0..4)
            .map(|i| {
                let (live, peak) = (live.clone(), peak.clone());
                async move {
                    let now = live.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                    live.fetch_sub(1, Ordering::SeqCst);
                    i
                }
            })
            .collect();
        let out = capped(jobs, PARALLEL).await;
        assert_eq!(out, vec![0, 1, 2, 3], "results keep the parts' order");
        assert_eq!(peak.load(Ordering::SeqCst), 3, "three at once, the fourth waits");
    }

    #[test]
    fn the_parts_are_read_from_objects_or_strings() {
        let qs = questions(&json!({ "parts": [{ "question": " a " }, "b", { "why": "no question" }, ""] }));
        assert_eq!(qs, vec!["a", "b"]);
        assert!(questions(&json!({})).is_empty());
    }
}
