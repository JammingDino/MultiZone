//! Sub-agents only when asked (0.24).
//!
//! A zone whose tool config says `"agents": "on_request"` (or any zone without
//! the key, when the app setting `agentsDefault` says so) is not offered the
//! tools that start or reach other agents, nor told about them, unless the
//! user asked for agents in this message. Smaller plans then pay for agents
//! only when someone wants them, and every other request is shorter.
//!
//! Held back: `spawn_subagent`; `send_subchat_message`, `collect_subagents`,
//! `list_subchats` and `read_subchat` while the chat has no sub-agents (so work
//! already running is never stranded, and any message may talk to it: 4 Dec); `ask_zone`; the `teamwork` group unless
//! the chat is itself a sub-agent's or already has sub-agents; and the Leader
//! prompt section. Exempt: leader zones (they exist to delegate) and a chat
//! with a Multizone roster (the user picked its agents). Perspective zones are
//! never touched: the user added them, which is already asking.
//!
//! Asking, for one turn: the `/agents` command, the composer's "Allow
//! sub-agents" switch (it sends `/agents`), words that read as a request for
//! agents (`reads_as_request`), or a `/skill` whose instructions use sub-agents.
//! A zone without the sub-agent tools gets them for that turn (`grant`).

use crate::db::models::Zone;
use crate::llm::types::Tool;
use crate::tools::{ToolContext, ToolId};
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

/// Gone whenever agents are held back.
const START: &[&str] = &["spawn_subagent", "ask_zone"];
/// Gone while held back and the chat has no sub-agents yet.
const FOLLOW_UP: &[&str] = &["send_subchat_message", "collect_subagents", "list_subchats", "read_subchat"];

/// Chats whose running turn the user asked agents for.
static ASKED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn asked_set() -> &'static Mutex<HashSet<String>> {
    ASKED.get_or_init(Default::default)
}

/// Agents are asked for in this chat for as long as this lives: the turn holds
/// it, so its every step, fallback and zone switch sees the same answer.
pub struct Asked(String);

impl Drop for Asked {
    fn drop(&mut self) {
        asked_set().lock().unwrap().remove(&self.0);
    }
}

pub fn ask(chat_id: &str) -> Asked {
    asked_set().lock().unwrap().insert(chat_id.to_string());
    Asked(chat_id.to_string())
}

fn asked(chat_id: &str) -> bool {
    asked_set().lock().unwrap().contains(chat_id)
}

/// Ask for the turn when the chat's latest user message asked (its
/// `agents_asked`, set on send), so a regenerate or a resume asks again.
/// None when it didn't, or when a turn already holds the ask.
pub async fn ask_from_message(db: &SqlitePool, chat_id: &str) -> Option<Asked> {
    if asked(chat_id) {
        return None;
    }
    latest_asked(db, chat_id).await.then(|| ask(chat_id))
}

/// Whether the chat's latest user message asked for agents.
pub async fn latest_asked(db: &SqlitePool, chat_id: &str) -> bool {
    sqlx::query_scalar(
        "SELECT agents_asked FROM messages WHERE chat_id = ?1 AND role = 'user' AND zone_id IS NULL
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .unwrap_or(false)
}

/// What the model is told on a turn the user asked agents for, in a zone that
/// otherwise holds them back.
pub const ASKED_NOTE: &str =
    "The user asked for sub-agents on this message: hand at least part of the work to one, whatever its size.";

/// Whether this turn gets [`ASKED_NOTE`]: asked, and the ask changed something,
/// or the zone is a leader, whose own sizing rule would otherwise outweigh the
/// ask (0.23.2: the Code Team lead went solo in 9 of 9 asked cells).
pub async fn tell_asked(db: &SqlitePool, chat_id: &str, zone: &Zone) -> bool {
    asked(chat_id) && (zone.is_leader || on_request(db, zone).await)
}

/// The zone's `agents` setting, else the app default; true for "on_request".
/// A leader never is.
pub async fn on_request(db: &SqlitePool, zone: &Zone) -> bool {
    if zone.is_leader {
        return false;
    }
    let own = serde_json::from_str::<Value>(&zone.tool_config)
        .ok()
        .and_then(|v| v.get("agents")?.as_str().map(String::from));
    let mode = match own {
        Some(m) => m,
        None => sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.get("agentsDefault")?.as_str().map(String::from))
            .unwrap_or_default(),
    };
    mode == "on_request"
}

/// Whether this turn holds agents back: the zone is on request, nobody asked,
/// and the chat has no Multizone roster.
pub async fn held(db: &SqlitePool, chat_id: &str, zone: &Zone) -> bool {
    if asked(chat_id) || !on_request(db, zone).await {
        return false;
    }
    let roster: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_subagents WHERE chat_id = ?1")
        .bind(chat_id)
        .fetch_one(db)
        .await
        .unwrap_or(0);
    roster == 0
}

/// Add the sub-agent tools for a turn that asked for agents, or once the chat
/// has sub-agents to reach, when the zone doesn't have them: `/agents` on a
/// zone without them (the starter Code Companion, 4 Dec) answered "I can't
/// start sub-agents". Before [`filter`], which still holds back what it holds.
pub async fn grant(db: &SqlitePool, chat_id: &str, ctx: &ToolContext, tools: &mut Vec<Tool>) {
    if tools.iter().any(|t| t.function.name == "spawn_subagent") {
        return;
    }
    let has_subagents = || async {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM chats WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL)",
        )
        .bind(chat_id)
        .fetch_one(db)
        .await
        .unwrap_or(false)
    };
    if asked(chat_id) || has_subagents().await {
        tools.extend(ToolId::Subchat.definitions(ctx));
    }
}

/// Take the agent tools out of a turn's toolset when `held`. By tool name and
/// by group (teamwork's names come from the group), so a group that changes
/// its tools needs no change here.
pub async fn filter(db: &SqlitePool, chat_id: &str, zone: &Zone, ctx: &ToolContext, tools: &mut Vec<Tool>) {
    if !held(db, chat_id, zone).await {
        return;
    }
    let (has_subagents, is_subagent): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM chats WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL),
                EXISTS(SELECT 1 FROM chats WHERE id = ?1 AND initiated_by_zone_id IS NOT NULL)",
    )
    .bind(chat_id)
    .fetch_one(db)
    .await
    .unwrap_or((false, false));
    let teamwork: HashSet<String> =
        ToolId::Teamwork.definitions(ctx).into_iter().map(|t| t.function.name).collect();
    tools.retain(|t| {
        let n = t.function.name.as_str();
        !(START.contains(&n)
            || (!has_subagents && FOLLOW_UP.contains(&n))
            || (!has_subagents && !is_subagent && teamwork.contains(n)))
    });
}

/// Lower case, apostrophes straightened, "subagent"/"sub agent" read as
/// "sub-agent", punctuation as spaces, and padded so phrases match whole words.
fn normalise(text: &str) -> String {
    let lower = text
        .to_lowercase()
        .replace(['\u{2019}', '\u{02BC}'], "'")
        .replace("subagent", "sub-agent")
        .replace("sub agent", "sub-agent");
    let words: String = lower
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '\'' { c } else { ' ' })
        .collect();
    format!(" {} ", words.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Phrases that ask for agents. Requests, not mentions: "the agent I spawned
/// yesterday" must not count. A false positive pays for a sub-agent nobody
/// wanted; a false negative costs nothing, since `/agents` is always there.
const REQUEST_PHRASES: &[&str] = &[
    "use sub-agents", "use a sub-agent", "use sub-agent",
    "spawn sub-agents", "spawn a sub-agent", "spawn agents", "spawn an agent", "start sub-agents",
    "use agents", "use multiple agents", "use several agents",
    "use your team", "use the team", "convene the team", "not solo",
    "ask the other zones", "ask the other zone", "ask another zone",
];
/// These ask only in an order: "review it with sub-agents", not "the trouble with sub-agents".
const IN_AN_ORDER: &[&str] =
    &["with sub-agents", "using sub-agents", "a team of agents", "a team of sub-agents", "with your team", "second opinion from"];
/// Said of code as often as of agents ("run two tasks in parallel", "split this up into functions"): these ask only in
/// an order that names agents too, or in the plainest ones ([`plain_order`]).
const OF_CODE_TOO: &[&str] = &[
    "in parallel", "fan out", "fan this out", "fan it out", "split this up", "split it up", "split the work", "delegate this", "delegate it", "delegate to", "delegate the",
];
const AGENTS: &[&str] = &["agent", "agents", "sub-agent", "sub-agents", "zone", "zones", "team"];

/// Words that, just before a phrase in the same clause, turn it down:
/// "don't use your team", "no need to spawn agents", "never in parallel".
const NEGATIONS: &[&str] =
    &["not", "no", "never", "without", "don't", "dont", "doesn't", "didn't", "won't", "shouldn't", "avoid", "skip"];

/// Words between a negation and a phrase that turn it back into an ask:
/// "don't forget to use your team", "never be afraid to spawn agents".
const UNNEGATE: &[&str] = &["forget", "hesitate", "afraid", "shy", "fail"];

/// Does this message read as asking for agents? Each clause is read on its own,
/// so "No rush, use your team" asks and "don't use your team" doesn't. Fenced
/// code is not the user talking.
pub fn reads_as_request(text: &str) -> bool {
    let mut before = "";
    text.split("```")
        .step_by(2)
        .flat_map(|t| t.split([',', ';', '.', '!', '?', ':', '(', ')', '\n']))
        .filter(|c| !c.trim().is_empty())
        .any(|c| clause_asks(c, std::mem::replace(&mut before, c)))
}

/// `previous`: the clause before this one, empty for the first.
fn clause_asks(clause: &str, previous: &str) -> bool {
    let hay = normalise(clause);
    let mut words: Vec<&str> = hay.split_whitespace().collect();
    // "Can you please …" is the order after it.
    const POLITE: &[&str] = &["please", "ok", "okay", "now", "then", "and", "but", "so", "also", "just", "hey", "thanks"];
    loop {
        match words[..] {
            [w, ..] if POLITE.contains(&w) => drop(words.remove(0)),
            ["can" | "could" | "would" | "will", "you", ..] => drop(words.drain(..2)),
            ["i", "want" | "need", "you", "to", ..] => drop(words.drain(..4)),
            ["i'd", "like", "you", "to", ..] => drop(words.drain(..4)),
            // "I want to review this …" orders the review; "I want to understand …" doesn't.
            ["i", "want" | "need", "to", verb, "this" | "these" | "those" | "them" | "it", ..] if THINKING.contains(&verb) => drop(words.drain(..3)),
            _ => break,
        }
    }
    let words = &words[..];
    let has = |list: &[&str], w: &str| list.contains(&w);
    let who = |w: &str| has(&["i", "we", "you", "they", "he", "she", "it", "people", "agents", "sub-agents"], w);
    let question = match words {
        [w, ..] if has(&["how", "what", "what's", "why", "where", "which", "who", "whose", "is", "are", "am", "was", "were", "does", "did", "has", "had", "should", "may", "might"], w) => true,
        ["do" | "have" | "can" | "could" | "would" | "will", w, ..] => who(w),
        ["when", w, ..] => has(&["should", "do", "does", "is", "are", "can", "would", "to"], w),
        _ => false,
    };
    // "Show me how to use sub-agents" is about them.
    if question || words.windows(2).any(|w| w[0] == "how" && (who(w[1]) && w[1] != "it" || has(&["to", "do", "does", "can", "should", "would"], w[1]))) {
        return false;
    }
    let told = words.first().is_some_and(|w| {
        has(&["i", "i'm", "i've", "we", "we're", "we've", "they", "he", "she", "it", "it's", "my", "our", "the", "a", "an", "this", "that", "these", "those", "there", "some"], w)
    });
    // Not what the user says of themselves or others ("we use agents"), nor of something to be built ("a function to spawn an agent").
    let said_of = |before: &[&str]| match before {
        [.., what, "to" | "that" | "which"] => has(&["function", "class", "method", "script", "program", "app", "button", "endpoint", "code", "command", "tool"], what),
        [.., "when" | "if", "you"] => true,
        [.., w, "can" | "could" | "should" | "would" | "will" | "must" | "may"] => *w != "you",
        [.., w] => has(&["i", "we", "they", "people", "zone", "zones", "app"], w),
        _ => false,
    };
    let asks = |list: &[&str], fits: &dyn Fn(&str, &[&str], &[&str]) -> bool| {
        list.iter().any(|p| {
            let n = p.split(' ').count();
            (0..words.len().saturating_sub(n - 1)).filter(|i| words[*i..i + n].iter().copied().eq(p.split(' '))).any(|i| {
                let before = &words[..i];
                let mut near = before.iter().rev().take(3).take_while(|w| !UNNEGATE.contains(w));
                !near.any(|w| NEGATIONS.contains(w)) && !said_of(before) && fits(p, before, &words[i + n..])
            })
        })
    };
    // "My agents" are the ones the user is building; "where agents run" tells of them.
    let names_agents = words.iter().enumerate().any(|(i, w)| AGENTS.contains(w) && !(i > 0 && has(&["my", "our", "their", "its", "where", "when", "that", "which", "if"], words[i - 1])));
    asks(REQUEST_PHRASES, &|_, _, _| true)
        || !told && asks(IN_AN_ORDER, &|_, _, _| true)
        || !told && !has(&["explain", "describe"], words.first().unwrap_or(&"")) && asks(OF_CODE_TOO, &|p, before, after| names_agents || plain_order(p, before, after))
        // "Fan out" and nothing else: said first, or of a big job. After anything else it is a step of something.
        || matches!(words, ["fan", "out"] | ["fan", "this" | "it", "out"])
            && (previous.is_empty() || normalise(previous).split_whitespace().any(|w| has(&["big", "huge", "large", "lot", "massive"], w)))
}

/// Work that is thought about, not run.
const THINKING: &[&str] = &["work", "research", "review", "look", "investigate", "explore", "tackle", "compare", "audit"];

/// "Delegate this", or thinking to be done in parallel ("review these in parallel"), with no word of code in it.
fn plain_order(phrase: &str, before: &[&str], after: &[&str]) -> bool {
    const CODE: &[&str] = &[
        "class", "method", "function", "functions", "thread", "threads", "goroutines", "worker", "workers", "process", "processes", "handler", "wrapper", "queue", "call", "calls",
        "request", "requests", "fetch", "fetches", "query", "queries", "download", "downloads", "promises", "async", "loop", "loops", "jobs",
    ];
    let of_code = before.iter().chain(after).any(|w| CODE.contains(w));
    !of_code
        && match phrase {
            "in parallel" => match before {
                ["do", what, ..] => ["this", "these", "those", "them", "it", "all", "both"].contains(what),
                // "Check these files in parallel", not "check these two run in parallel".
                ["check", "these" | "those", rest @ ..] => !rest.iter().any(|w| ["run", "runs", "running", "are", "work", "works", "can", "happen", "pass"].contains(w)),
                [w, ..] => THINKING.contains(w),
                [] => false,
            },
            "delegate this" | "delegate it" => before.is_empty(),
            _ => false,
        }
}

/// A `/skill` the composer loaded (its hidden part starts "The user ran the
/// /…") whose instructions use sub-agents.
pub fn skill_uses_agents(hidden: &str) -> bool {
    hidden.starts_with("The user ran the /") && uses_agents(hidden)
}

fn uses_agents(instructions: &str) -> bool {
    instructions.contains("spawn_subagent") || normalise(instructions).contains("sub-agent")
}

/// A skill the model loaded itself (`load_skill`'s result) that relies on
/// sub-agents asks for them, as `/skill` does: for the rest of the turn, while
/// the returned ask lives. None when the turn already asked or it doesn't.
pub fn ask_for_loaded_skill(chat_id: &str, result: &str) -> Option<Asked> {
    let skill: serde_json::Value = serde_json::from_str(result).ok()?;
    let instructions = skill.get("instructions")?.as_str()?;
    (!asked(chat_id) && uses_agents(instructions)).then(|| ask(chat_id))
}

/// The message without `/agents`, when it holds the command. Left as typed
/// when the command is all there is, so the message is never empty.
pub fn take_command(text: &mut String) -> bool {
    match crate::research::take_word(text, "/agents") {
        Some(rest) => {
            if !rest.is_empty() {
                *text = rest;
            }
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loaded_skill_that_relies_on_sub_agents_asks_for_them_for_the_turn() {
        let fan_out = serde_json::json!({ "name": "fan-out", "instructions": "Start a sub-agent per file." }).to_string();
        let plain = serde_json::json!({ "name": "json-output", "instructions": "Return strict JSON." }).to_string();
        assert!(ask_for_loaded_skill("ls1", &plain).is_none());
        assert!(ask_for_loaded_skill("ls1", r#"{"error":"no skill named x"}"#).is_none());
        let held = ask_for_loaded_skill("ls1", &fan_out).expect("asks");
        assert!(asked("ls1"));
        assert!(ask_for_loaded_skill("ls1", &fan_out).is_none(), "already asked this turn");
        drop(held);
        assert!(!asked("ls1"), "the ask ends with the turn");
    }
    use crate::llm::types::ToolFunction;

    async fn pool() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z1','Z','m',0,0)")
            .execute(&pool)
            .await
            .unwrap();
        // `ask` is process-wide: a test that asks takes a chat no other test reads.
        for id in ["c1", "c2", "c3", "c4", "c-subs", "c-grant", "c-regen"] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1,'t',0,0)")
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        pool
    }

    fn zone(tool_config: &str, leader: bool) -> Zone {
        Zone {
            id: "z1".into(),
            name: "Z".into(),
            provider_id: None,
            model: "m".into(),
            system_prompt: None,
            temperature: None,
            max_tokens: None,
            top_p: None,
            tools_enabled: r#"["subchat","teamwork"]"#.into(),
            tool_config: tool_config.into(),
            thinking_enabled: false,
            thinking_effort: "medium".into(),
            include_thinking_in_context: false,
            icon: None,
            accent_color: None,
            is_leader: leader,
            fallback_zone_id: None,
            approvals: None,
            library_entry_id: None,
            chat_id: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn tools() -> Vec<Tool> {
        let mut out = crate::tools::subchat::definitions();
        out.extend(crate::tools::teamwork::definitions());
        out.push(Tool {
            tool_type: "function".into(),
            function: ToolFunction { name: "ask_zone".into(), description: String::new(), parameters: Value::Null },
        });
        out.push(Tool {
            tool_type: "function".into(),
            function: ToolFunction { name: "read_file".into(), description: String::new(), parameters: Value::Null },
        });
        out
    }

    async fn names(pool: &SqlitePool, chat: &str, z: &Zone) -> Vec<String> {
        let ctx = ToolContext::default();
        let mut t = tools();
        filter(pool, chat, z, &ctx, &mut t).await;
        t.into_iter().map(|t| t.function.name).collect()
    }

    /// 4 Dec: `/agents` on a zone without the sub-agent tools (the starter Code
    /// Companion) gets them for that turn, and the follow-up tools stay while the
    /// chat has sub-agents; an unasked turn on such a zone gets nothing new.
    #[tokio::test]
    async fn asking_adds_the_agent_tools_a_zone_lacks() {
        let pool = pool().await;
        let z = zone(r#"{"agents":"on_request"}"#, false);
        let ctx = ToolContext::default();
        let run = |chat: &'static str| {
            let (pool, z, ctx) = (pool.clone(), z.clone(), ctx.clone());
            async move {
                let mut t: Vec<Tool> = tools().into_iter().filter(|t| t.function.name == "read_file").collect();
                grant(&pool, chat, &ctx, &mut t).await;
                filter(&pool, chat, &z, &ctx, &mut t).await;
                t.into_iter().map(|t| t.function.name).collect::<Vec<_>>()
            }
        };
        assert_eq!(run("c-grant").await, vec!["read_file"]);
        let asked = ask("c-grant");
        let names = run("c-grant").await;
        assert!(names.contains(&"spawn_subagent".into()) && names.contains(&"send_subchat_message".into()), "{names:?}");
        drop(asked);
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('s1','t','c-grant','z1',0,0)")
            .execute(&pool).await.unwrap();
        let names = run("c-grant").await;
        assert!(names.contains(&"send_subchat_message".into()) && !names.contains(&"spawn_subagent".into()), "{names:?}");
    }

    #[tokio::test]
    async fn on_request_holds_every_agent_tool_back_and_keeps_the_rest() {
        let pool = pool().await;
        let z = zone(r#"{"agents":"on_request"}"#, false);
        assert_eq!(names(&pool, "c-unasked", &z).await, vec!["read_file"]);
        // Automatic, and a zone that says nothing under the default, keep all.
        assert_eq!(names(&pool, "c-unasked", &zone(r#"{"agents":"auto"}"#, false)).await.len(), tools().len());
        assert_eq!(names(&pool, "c-unasked", &zone("{}", false)).await.len(), tools().len());
    }

    #[tokio::test]
    async fn the_app_default_applies_when_the_zone_is_silent_and_the_zone_wins() {
        let pool = pool().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"agentsDefault\":\"on_request\"}')")
            .execute(&pool)
            .await
            .unwrap();
        assert!(on_request(&pool, &zone("{}", false)).await);
        assert!(!on_request(&pool, &zone(r#"{"agents":"auto"}"#, false)).await);
    }

    #[tokio::test]
    async fn leaders_rosters_and_live_sub_agents_are_exempt() {
        let pool = pool().await;
        let z = zone(r#"{"agents":"on_request"}"#, false);
        // A leader is never held.
        assert_eq!(names(&pool, "c1", &zone(r#"{"agents":"on_request"}"#, true)).await.len(), tools().len());
        // A Multizone roster is the user's choice of agents.
        sqlx::query("INSERT INTO chat_subagents (chat_id, zone_id) VALUES ('c2','z1')").execute(&pool).await.unwrap();
        assert_eq!(names(&pool, "c2", &z).await.len(), tools().len());
        // A chat with a sub-agent keeps collect/list/read and teamwork; still no spawn.
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('sub','s','c3','z1',0,0)")
            .execute(&pool)
            .await
            .unwrap();
        let kept = names(&pool, "c3", &z).await;
        assert!(kept.contains(&"collect_subagents".into()) && kept.contains(&"read_subchat".into()), "{kept:?}");
        assert!(kept.contains(&"team_status".into()), "{kept:?}");
        assert!(!kept.contains(&"spawn_subagent".into()) && !kept.contains(&"ask_zone".into()), "{kept:?}");
        // A sub-agent's own (agent-driven) chat keeps teamwork, not spawn or collect.
        let sub = names(&pool, "sub", &z).await;
        assert!(sub.contains(&"team_status".into()), "{sub:?}");
        assert!(!sub.contains(&"spawn_subagent".into()) && !sub.contains(&"collect_subagents".into()), "{sub:?}");
    }

    /// 4 Dec: once the chat has sub-agents, a message that never mentions
    /// agents can still message and read them; starting new ones still needs the ask.
    #[tokio::test]
    async fn a_chat_with_sub_agents_can_message_them_unasked() {
        let pool = pool().await;
        let z = zone(r#"{"agents":"on_request"}"#, false);
        assert!(!names(&pool, "c-subs", &z).await.contains(&"send_subchat_message".into()), "no sub-agents yet");
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('sub','s','c-subs','z1',0,0)")
            .execute(&pool)
            .await
            .unwrap();
        let kept = names(&pool, "c-subs", &z).await;
        for t in ["send_subchat_message", "read_subchat", "list_subchats", "collect_subagents"] {
            assert!(kept.contains(&t.into()), "{t} kept: {kept:?}");
        }
        assert!(!kept.contains(&"spawn_subagent".into()), "{kept:?}");
    }

    #[tokio::test]
    async fn asking_brings_the_tools_back_for_that_turn_only() {
        let pool = pool().await;
        let z = zone(r#"{"agents":"on_request"}"#, false);
        {
            let _asked = ask("c4");
            assert!(!held(&pool, "c4", &z).await);
            assert_eq!(names(&pool, "c4", &z).await.len(), tools().len());
            assert!(held(&pool, "c-unasked", &z).await, "another chat is not asked");
        }
        assert!(held(&pool, "c4", &z).await);
    }

    /// `/agents` is gone from the stored text, so the message's flag is what a
    /// regenerate reads; the latest user message decides, not an older one.
    #[tokio::test]
    async fn a_regenerate_asks_again_from_the_message() {
        let pool = pool().await;
        let z = zone(r#"{"agents":"on_request"}"#, false);
        let say = |id: &'static str, at: i64, asked: bool| {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at, agents_asked) VALUES (?1,'c-regen','user','[]',?2,?3)")
                .bind(id)
                .bind(at)
                .bind(asked)
        };
        assert!(ask_from_message(&pool, "c-regen").await.is_none(), "no message");
        say("m1", 1, true).execute(&pool).await.unwrap();
        {
            let _asked = ask_from_message(&pool, "c-regen").await.expect("the message asked");
            assert!(!held(&pool, "c-regen", &z).await);
            assert!(tell_asked(&pool, "c-regen", &z).await);
            assert!(!tell_asked(&pool, "c-regen", &zone(r#"{"agents":"auto"}"#, false)).await, "nothing to tell an automatic zone");
            assert!(tell_asked(&pool, "c-regen", &zone(r#"{"agents":"auto"}"#, true)).await, "a leader is told: the ask outranks its sizing");
            assert!(ask_from_message(&pool, "c-regen").await.is_none(), "one ask per turn");
        }
        assert!(held(&pool, "c-regen", &z).await && !tell_asked(&pool, "c-regen", &z).await);
        say("m2", 2, false).execute(&pool).await.unwrap();
        assert!(ask_from_message(&pool, "c-regen").await.is_none(), "the next message did not ask");
    }

    /// The zone field as `POST /api/zones` takes it (camelCase, `toolConfig` a
    /// JSON string) is stored and read back by the gate.
    #[tokio::test]
    async fn the_zone_field_round_trips_through_the_zone_upsert() {
        let pool = pool().await;
        let body = serde_json::json!({
            "name": "Helper", "model": "m", "toolsEnabled": "[\"subchat\"]",
            "toolConfig": "{\"agents\":\"on_request\"}"
        });
        let input: crate::commands::zones::ZoneInput = serde_json::from_value(body).unwrap();
        let saved = crate::commands::zones::upsert_zone_in(&pool, input).await.unwrap();
        assert!(on_request(&pool, &saved).await);
        assert_eq!(serde_json::from_str::<Value>(&saved.tool_config).unwrap()["agents"], "on_request");
    }

    #[test]
    fn the_agents_command_is_taken_out() {
        let mut t = "/agents review the parser".to_string();
        assert!(take_command(&mut t));
        assert_eq!(t, "review the parser");
        let mut t = "review this /Agents".to_string();
        assert!(take_command(&mut t));
        assert_eq!(t, "review this");
        let mut t = "/agents".to_string();
        assert!(take_command(&mut t));
        assert_eq!(t, "/agents");
        let mut t = "see /agentsfile and agents/x".to_string();
        assert!(!take_command(&mut t));
    }

    #[test]
    fn the_phrase_list_reads_requests_not_mentions() {
        for hit in [
            "Use sub-agents to review each module",
            "can you use subagents for this?",
            "Spawn agents for the three parsers",
            "Do these in parallel, please",
            "delegate this to a reviewer",
            "Split this up between a few agents",
            "Ask the other zones what they think",
            "Get a second opinion from the critic",
            "use a sub agent for the tests",
            "Run this with your team (split or compete, your call), not solo.",
            "Use your team for this",
            "No rush, use your team for this",
            "I don't mind how, just use your team",
            "Don't forget to use your team",
            "don't hesitate to spawn agents",
            "never be afraid to use sub-agents",
        ] {
            assert!(reads_as_request(hit), "should ask: {hit}");
        }
        for miss in [
            "the agent I spawned yesterday broke the build",
            "what is a sub-agent?",
            "A team of engineers wrote this parser",
            "parallelise the loop",
            "the delegated tasks finished",
            "Don't use your team for this one",
            "don\u{2019}t use your team",
            "No need to use your team here",
            "Do it without your team",
            "do it without using sub-agents",
            "please do not spawn agents",
            "Never use sub-agents in this repo",
            "you shouldn't use the team for a one-liner",
            "",
        ] {
            assert!(!reads_as_request(miss), "should not ask: {miss}");
        }
    }

    /// A question about code, or a word on agents, starts none: it would be paid for unasked. A plain request does.
    #[test]
    fn a_question_about_code_starts_no_sub_agent_and_a_plain_request_does() {
        for miss in [
            "How do I run two async tasks in parallel in Rust?",
            "Explain the fan out pattern in Go",
            "Split this up into smaller functions",
            "Can you split it up into two files?",
            "Make the three downloads run in parallel",
            "Run the tests in parallel with cargo",
            "Do these requests in parallel instead of one by one",
            "Have the wrapper delegate to the base class",
            "Delegate the call to the inner reader",
            "Should I delegate this to a helper class?",
            "Split the work between four threads",
            "How would I use sub-agents in a program of my own?",
            "What happens when agents run in parallel?",
            "My agents ran in parallel and broke the build",
            "Write a function to spawn an agent for each row",
            "The trouble with sub-agents is what they cost",
            "I got a second opinion from my doctor",
            "Is it worth using sub-agents for this?",
            "Fix the bug where agents run in parallel twice",
            "Update the docs: zones can use sub-agents",
            "We use agents at work and they are slow",
            "I want to build a chat with sub-agents in my app",
            "I want to understand fan out",
            "I need to know what this costs with sub-agents",
            "I want to review this PR about sub-agents",
            "check these 3 threads in parallel",
            "check these two requests run in parallel",
            "Check that the writes happen in parallel",
            "Check whether these tests can run in parallel",
            "check if it is safe to run these in parallel",
            "Pipeline: parse, dedupe, fan out",
            "The service reads the event, fan out, then writes",
            "this is a big topic in Go, how does fan out work",
            "Don't fan out, this is big",
            "this is big, don't fan out",
            "this is big, fan out the events to every subscriber",
            "Here is the script:\n```\n# use agents for this\nrun()\n```\nWhy does it stop?",
        ] {
            assert!(!reads_as_request(miss), "should not ask: {miss}");
        }
        for hit in [
            "Run three agents in parallel on this",
            "Fan out to sub-agents, one for each folder",
            "Split this up between a few agents",
            "Split the work between several sub-agents please",
            "Research these three laptops in parallel",
            "You should use sub-agents here",
            "Can you review these modules in parallel?",
            "Please delegate this",
            "Delegate the tests to another agent",
            "Refactor the parser with sub-agents",
            "I want you to use sub-agents for this",
            "The parser is slow, use sub-agents to find out why",
            "Could you spawn an agent for the docs and one for the tests?",
            "Get a team of agents to look at this",
            "Look at how it works using sub-agents",
            "Review the code of this function and use your team",
            "Fix what is broken here:\n```\nx = 1\n```\nand use agents for it",
            "I want to review this with sub-agents",
            "I need to compare these with sub-agents",
            "check these 3 files in parallel",
            "Can you check those two reports in parallel?",
            "this is big, fan out",
            "It's a lot of folders. Fan this out",
            "Please fan out",
        ] {
            assert!(reads_as_request(hit), "should ask: {hit}");
        }
    }

    #[test]
    fn a_skill_that_uses_sub_agents_asks() {
        assert!(skill_uses_agents("The user ran the /audit skill. …\n\nSpawn one sub-agent per folder."));
        assert!(skill_uses_agents("The user ran the /x skill. …\n\nCall spawn_subagent for each."));
        assert!(!skill_uses_agents("The user ran the /x skill. …\n\nRead the file."));
        assert!(!skill_uses_agents("Some attached file mentions a sub-agent."));
    }
}
