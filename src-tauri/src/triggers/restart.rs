//! Automation runs across a close, a crash or a restart (docs/TRIGGERS.md, "If MultiZone closes").
//!
//! Every finished step is on the run's row, and inside a step every answer and tool result is in its chat, so a
//! run with `carry_on` goes on from there: the same chat, the same try. What may be repeated is decided here:
//!
//! - A model request, and a call that only reads, is simply made again.
//! - A call that can change something (a command, a file write, an MCP tool, a sub-agent, an approved draft or
//!   comment) is noted on the run before it begins ([`begin_call`]). Noted and unanswered means it may have
//!   happened: the run waits and asks the user.
//! - A call that was still waiting for its approval never began. It is put to the user again, word for word.
//! - A step picked up [`MAX_PICK_UPS`] times without finishing asks too: it may be what closes the app.

use super::{changed, chat_cost, flow, unpriced_tries, Row, RunRow};
use crate::commands::messages::{resume, TurnOverride};
use crate::commands::{message_time, new_id, now_ts};
use crate::error::AppResult;
use crate::llm::types::{ContentPart, ToolCall};
use crate::state::AppState;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Manager};

/// How often one step is picked up by itself before the user is asked.
pub const MAX_PICK_UPS: i64 = 3;

/// `in_call` with what is noted for chat ?1 set: each path of a run has its own. One from before that (a single note, not
/// by chat) is let go: the run had only that one chat.
const NOTES: &str = "CASE WHEN json_valid(in_call) AND json_type(in_call, '$.chatId') IS NULL AND json_type(in_call, '$.waits') IS NULL THEN in_call ELSE '{}' END";

fn at_chat(chat_id: &str) -> String {
    format!("$.\"{chat_id}\"")
}

async fn note(db: &SqlitePool, run_id: &str, chat_id: &str, what: &Value) -> AppResult<()> {
    sqlx::query(&format!("UPDATE trigger_runs SET in_call = json_set({NOTES}, ?1, json(?2)) WHERE id = ?3")).bind(at_chat(chat_id)).bind(what.to_string()).bind(run_id).execute(db).await?;
    Ok(())
}

/// Forget what is noted for a step's chat: it is over, answered, or no longer waits.
pub async fn forget(db: &SqlitePool, run_id: &str, chat_id: &str) -> AppResult<()> {
    sqlx::query(&format!("UPDATE trigger_runs SET in_call = NULLIF(json_remove({NOTES}, ?1), '{{}}') WHERE id = ?2")).bind(at_chat(chat_id)).bind(run_id).execute(db).await?;
    Ok(())
}

fn noted(run: &RunRow, chat_id: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(run.in_call.as_deref()?).ok()?;
    if v[chat_id].is_object() {
        return Some(v[chat_id].clone());
    }
    (v["chatId"] == *chat_id || v["waits"] == true).then_some(v)
}

/// Note a call with an effect before it begins. An error here stops the turn: better not run than not known.
pub async fn begin_call(db: &SqlitePool, run_id: &str, chat_id: &str, message_id: &str, call: &ToolCall) -> AppResult<()> {
    let args = crate::events::summarize_args(&call.function.arguments);
    note(db, run_id, chat_id, &json!({ "chatId": chat_id, "messageId": message_id, "callId": call.id, "tool": call.function.name, "args": args })).await
}

/// Note that the step only waits for the user to approve a call, or no longer does. However often the app closes
/// meanwhile, that is no sign that the step is what closes it.
pub async fn waits(db: &SqlitePool, run_id: &str, chat_id: &str, waits: bool) -> AppResult<()> {
    if waits { note(db, run_id, chat_id, &json!({ "waits": true })).await } else { forget(db, run_id, chat_id).await }
}

/// A step's turn waits for the user's answer to its model's question (`ask_user`). Kept on its entry, so that a close
/// meanwhile, however the automation is set, only has it asked again.
pub struct Asks<'a> {
    app: &'a AppHandle,
    run: RunRow,
    chat_id: &'a str,
    _aside: Option<super::Aside>,
}

impl<'a> Asks<'a> {
    pub async fn begin(app: &'a AppHandle, db: &SqlitePool, run_id: &str, chat_id: &'a str) -> AppResult<Self> {
        waits(db, run_id, chat_id, true).await?;
        let run = super::run_row(db, run_id).await?;
        // The next run doesn't wait for the answer, as with an approval step. In a chat that was there it does: that takes one turn at a time.
        let own_chat = run.log().iter().any(|e| flow::working(e) && e["chatId"] == *chat_id && e["costBefore"].is_null());
        let it = Asks { app, _aside: own_chat.then(|| super::Aside::new(&run.trigger_id)), run, chat_id };
        it.say(db, true).await?;
        Ok(it)
    }

    pub async fn over(self, db: &SqlitePool) -> AppResult<()> {
        waits(db, &self.run.id, self.chat_id, false).await?;
        self.say(db, false).await
    }

    async fn say(&self, db: &SqlitePool, on: bool) -> AppResult<()> {
        mark_asks(db, &self.run, self.chat_id, on).await?;
        changed(self.app, json!({ "id": self.run.trigger_id, "runId": self.run.id }));
        Ok(())
    }
}

async fn mark_asks(db: &SqlitePool, run: &RunRow, chat_id: &str, on: bool) -> AppResult<()> {
    // Its place doesn't change while it is at work (`refreshed`).
    if let Some(at) = run.log().iter().position(|e| flow::working(e) && e["chatId"] == *chat_id) {
        sqlx::query("UPDATE trigger_runs SET steps_log = CASE WHEN ?1 THEN json_set(steps_log, ?2, json('true')) ELSE json_remove(steps_log, ?2) END WHERE id = ?3 AND json_extract(steps_log, ?4) = 'running'")
            .bind(on)
            .bind(format!("$[{at}].asks"))
            .bind(&run.id)
            .bind(format!("$[{at}].status"))
            .execute(db)
            .await?;
    }
    Ok(())
}

/// Is the last thing in this chat still the question a close cut off? Then nothing else went on in it since.
async fn still_asks(db: &SqlitePool, chat_id: &str) -> AppResult<bool> {
    Ok(resume::unanswered_calls(db, chat_id).await?.is_some_and(|(_, calls)| calls.iter().any(|c| c.function.name == "ask_user")))
}

/// Chats whose turn was dropped on purpose ([`closed_while_asking`]): it goes on when they are unlocked.
static SET_ASIDE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);

pub fn was_set_aside(chat_id: &str) -> bool {
    SET_ASIDE.lock().unwrap().remove(chat_id)
}

/// Books what entry `at` of the run spends as it goes, and ends once it waits for an answer in a chat that is locked and open to
/// nobody: the answer can take days, and a chat is encrypted only once no turn is at work in it. Whoever waits for this drops
/// the turn, which then stands as a close would leave it.
pub async fn closed_while_asking(db: &SqlitePool, run_id: &str, at: usize) -> String {
    loop {
        tokio::time::sleep(super::BOOK_EVERY).await;
        if let Err(e) = book(db, run_id, at).await {
            tracing::warn!("automation run {run_id}: what it spends is not booked yet: {e}");
        }
        if crate::questions::pending(None).is_empty() {
            continue;
        }
        let Some(chat) = super::run_row(db, run_id).await.ok().and_then(|r| r.log().get(at).filter(|e| flow::asks(e)).and_then(|e| e["chatId"].as_str().map(String::from))) else { continue };
        if crate::chat_lock::results::closed_to_all(db, &chat).await {
            SET_ASIDE.lock().unwrap().insert(chat.clone());
            return chat;
        }
    }
}

/// The noted call, if it has no result: it may have happened, or half of it.
async fn half_done(db: &SqlitePool, run: &RunRow, chat_id: &str) -> AppResult<Option<Value>> {
    let Some(call) = noted(run, chat_id).filter(|c| c["chatId"] == *chat_id) else { return Ok(None) };
    let open = resume::unanswered_calls(db, chat_id).await?;
    Ok(open.is_some_and(|(m, calls)| call["messageId"] == *m && calls.iter().any(|c| call["callId"] == *c.id)).then_some(call))
}

/// Where a close left a step's chat.
#[derive(Debug, PartialEq)]
pub enum Left {
    /// Its turn never began.
    NotBegun,
    Mid,
    /// Its turn had ended; only the run's row was behind. The time the turn began.
    Over(i64),
}

pub async fn left_at(db: &SqlitePool, chat_id: &str) -> AppResult<Left> {
    let last: Option<(String, i64)> = sqlx::query_as(
        "SELECT turn_id, created_at FROM session_events WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL AND turn_id IS NOT NULL ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await?;
    let Some((turn, at)) = last else { return Ok(Left::NotBegun) };
    // Closed between "resumed" and the turn that resumes it: still cut off.
    sqlx::query("DELETE FROM session_events WHERE turn_id = ?1 AND kind = 'resumed'").bind(&turn).execute(db).await?;
    Ok(match resume::interrupted_turn(db, chat_id).await {
        Some(i) if i.reason == "crash" => Left::Mid,
        _ => Left::Over(at),
    })
}

/// Delete the chat of a try whose turn never began. The run lets go of it, so that it links to the chat the step gets next.
pub async fn drop_unused(db: &SqlitePool, run_id: &str, chat_id: &str) -> AppResult<()> {
    sqlx::query("UPDATE trigger_runs SET chat_id = NULL WHERE id = ?1 AND chat_id = ?2").bind(run_id).bind(chat_id).execute(db).await?;
    sqlx::query("DELETE FROM chats WHERE id = ?1").bind(chat_id).execute(db).await?;
    Ok(())
}

/// Sub-agents of a step's chat that were cut off too: (chat, turn, title).
async fn cut_off_helpers(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<(String, String, String)>> {
    let ids: Vec<String> = sqlx::query_scalar(
        "WITH RECURSIVE d(id) AS (SELECT ?1 UNION SELECT c.id FROM chats c JOIN d ON c.parent_chat_id = d.id WHERE c.initiated_by_zone_id IS NOT NULL)
         SELECT id FROM d WHERE id != ?1",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    let mut out = vec![];
    for id in ids {
        if let Some(i) = resume::interrupted_turn(db, &id).await.filter(|i| i.reason == "crash") {
            out.push((id, i.turn_id, i.chat_title));
        }
    }
    Ok(out)
}

fn doing(call: &Value) -> String {
    let (tool, args) = (call["tool"].as_str().unwrap_or("a tool"), &call["args"]);
    let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
    let issue = format!("{}#{}", s("repo"), args["issue"]);
    match tool {
        "gmail_create_draft" => format!("putting a draft to {} (\"{}\") in Gmail", s("to"), s("subject")),
        "github_comment" => format!("posting a comment on {issue}"),
        "github_add_label" => format!("adding the label \"{}\" to {issue}", s("label")),
        _ if !s("command").is_empty() => format!("running a command:\n\n{}", s("command")),
        "execute_code" => format!("running code:\n\n{}", s("code")),
        _ if crate::events::is_file_mutation(tool) => format!("changing a file ({tool}): {}", [s("path"), s("from")].into_iter().find(|p| !p.is_empty()).unwrap_or_default()),
        _ => format!("using `{tool}`"),
    }
}

/// What to ask before this step may go on, and whether "run it again" is an answer. None: nothing was half done.
async fn question(db: &SqlitePool, run: &RunRow, chat_id: &str) -> AppResult<Option<(String, bool)>> {
    if let Some(call) = half_done(db, run, chat_id).await? {
        return Ok(Some((format!("MultiZone closed while this step was {}\n\nIt may have finished, or only partly. Check, then choose.", doing(&call)), true)));
    }
    let helpers = cut_off_helpers(db, chat_id).await?;
    if !helpers.is_empty() {
        let names: Vec<&str> = helpers.iter().map(|h| h.2.as_str()).collect();
        return Ok(Some((format!("MultiZone closed while a sub-agent of this step was working ({}). What it had begun may be half done. Check, then choose.", names.join(", ")), false)));
    }
    Ok(None)
}

/// The user's answer to [`question`]: `again` runs the half-done call once more (asking for its approval anew),
/// else the model is told that the user wants it left as it is.
pub async fn answered(db: &SqlitePool, run: &RunRow, chat_id: &str, again: bool, note: Option<&str>) -> AppResult<()> {
    let call = half_done(db, run, chat_id).await?;
    if let Some(call) = call.filter(|_| !again) {
        let said = note.filter(|n| !n.trim().is_empty()).map(|n| format!(" The user adds: {}", n.trim())).unwrap_or_default();
        let text = format!("MultiZone closed while this call ran, so its output is lost. The user was asked, and says to carry on without repeating it: take it as done, and don't call it again.{said}");
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_call_id, created_at) VALUES (?1, ?2, 'tool', ?3, ?4, ?5)")
            .bind(new_id())
            .bind(chat_id)
            .bind(serde_json::to_string(&vec![ContentPart::Text { text }])?)
            .bind(call["callId"].as_str())
            .bind(message_time(db, chat_id, now_ts()).await?)
            .execute(db)
            .await?;
    }
    // Asked about once: the next close asks only about what is cut off then.
    for (helper, turn, _) in cut_off_helpers(db, chat_id).await? {
        crate::events::record(db, &helper, Some(&turn), None, "cancelled", "Left where MultiZone closed", None).await;
    }
    forget(db, &run.id, chat_id).await
}

/// What a step has cost so far, its finished tries and the chat it is on, and whether some of that has no price.
pub async fn spent_of(db: &SqlitePool, step: &Value) -> (i64, bool) {
    let tries = step["attempts"].as_array().cloned().unwrap_or_default();
    let mut spent = (tries.iter().filter_map(|a| a["costMicros"].as_i64()).sum(), unpriced_tries(&tries));
    if let Some(chat) = cut_off_chat(step) {
        let cost = chat_cost(db, &chat).await;
        // `yoursFrom`: what the chat had cost when you wrote there. The rest is yours.
        let by_it = cost.micros.min(step["yoursFrom"].as_i64().unwrap_or(i64::MAX));
        spent.0 += (by_it - step["costBefore"].as_i64().unwrap_or(0)).max(0);
        spent.1 |= cost.unpriced;
    }
    spent
}

/// Book what step entry `at` of a run at work has spent since it was last booked. `charged`, what is booked of it, is written in
/// the same statement: a close in between neither loses it nor counts it twice. Gives what is booked of the step now.
pub async fn book(db: &SqlitePool, run_id: &str, at: usize) -> AppResult<i64> {
    let run = super::run_row(db, run_id).await?;
    let Some(step) = run.log().get(at).filter(|e| flow::working(e)).cloned() else { return Ok(0) };
    let (spent, charged) = (spent_of(db, &step).await.0, step["charged"].as_i64().unwrap_or(0));
    if spent > charged {
        sqlx::query("UPDATE trigger_runs SET cost_micros = cost_micros + ?1, steps_log = json_set(steps_log, ?2, ?3) WHERE id = ?4 AND COALESCE(json_extract(steps_log, ?2), 0) = ?5 AND json_extract(steps_log, ?6) IN ('running', 'retrying')")
            .bind(spent - charged)
            .bind(format!("$[{at}].charged"))
            .bind(spent)
            .bind(run_id)
            .bind(charged)
            .bind(format!("$[{at}].status"))
            .execute(db)
            .await?;
    }
    Ok(spent.max(charged))
}

/// Book what the cut-off step (entry `at` of the log) had spent so far on the run, so the day's cap knows of it now.
/// `charged` keeps it from counting twice when the step ends.
pub async fn charge(db: &SqlitePool, run: &RunRow, at: usize, step: &mut Value) -> i64 {
    let (spent, unpriced) = spent_of(db, step).await;
    if unpriced {
        step["unpriced"] = json!(true);
    }
    // Never less than was booked: its chat may be gone since.
    let charged = step["charged"].as_i64().unwrap_or(0);
    let spent = spent.max(charged);
    let more = spent - charged;
    step["charged"] = json!(spent);
    step["costMicros"] = json!(spent);
    if more != 0 {
        let _ = sqlx::query("UPDATE trigger_runs SET cost_micros = cost_micros + ?1, steps_log = json_set(steps_log, ?2, json(?3)) WHERE id = ?4")
            .bind(more)
            .bind(format!("$[{at}]"))
            .bind(step.to_string())
            .bind(&run.id)
            .execute(db)
            .await;
    }
    more
}

/// The chat of the try a step was on (a finished try is in `attempts`). Tries that add to a chat that was there share it:
/// there `try` says how many had finished when this one began (`super::begins_try`).
pub fn cut_off_chat(step: &Value) -> Option<String> {
    let tried = step["attempts"].as_array().is_some_and(|t| step["try"] != t.len() && t.iter().any(|a| a["chatId"] == step["chatId"]));
    step["chatId"].as_str().filter(|_| !tried).map(String::from)
}

/// Is there still something to spend on a step a close left behind? Not when its turn had ended.
pub async fn has_more(db: &SqlitePool, step: Option<&Value>) -> AppResult<bool> {
    let Some(step) = step else { return Ok(false) };
    Ok(match cut_off_chat(step) {
        Some(c) => !matches!(left_at(db, &c).await?, Left::Over(_)),
        None => true,
    })
}

/// What becomes of a run the last close cut off.
pub struct Picked {
    /// The entries of its log to carry on now.
    pub on: Vec<usize>,
    /// A step waits for the user, and says why. The other paths don't wait for that.
    pub asks: bool,
}

/// Look at a run the last close cut off: at each step that was working.
pub async fn pick_up(db: &SqlitePool, run: &RunRow) -> AppResult<Picked> {
    let mut log: Vec<Value> = serde_json::from_str(&run.steps_log).unwrap_or_default();
    let mut open: Vec<usize> = (0..log.len()).filter(|i| flow::working(&log[*i])).collect();
    let mut out = Picked { on: vec![], asks: false };
    let tired = run.resumes >= MAX_PICK_UPS;
    if open.is_empty() && tired {
        // Closed between two steps, again and again: the question is put on the next, which with two paths is not the one
        // after as many as are done.
        if let Some(t) = super::get_row(db, &run.trigger_id).await?.map(|t| t.as_of(run)) {
            let steps = t.steps();
            log = flow::full_log(&steps, !t.prompt.is_empty(), log);
            if let Some(n) = flow::ready(&steps, &mut log).first() {
                log[n - 1]["status"] = json!("running");
                open = vec![n - 1];
            }
            log = flow::stored(&log);
        }
    }
    let mut counts = open.is_empty();
    for at in open {
        let mut step = log[at].clone();
        charge(db, run, at, &mut step).await;
        let chat = cut_off_chat(&step);
        let asked = match &chat {
            Some(c) if flow::asks(&step) => still_asks(db, c).await?,
            _ => false,
        };
        // In a chat that was there before the run: what else goes on in it can't be told from the run's own, so it is the user's to carry on.
        if !step["costBefore"].is_null() && !asked {
            step["status"] = json!("failed");
            step["error"] = json!(super::CUT_OFF);
            log[at] = step;
            sqlx::query("UPDATE trigger_runs SET error = ?1 WHERE id = ?2").bind(super::CUT_OFF).bind(&run.id).execute(db).await?;
            continue;
        }
        let mut ask = match &chat {
            Some(c) if left_at(db, c).await? == Left::Mid => question(db, run, c).await?,
            _ => None,
        };
        // Closed while it waited, for an approval or for its turn at the provider: it did nothing that could close the app.
        let waited = match &chat {
            Some(c) => resume::queued_provider(db, c).await.is_some() || noted(run, c).is_some_and(|n| n["waits"] == true),
            None => false,
        };
        if ask.is_none() && !waited && tired {
            ask = Some((format!("MultiZone closed {} times while this step ran, so it isn't picked up by itself any more. Something in it may be what closes MultiZone.", run.resumes + 1), false));
        }
        if let Some((message, can_repeat)) = ask {
            step["status"] = json!("cut_off");
            step["message"] = json!(message);
            step["canRepeat"] = json!(can_repeat);
            step["at"] = json!(now_ts());
            out.asks = true;
        } else {
            step["carried"] = json!(step["carried"].as_i64().unwrap_or(0) + 1);
            counts |= !waited;
            out.on.push(at);
        }
        log[at] = step;
    }
    sqlx::query("UPDATE trigger_runs SET status = ?1, steps_log = ?2, resumes = resumes + ?3 WHERE id = ?4 AND status IN ('running', 'waiting')")
        .bind(if log.iter().any(flow::asking) { "waiting" } else { "running" })
        .bind(Value::Array(log).to_string())
        .bind(counts as i64)
        .bind(&run.id)
        .execute(db)
        .await?;
    Ok(out)
}

/// Tell the user a run waits for an answer about what was half done.
pub async fn tell(app: &AppHandle, t: &Row, run_id: &str) {
    let db = &app.state::<AppState>().db;
    let Ok(run) = super::run_row(db, run_id).await else { return };
    let log: Vec<Value> = serde_json::from_str(&run.steps_log).unwrap_or_default();
    let title = format!("\"{}\" was cut off and needs you", t.name);
    let mut short: String = log.iter().find(|s| s["status"] == "cut_off").and_then(|s| s["message"].as_str()).unwrap_or("").chars().take(200).collect();
    if crate::chat_lock::results::ensure_run_unlocked(db, run_id).await.is_err() {
        short = crate::chat_lock::results::RUN_LOCKED.into();
    }
    super::tell_user(app, &t.id, run_id, run.chat_id.as_deref(), &title, &short).await;
}

/// A chat Run once makes (`super::ONCE`): from here on it asks first, for good. Its sub-agents and branches do too: the
/// database hands the rule on (migration 460).
pub async fn ask_always(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    mark(db, chat_id, true).await
}

/// This chat asks first until its next message that isn't part of the same work ([`begin_turn`]).
pub async fn ask_for_now(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    mark(db, chat_id, false).await
}

/// `lasts` is only ever raised here: what [`ask_always`] marked stays so.
pub async fn mark(db: impl sqlx::SqliteExecutor<'_>, chat_id: &str, lasts: bool) -> AppResult<()> {
    sqlx::query("INSERT INTO asks_first (chat_id, lasts) VALUES (?1, ?2) ON CONFLICT(chat_id) DO UPDATE SET lasts = MAX(lasts, excluded.lasts)").bind(chat_id).bind(lasts).execute(db).await?;
    Ok(())
}

/// Whether a message about to go into this chat is Run once's work: its answer handed over (`ov.asks_first`), a leader that
/// asks first itself, or what MultiZone sends to go on with work that did (after a usage limit; a turn with nothing in it
/// you would see, as a plan's next step), or a guest, an agent, a schedule, an automation or a goal writing meanwhile. Also asked for a message that has to wait, which keeps the answer.
pub async fn turn_asks(db: &SqlitePool, chat_id: &str, ov: &TurnOverride, shown: bool) -> bool {
    if ov.asks_first {
        return true;
    }
    if ov.agent_driven {
        let parent = sqlx::query_scalar::<_, Option<String>>("SELECT parent_chat_id FROM chats WHERE id = ?1").bind(chat_id).fetch_optional(db).await;
        // Its leader's word never ends what was asked of the chat itself: a run may have handed it an answer.
        return match parent {
            Ok(Some(Some(p))) => asks_first(db, &p).await || asks_first(db, chat_id).await,
            _ => asks_first(db, chat_id).await,
        };
    }
    !by_you(ov, shown) && asks_first(db, chat_id).await
}

/// Is this message your own? Not one that goes on with work, nor a guest's, an agent's, a schedule's, an automation's or a goal's.
pub fn by_you(ov: &TurnOverride, shown: bool) -> bool {
    shown && !(ov.agent_driven || ov.asks_first || ov.continues || ov.guest.is_some() || ov.autonomous || ov.not_yours)
}

/// A new message begins a turn: the chat asks first while it works on Run once's answer, and no longer once you write
/// to it yourself, nor does what it spends count as an automation's then. A turn that is resumed or made again keeps what it
/// had. An error here stops the turn.
pub async fn begin_turn(db: &SqlitePool, chat_id: &str, ov: &TurnOverride, shown: bool) -> AppResult<()> {
    if by_you(ov, shown) {
        super::yours_from_here(db, chat_id, crate::tools::subchat::running_children(chat_id)).await?;
    }
    if turn_asks(db, chat_id, ov, shown).await {
        return ask_for_now(db, chat_id).await;
    }
    sqlx::query("DELETE FROM asks_first WHERE chat_id = ?1 AND lasts = 0").bind(chat_id).execute(db).await?;
    Ok(())
}

/// Must whatever this chat would send, write or run ask first, whatever its zone lets it do? So for the chats Run once made
/// and those under them, and for a chat it handed an answer to while that is worked on. Kept in the database, not told from
/// how the run stands: a run that failed, was deleted or is tried again leaves turns behind that go on.
pub async fn asks_first(db: &SqlitePool, chat_id: &str) -> bool {
    marked(db, chat_id).await.map_or(true, |(known, lasts)| !known || lasts.is_some()) // not known, or a chat that is gone: ask
}

/// The same for the chat's own line about it: "always", or "now" (until your next message).
pub async fn asks_how(db: &SqlitePool, chat_id: &str) -> Option<&'static str> {
    marked(db, chat_id).await.ok()?.1.map(|lasts| if lasts { "always" } else { "now" })
}

/// (is there such a chat, does it ask first and does that last)
async fn marked(db: &SqlitePool, chat_id: &str) -> sqlx::Result<(bool, Option<bool>)> {
    sqlx::query_as(
        "WITH RECURSIVE up(id, parent) AS (
            SELECT id, parent_chat_id FROM chats WHERE id = ?1
            UNION SELECT c.id, c.parent_chat_id FROM chats c JOIN up ON c.id = up.parent
         ) SELECT EXISTS(SELECT 1 FROM up), (SELECT MAX(a.lasts) FROM asks_first a JOIN up ON up.id = a.chat_id WHERE a.lasts OR up.id = ?1)",
    )
    .bind(chat_id)
    .fetch_one(db)
    .await
}

/// Is this chat a step of a run that carries on (or waits to)? The run takes care of it: the window's list of
/// interrupted chats leaves it out.
pub async fn owns(db: &SqlitePool, chat_id: &str) -> bool {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM trigger_runs r JOIN triggers t ON t.id = r.trigger_id WHERE (t.carry_on = 1 OR instr(r.steps_log, '\"asks\":true') > 0) AND r.status IN ('running', 'waiting') AND instr(r.steps_log, ?1) > 0",
    )
    .bind(chat_id)
    .fetch_one(db)
    .await
    .is_ok_and(|n| n > 0)
}

/// Did the chat's turn fail only because its provider could not be reached at all (no network yet, a model server
/// on this computer still starting)? Nothing was sent then.
pub async fn unreachable(db: &SqlitePool, chat_id: &str) -> bool {
    resume::interrupted_turn(db, chat_id).await.filter(|i| i.reason == "outage").and_then(|i| i.error).is_some_and(|e| e.to_lowercase().contains("couldn't connect"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::{run_row, upsert, TriggerInput};

    /// A run on step 2, cut off in chat `c` after the model asked for `bash` (call `k`).
    async fn cut_mid_call() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let t = upsert(&db, TriggerInput { kind: "webhook".into(), prompt: "p".into(), carry_on: Some(true), ..Default::default() }).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chat_usage (chat_id, input_tokens, output_tokens, reported_cost_micros, updated_at) VALUES ('c', 1, 1, 70000, 0)").execute(&db).await.unwrap();
        say(&db, "u", "user", None, None).await;
        crate::events::record(&db, "c", Some("t1"), None, "turn_start", "", None).await;
        say(&db, "a", "assistant", Some(json!([call()])), None).await;
        let log = json!([{ "type": "run", "status": "done", "chatId": "one", "output": "1" }, { "type": "run", "status": "running", "chatId": "c" }]);
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, event, status, step, chat_id, steps_log, cost_micros) VALUES ('r', ?1, 1, 's', '{}', 'running', 1, 'one', ?2, 50000)")
            .bind(&t.id).bind(log.to_string()).execute(&db).await.unwrap();
        db
    }

    fn call() -> ToolCall {
        serde_json::from_value(json!({ "id": "k", "type": "function", "function": { "name": "bash", "arguments": "{\"command\":\"pay rent\"}" } })).unwrap()
    }

    async fn say(db: &SqlitePool, id: &str, role: &str, calls: Option<Value>, answers: Option<&str>) {
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, created_at) VALUES (?1, 'c', ?2, '[]', ?3, ?4, ?5)")
            .bind(id).bind(role).bind(calls.map(|c| c.to_string())).bind(answers).bind(now_ts()).execute(db).await.unwrap();
    }

    async fn run(db: &SqlitePool) -> RunRow {
        run_row(db, "r").await.unwrap()
    }

    /// Picks the run up; does it ask?
    async fn asks(db: &SqlitePool) -> bool {
        pick_up(db, &run(db).await).await.unwrap().asks
    }

    fn step(r: &RunRow) -> Value {
        serde_json::from_str::<Vec<Value>>(&r.steps_log).unwrap().pop().unwrap()
    }

    #[tokio::test]
    async fn a_command_that_had_begun_is_asked_about_never_repeated() {
        let db = cut_mid_call().await;
        begin_call(&db, "r", "c", "a", &call()).await.unwrap();
        assert!(asks(&db).await);
        let r = run(&db).await;
        let s = step(&r);
        assert_eq!((r.status.as_str(), &s["status"], &s["canRepeat"]), ("waiting", &json!("cut_off"), &json!(true)));
        assert!(s["message"].as_str().unwrap().contains("pay rent"), "{s}");
        assert!(super::super::cut_off(&db, i64::MAX).await.unwrap().is_empty(), "the next start leaves the question alone");

        answered(&db, &r, "c", false, Some("It went through")).await.unwrap();
        assert!(resume::unanswered_calls(&db, "c").await.unwrap().is_none(), "the call has its answer, so it isn't made again");
        let told: String = sqlx::query_scalar("SELECT content FROM messages WHERE tool_call_id = 'k'").fetch_one(&db).await.unwrap();
        assert!(told.contains("don't call it again") && told.contains("It went through"), "{told}");
        assert!(question(&db, &run(&db).await, "c").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn run_it_again_leaves_the_call_to_be_made() {
        let db = cut_mid_call().await;
        begin_call(&db, "r", "c", "a", &call()).await.unwrap();
        answered(&db, &run(&db).await, "c", true, None).await.unwrap();
        assert_eq!(resume::unanswered_calls(&db, "c").await.unwrap().unwrap().1.len(), 1);
        assert!(!asks(&db).await, "said to run it: nothing to ask, even after one more close");
    }

    #[tokio::test]
    async fn what_never_began_or_had_ended_carries_on() {
        let db = cut_mid_call().await;
        assert!(!asks(&db).await, "asked for, or waiting for its approval, but not begun");
        assert_eq!(step(&run(&db).await)["carried"], 1);
        begin_call(&db, "r", "c", "a", &call()).await.unwrap();
        say(&db, "x", "tool", None, Some("k")).await;
        assert!(!asks(&db).await, "its result was saved");
    }

    #[tokio::test]
    async fn a_step_that_keeps_closing_the_app_ends_in_a_question() {
        let db = cut_mid_call().await;
        for _ in 0..MAX_PICK_UPS {
            assert!(!asks(&db).await);
        }
        assert!(asks(&db).await);
        let r = run(&db).await;
        assert_eq!((r.status.as_str(), &step(&r)["canRepeat"]), ("waiting", &json!(false)));
        assert_eq!(r.cost_micros, 120_000, "what the cut-off step spent is booked once, however often it is picked up");
    }

    #[tokio::test]
    async fn a_card_that_waits_for_days_is_not_a_crash_loop() {
        let db = cut_mid_call().await;
        waits(&db, "r", "c", true).await.unwrap();
        for _ in 0..10 {
            assert!(!asks(&db).await);
        }
        waits(&db, "r", "c", false).await.unwrap();
        crate::events::record(&db, "c", Some("t1"), None, "queued", "Waiting for P", None).await;
        assert!(!asks(&db).await);
        assert_eq!((run(&db).await.resumes, run(&db).await.in_call), (0, None), "nor is one that waits for its turn");
    }

    /// The run of [`cut_mid_call`], whose step asks the user something in a chat that was there before.
    async fn asks_in_a_chat() -> SqlitePool {
        let db = cut_mid_call().await;
        let question = json!([{ "id": "k", "type": "function", "function": { "name": "ask_user", "arguments": "{}" } }]);
        sqlx::query("UPDATE messages SET tool_calls = ?1 WHERE id = 'a'").bind(question.to_string()).execute(&db).await.unwrap();
        sqlx::query("UPDATE trigger_runs SET steps_log = json_set(steps_log, '$[1].costBefore', 0)").execute(&db).await.unwrap();
        mark_asks(&db, &run(&db).await, "c", true).await.unwrap();
        waits(&db, "r", "c", true).await.unwrap();
        db
    }

    #[tokio::test]
    async fn a_question_a_close_cut_off_is_asked_again() {
        let db = asks_in_a_chat().await;
        assert!(owns(&db, "c").await);
        for _ in 0..10 {
            let picked = pick_up(&db, &run(&db).await).await.unwrap();
            assert_eq!((picked.asks, step(&run(&db).await)["status"].clone()), (false, json!("running")), "however long it waits");
        }
        // The user went on in that chat themselves: nothing is left to ask there.
        say(&db, "x", "tool", None, Some("k")).await;
        say(&db, "u2", "user", None, None).await;
        pick_up(&db, &run(&db).await).await.unwrap();
        assert_eq!(step(&run(&db).await)["status"], "failed");
    }

    #[tokio::test]
    async fn a_question_outlives_a_close_of_a_run_that_does_not_carry_on() {
        let db = asks_in_a_chat().await;
        sqlx::query("UPDATE triggers SET carry_on = 0").execute(&db).await.unwrap();
        sqlx::query("UPDATE trigger_runs SET steps_log = json_set(steps_log, '$[0].status', 'running')").execute(&db).await.unwrap();
        assert!(owns(&db, "c").await, "the start's own list of cut-off chats leaves it out");
        crate::triggers::close_cut_off(&db, &run(&db).await, false).await.unwrap();
        let r = run(&db).await;
        assert_eq!((r.status.as_str(), &r.log()[0]["status"], &r.log()[1]["status"]), ("running", &json!("failed"), &json!("running")));
        mark_asks(&db, &r, "c", false).await.unwrap();
        crate::triggers::close_cut_off(&db, &run(&db).await, false).await.unwrap();
        assert_eq!(run(&db).await.status, "failed", "answered: a step like any other");
    }

    #[test]
    fn a_run_that_asks_holds_up_no_other() {
        let going = super::super::Going::new("asks-t469");
        let count = || super::super::in_flight().lock().unwrap().get("asks-t469").copied();
        let aside = super::super::Aside::new("asks-t469");
        assert_eq!(count(), None);
        let next = super::super::Going::new("asks-t469");
        drop(aside);
        assert_eq!(count(), Some(2), "answered, it is at work again");
        drop((going, next));
        assert_eq!(count(), None);
    }

    #[tokio::test]
    async fn where_a_close_left_a_turn() {
        let db = cut_mid_call().await;
        assert_eq!(left_at(&db, "c").await.unwrap(), Left::Mid);
        crate::events::record(&db, "c", Some("t1"), None, "resumed", "", None).await;
        assert_eq!(left_at(&db, "c").await.unwrap(), Left::Mid, "closed again before the resumed turn began");
        say(&db, "x", "tool", None, Some("k")).await;
        say(&db, "b", "assistant", None, None).await;
        crate::events::record(&db, "c", Some("t1"), None, "turn_end", "", None).await;
        assert!(matches!(left_at(&db, "c").await.unwrap(), Left::Over(_)));
        sqlx::query("DELETE FROM session_events").execute(&db).await.unwrap();
        assert_eq!(left_at(&db, "c").await.unwrap(), Left::NotBegun);
    }

    #[tokio::test]
    async fn a_run_links_to_the_chat_that_did_the_work() {
        let db = cut_mid_call().await;
        let link = || async { sqlx::query_scalar::<_, Option<String>>("SELECT chat_id FROM trigger_runs WHERE id = 'r'").fetch_one(&db).await.unwrap() };
        drop_unused(&db, "r", "other").await.unwrap();
        assert_eq!(link().await.as_deref(), Some("one"), "a later step's chat isn't the run's link");
        sqlx::query("UPDATE trigger_runs SET chat_id = 'c' WHERE id = 'r'").execute(&db).await.unwrap();
        drop_unused(&db, "r", "c").await.unwrap();
        assert!(crate::triggers::take_up(&db, "r", 1, "next").await.unwrap());
        assert_eq!(link().await.as_deref(), Some("next"));
    }
}
