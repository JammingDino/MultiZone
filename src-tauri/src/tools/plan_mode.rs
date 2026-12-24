//! `enter_plan_mode` / `exit_plan_mode` (0.12.0) — the model's own hand on the
//! mode switch.
//!
//! Plan mode is a state of the chat. The user moves it with `/plan` or the Plan
//! panel's switch; the model moves it with these tools, subject to the
//! `planEntry` setting (`plans::PlanEntry`: automatic, ask first, or never).
//! The model's move matters for the case where a request that sounded small
//! turns out to rewrite six files, and the model is the first to know. Every
//! harness worth copying gives the model that move — PI's `EnterPlanMode()`,
//! Claude Code's and Codex's exits — so it lives here too, in both directions:
//!
//! - `enter_plan_mode` takes the model *into* planning mid-turn: the mutating
//!   tools go away from the next step onward, and it keeps investigating with
//!   the reads it still has.
//! - `exit_plan_mode` is the way out, and it is not the model's decision to
//!   make alone — it files the plan and ends the turn. The user edits and
//!   approves it, exactly as `ask_user` hands control back for an answer.
//!
//! The asymmetry is deliberate. Taking away your own permissions needs nobody's
//! consent; handing them back to yourself needs the user's.

use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use crate::plans;
use serde_json::{json, Value};
use sqlx::SqlitePool;

/// Offered whenever the chat is *not* in plan mode and the zone has any tools
/// (0.14.6 — it used to require a mutating one; see `apply_plan_mode`).
///
/// The description is written in the imperative and leads with the triggers,
/// because the failure this tool actually had was not misuse: it was never being
/// called. A model asked in plain words for a plan would write one in prose and
/// never touch the tool, so the user got an answer they could not edit, reorder
/// or approve — the whole point of the feature — unless they knew to type the
/// function name themselves.
pub fn enter_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "enter_plan_mode".into(),
            description:
                "Switch this chat into plan mode: the way to give the user a plan they can read, \
                 reorder, edit and approve before any of it happens.\n\n\
                 Call it whenever ANY of these is true:\n\
                 - The user asks for a plan, an approach, an outline, a strategy, or how you \
                   would go about something.\n\
                 - The user asks you to hold off, check with them first, or not start yet.\n\
                 - The request is a large deliverable — a report, a document, a design, a piece \
                   of research, a feature — where the shape of the thing should be agreed before \
                   you spend the effort.\n\
                 - The work turns out bigger or riskier than the user is likely to have pictured: \
                   several files, a migration, anything you would want agreed first.\n\n\
                 This tool is the ONLY way to produce a plan the user can act on. Writing the \
                 plan out in prose instead does not count and is the specific mistake to avoid — \
                 prose cannot be reordered, edited or approved, and nothing executes it. If you \
                 are about to write a numbered list of what you are going to do, call this \
                 instead.\n\n\
                 It costs little: your mutating tools (if any) are withheld from the next step \
                 onward, you keep every read-only tool, you investigate, and you finish with \
                 `exit_plan_mode`. Do not call it for a question you can simply answer, or for \
                 work you can simply do in a step or two."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "reason": {
                        "type": "string",
                        "description": "One line for the user on why this needs a plan first."
                    }
                },
                "required": ["reason"]
            }),
        },
    }
}

/// The schema of one step, shared by `draft_plan_step` and `exit_plan_mode` so
/// the two cannot describe the same object differently — which they did for
/// about an hour, and the model believed whichever it had read most recently.
fn step_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "step": {
                "type": "string",
                "description": "What is done, in a few words. This is the heading, not the plan."
            },
            "intent": {
                "type": "string",
                "description": "One line: why this step exists — what it achieves."
            },
            "detail": {
                "type": "string",
                "description":
                    "One to three lines of Markdown: what changes and how, with the specific \
                     names, files or values that matter. Not an essay."
            },
            "acceptance": {
                "type": "string",
                "description": "Optional. One line: how to tell the step is done, when that is not obvious."
            },
            "files": {
                "type": "array",
                "items": { "type": "string" },
                "description": "The files this step expects to touch."
            },
            "risk": {
                "type": "string",
                "enum": ["low", "medium", "high"],
                "description": "How much damage getting this step wrong does. Be honest.",
                "default": "low"
            }
        },
        "required": ["step"]
    })
}

/// Offered only while the chat *is* in plan mode: build the plan a step at a
/// time instead of in one argument blob.
///
/// The one-shot shape is what produced the plans this release exists to fix. A
/// model asked for eight steps in a single call budgets its attention across all
/// eight, and the result is eight headings — because there is no point in the
/// call at which it is thinking about step 5 and nothing else. Here there is:
/// one call, one step, and the tool result says how many are down and asks for
/// the next.
pub fn draft_step_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "draft_plan_step".into(),
            description:
                "For a long plan: write one step and append it to the plan document, one call \
                 per step, in order. A short plan goes straight to `exit_plan_mode` instead. The \
                 first call should also carry `title`, `goal` and `context`; later calls need \
                 only `step`. Use `replace_index` to rewrite a step you have already drafted. \
                 Nothing is shown to the user until you call `exit_plan_mode`."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "A few words naming the plan, e.g. \"Procedural animation report\"."
                    },
                    "goal": {
                        "type": "string",
                        "description": "One line: what is true once this is done."
                    },
                    "context": {
                        "type": "string",
                        "description":
                            "Optional, a few lines of Markdown: a key decision or assumption, and \
                             open questions only if they are real. Send it on the first call; \
                             sending it again replaces it."
                    },
                    "step": step_schema(),
                    "replace_index": {
                        "type": "integer",
                        "description":
                            "Rewrite the step at this 1-based position instead of appending. \
                             Omit to append."
                    }
                },
                "required": []
            }),
        },
    }
}

/// Read a plan back — this chat's, or any plan by id.
///
/// Plan mode's own output outlives the context that produced it: the plan is a
/// row and a Markdown file, and by the time step 6 of it is running, the turn
/// that wrote step 6's specification may have been compacted away. This is how
/// the model gets it back, and it is deliberately not `read` — the plan
/// document lives in the app data directory, which is outside every zone's
/// allowed roots and should stay that way.
pub fn read_plan_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "read_plan".into(),
            description:
                "Read a plan back in full — every step with its specification, and the context it \
                 was agreed under. With no arguments it returns the plan currently in force for \
                 this chat (or the most recent one), plus an index of the others. Use it when you \
                 are executing a plan and need the detail of the step you are on, or when an \
                 earlier plan in this conversation has scrolled out of your context."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "plan_id": {
                        "type": "string",
                        "description": "A specific plan's id, from an earlier result or the index. Omit for this chat's current plan."
                    },
                    "step": {
                        "type": "integer",
                        "description": "Return only this 1-based step, in full. Omit for the whole plan."
                    }
                },
                "required": []
            }),
        },
    }
}

/// Offered only while the chat *is* in plan mode.
/// `run_tools`: the tools the run will have once the plan is approved, so the
/// plan holds only steps they can carry out (a Haiku zone with no shell planned
/// "run npm test" three times out of three, and failed that step each time).
pub fn exit_definition(run_tools: &[String]) -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "exit_plan_mode".into(),
            description:
                "File your plan and hand it to the user, who reads, edits and approves it before \
                 anything runs. Keep it short: a few steps, a line or three of detail each. This \
                 call is the request for approval — do not also ask in prose, and do not restate \
                 the plan in your answer. Pass the whole plan here; if you drafted with \
                 `draft_plan_step`, call this with no arguments instead. Use it once you have \
                 looked into the work. The turn ends here; execution begins when the user \
                 approves."
                    .to_string()
                    + &format!(
                        "\n\nOnce approved, the run has these tools and no others: {}. Plan only steps \
                         they can carry out. Something they cannot do (running a build or tests with \
                         no tool that runs commands, say) is not a step: name it in `context` as \
                         something for the user to run.",
                        run_tools.join(", ")
                    ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "A few words naming the plan, e.g. \"Add plan mode\"."
                    },
                    "goal": {
                        "type": "string",
                        "description": "One line: what is true once this is done."
                    },
                    "context": {
                        "type": "string",
                        "description":
                            "Optional, a few lines: a key decision or assumption, and open \
                             questions only if they are real."
                    },
                    "steps": {
                        "type": "array",
                        "description":
                            "The plan, in order — usually 3 to 7 steps. Omit entirely if you \
                             drafted it with `draft_plan_step`.",
                        "items": step_schema()
                    }
                },
                "required": []
            }),
        },
    }
}

pub async fn enter(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let reason = args
        .get("reason")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    if plans::in_plan_mode(db, chat_id).await {
        return Ok(json!({
            "ok": true,
            "rendered": "plan_mode",
            "planMode": true,
            "note": "Already in plan mode — carry on investigating, then call `exit_plan_mode`.",
        })
        .to_string());
    }
    plans::set_plan_mode(db, chat_id, true).await?;
    crate::events::record(
        db,
        chat_id,
        None,
        None,
        "plan_mode",
        "The model switched itself into plan mode",
        Some(json!({ "reason": reason })),
    )
    .await;
    Ok(json!({
        "ok": true,
        "rendered": "plan_mode",
        "planMode": true,
        "reason": reason,
        // The turn's system prompt was built before plan mode was on, so the
        // plan-mode rules (ask first, keep it short) arrive here or not at all.
        "note": format!(
            "Plan mode is on. Your mutating tools are withheld from here on. Investigate \
             with the read-only tools, then call `exit_plan_mode` with the plan.\n\n{}",
            plans::plan_mode_preamble()
        ),
    })
    .to_string())
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// `draft_plan_step` — one step, written properly, appended to the working
/// draft and to its document on disk.
pub async fn draft_step(
    args: &Value,
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
) -> AppResult<String> {
    let title = str_arg(args, "title");
    let goal = str_arg(args, "goal");
    let context = str_arg(args, "context");
    let step_raw = args.get("step");

    if title.is_none() && goal.is_none() && context.is_none() && step_raw.is_none() {
        return Ok(json!({
            "error": "draft_plan_step needs at least one of `step`, `title`, `goal` or `context`.",
        })
        .to_string());
    }

    let mut plan = plans::open_working_draft(db, chat_id, zone_id, title, goal, context).await?;

    if let Some(raw) = step_raw {
        let Some(step) = plans::PlanStep::sanitize(raw) else {
            return Ok(json!({
                "error": "that step carried no `step` text — a step needs a name, however short.",
            })
            .to_string());
        };
        let thin = step.is_thin();
        let replace = args
            .get("replace_index")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);
        plan = match plans::put_draft_step(db, &plan.id, step, replace).await {
            Ok(p) => p,
            Err(e) => {
                return Ok(json!({
                    "error": e.to_string(),
                    "hint": "Rewrite an existing step with `replace_index`, or file what you have \
                             with `exit_plan_mode`.",
                })
                .to_string())
            }
        };
        let count = plan.parsed_steps().len();
        return Ok(json!({
            "ok": true,
            "rendered": "plan_draft",
            "planId": plan.id,
            "title": plan.title,
            "docPath": plan.doc_path,
            "steps": count,
            "note": if thin {
                "Step recorded, but it has no `detail`. Add a line or two on what changes and \
                 how with `replace_index`, then draft the next step."
            } else {
                "Step recorded. Draft the next one, or call `exit_plan_mode` when the plan is \
                 complete. Nothing is shown to the user until you do."
            },
        })
        .to_string());
    }

    Ok(json!({
        "ok": true,
        "rendered": "plan_draft",
        "planId": plan.id,
        "title": plan.title,
        "docPath": plan.doc_path,
        "steps": plan.parsed_steps().len(),
        "note": "Header recorded. Now draft the steps, one call each.",
    })
    .to_string())
}

/// `read_plan` — a plan back in full, from the row rather than from memory.
pub async fn read(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let wanted = str_arg(args, "plan_id");
    let all = plans::list_for_chat(db, chat_id).await.unwrap_or_default();

    let plan = match wanted {
        // An id can name any chat's plan: reachable as that chat's sub-agents are.
        Some(id) => match plans::get(db, id).await {
            Ok(p) if crate::chat_lock::ensure_reachable(db, Some(chat_id), &p.chat_id).await.is_ok() => Some(p),
            _ => None,
        },
        None => {
            // The one that matters now, in order: what is running, what the
            // user is being asked about, what is being written, then whatever
            // happened last.
            let pick = |status: &str| all.iter().rev().find(|p| p.status == status).cloned();
            pick("executing")
                .or_else(|| pick("approved"))
                .or_else(|| all.iter().rev().find(|p| matches!(p.status.as_str(), "paused" | "stopped")).cloned()) // `active_plan`: the newest of them
                .or_else(|| pick("draft"))
                .or_else(|| pick("drafting"))
                .or_else(|| all.last().cloned())
        }
    };

    let Some(plan) = plan else {
        return Ok(json!({
            "error": match wanted {
                Some(id) => format!("no plan with id `{id}`"),
                None => "this chat has no plans yet".to_string(),
            },
            "plans": all.iter().map(|p| json!({
                "planId": p.id, "title": p.title, "status": p.status,
            })).collect::<Vec<_>>(),
        })
        .to_string());
    };

    // A single step, when that is all that was asked for — the common case
    // mid-run, and far cheaper than re-reading a thirty-step plan to get one.
    if let Some(n) = args.get("step").and_then(|v| v.as_u64()).map(|n| n as usize) {
        let steps = plan.parsed_steps();
        let Some(step) = n.checked_sub(1).and_then(|i| steps.get(i)) else {
            return Ok(json!({
                "error": format!("step {n} is outside this plan (it has {} steps)", steps.len()),
            })
            .to_string());
        };
        return Ok(json!({
            "ok": true,
            "planId": plan.id,
            "title": plan.title,
            "index": n,
            "of": steps.len(),
            "step": step,
        })
        .to_string());
    }

    let mut payload = plan.to_json();
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("ok".into(), json!(true));
        obj.insert("document".into(), json!(plans::render_doc(&plan)));
        if all.len() > 1 {
            obj.insert(
                "otherPlans".into(),
                json!(all
                    .iter()
                    .filter(|p| p.id != plan.id)
                    .map(|p| json!({
                        "planId": p.id, "title": p.title, "status": p.status,
                    }))
                    .collect::<Vec<_>>()),
            );
        }
    }
    Ok(payload.to_string())
}

/// File the plan. Returns the artifact with `status: "waiting_for_user"`; the
/// agentic loop ends the turn on it, the way it does for `ask_user`.
///
/// Two ways in. A plan drafted step by step with `draft_plan_step` is already a
/// row, and this call just files it. A plan passed here whole still works —
/// a model that never reached for the drafting tool, or one revising after a
/// rejection, should not be forced through a second round trip.
pub async fn exit(
    args: &Value,
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
) -> AppResult<String> {
    let raw = args
        .get("steps")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty());

    let plan = match raw {
        Some(raw) => {
            if raw.len() > plans::MAX_STEPS {
                return Ok(json!({
                    "error": format!(
                        "Too many steps ({}); a plan the user can read stops at {}. Group the small ones.",
                        raw.len(),
                        plans::MAX_STEPS
                    ),
                })
                .to_string());
            }
            let steps = plans::sanitize_steps(raw);
            if steps.is_empty() {
                return Ok(json!({
                    "error": "no valid steps — each step needs a non-empty 'step' string",
                })
                .to_string());
            }
            let title = str_arg(args, "title").unwrap_or("Plan");
            // A model can call this without ever having been in plan mode — it
            // decided on its own that the work wanted agreeing first. That is
            // the same request for approval, so it is honoured rather than
            // refused; the mode is set so the chat is visibly waiting on the
            // user rather than silently able to act.
            plans::set_plan_mode(db, chat_id, true).await?;
            plans::save_draft(
                db,
                chat_id,
                zone_id,
                title,
                str_arg(args, "goal"),
                str_arg(args, "context"),
                &steps,
            )
            .await?
        }
        None => {
            // No steps in the call: file the working draft, if there is one.
            let Some(draft) = plans::working_draft(db, chat_id, zone_id).await else {
                return Ok(json!({
                    "error": "there is no drafted plan to file, and this call carried no `steps`.",
                    "hint": "Draft the plan with `draft_plan_step` (one call per step), then call \
                             `exit_plan_mode` again — or pass the whole plan as `steps` here.",
                })
                .to_string());
            };
            if draft.parsed_steps().is_empty() {
                return Ok(json!({
                    "error": "the drafted plan has no steps yet.",
                    "hint": "Add them with `draft_plan_step`, one call each.",
                })
                .to_string());
            }
            // Late header fields are still worth taking — a model often names
            // the plan properly only once it can see the whole of it.
            plans::open_working_draft(
                db,
                chat_id,
                zone_id,
                str_arg(args, "title"),
                str_arg(args, "goal"),
                str_arg(args, "context"),
            )
            .await?;
            plans::set_plan_mode(db, chat_id, true).await?;
            plans::file_working_draft(db, &draft.id).await?
        }
    };

    let steps = plan.parsed_steps();
    // In a Multizone run this chat may be a subchat, in which case the plan
    // belongs under the leader's rather than standing alone in a conversation
    // nobody is watching (0.12.1).
    plans::link_to_parent_plan(db, &plan.id, chat_id).await?;
    crate::events::record(
        db,
        chat_id,
        None,
        zone_id,
        "plan_filed",
        format!("A plan was proposed: “{}” ({} steps)", plan.title, steps.len()),
        Some(plan.to_json()),
    )
    .await;

    let thin = steps.iter().filter(|s| s.is_thin()).count();
    let mut payload = plan.to_json();
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("rendered".into(), json!("plan_proposal"));
        obj.insert("status".into(), json!("waiting_for_user"));
        obj.insert(
            "note".into(),
            json!(if thin * 2 > steps.len() {
                "Plan filed, though most of its steps carry little or no detail — the user is \
                 being asked to approve headings. Waiting for them now; say nothing further this \
                 turn, and if they send it back, add the specifications."
            } else {
                "Plan filed. Waiting for the user to edit and approve it — say nothing further \
                 this turn."
            }),
        );
    }
    Ok(payload.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn read_plan_gives_the_plan_the_next_turn_works_through() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (chat, lock) in [("mine", None), ("other", Some("app"))] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at, lock_kind) VALUES (?1, 't', 0, 0, ?2)").bind(chat).bind(lock).execute(&db).await.unwrap();
        }
        for (id, chat, status, at) in [("paused", "mine", "paused", 1), ("dropped", "mine", "discarded", 2), ("theirs", "other", "approved", 3)] {
            sqlx::query("INSERT INTO plans (id, chat_id, title, steps, status, created_at, updated_at) VALUES (?1, ?2, ?1, '[]', ?3, ?4, ?4)")
                .bind(id).bind(chat).bind(status).bind(at).execute(&db).await.unwrap();
        }
        assert_eq!(plans::active_plan(&db, "mine", None).await.unwrap().id, "paused");
        let read = |args: Value| { let db = db.clone(); async move { serde_json::from_str::<Value>(&read(&args, &db, "mine").await.unwrap()).unwrap() } };
        let v = read(json!({})).await;
        assert_eq!(v["title"], "paused", "{v}");
        assert_eq!(read(json!({ "plan_id": "dropped" })).await["title"], "dropped");
        assert!(read(json!({ "plan_id": "theirs" })).await["error"].is_string());
    }
}
