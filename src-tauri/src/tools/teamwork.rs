//! Shared-workspace coordination for multi-agent sessions (0.9.10, 0.23.3).
//!
//! Sub-agents inherit the parent chat's project, so several of them edit one
//! working tree at the same time. Keeping them from overwriting each other is
//! the file tools' job, not theirs: every edit carries the version of the file
//! it was made against, an edit to a file someone changed is applied on top
//! when it touches other lines and refused with their change when it doesn't
//! (`filesystem::edit_file`). Nobody claims or releases anything.
//!
//! What this module adds is the session's shared log. A parallel edit is only
//! safe if the decisions travel with it: "`parse()` now returns None instead of
//! raising" has to reach the agent editing the caller, and a sub-agent cannot
//! read another sub-agent's transcript. The board is where that goes — notes the
//! agents post, and the conflicts and rebases the file tools post for them,
//! which also reach the lead on its next collect.
//!
//! Scope is the *session* — the root chat of the sub-agent family — because that
//! is the boundary of the collaboration.

use crate::commands::{new_id, now_ts};
use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;

/// Notes returned by `team_status`. Enough to carry the session's decisions
/// without turning the board into the whole transcript.
const NOTE_PAGE: i64 = 25;

pub fn definitions() -> Vec<Tool> {
    vec![status_definition(), note_definition()]
}

fn status_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "team_status".into(),
            description:
                "Who else is working, the files each has edited, and the notes the team has posted."
                    .into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
    }
}

fn note_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "post_note".into(),
            description:
                "Post to the session's shared board so every other agent sees it. Use it for a \
                 decision that affects their work, something you are blocked on, or a finding they \
                 would otherwise have to rediscover."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string", "description": "The note — one or two concrete sentences." },
                    "kind": {
                        "type": "string",
                        "enum": ["note", "decision", "blocked", "done"],
                        "description": "What sort of note this is. Default 'note'."
                    }
                },
                "required": ["text"]
            }),
        },
    }
}

// ─── Execution ────────────────────────────────────────────────────────────────

/// `team_status` — the session's agents, the files each has edited, and the
/// note board. Also served to outside agents at `GET /api/chats/:id/team`.
pub async fn status(db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    Ok(status_value(db, chat_id).await?.to_string())
}

pub async fn status_value(db: &SqlitePool, chat_id: &str) -> AppResult<Value> {
    let session = session_root(db, chat_id).await?;
    let now = now_ts();

    // Who changed what, from the checkpoints every write already records.
    let edits: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT f.display_path, COALESCE(json_extract(ch.agent_spec, '$.name'), z.name, cz.name, 'Quick chat'), MAX(c.created_at)
           FROM checkpoint_files f
           JOIN checkpoints c ON c.id = f.checkpoint_id
           JOIN chats ch ON ch.id = c.chat_id
           LEFT JOIN zones z ON z.id = c.zone_id
           LEFT JOIN zones cz ON cz.id = ch.zone_id
          WHERE ch.id = ?1 OR (ch.parent_chat_id = ?1 AND ch.initiated_by_zone_id IS NOT NULL)
          GROUP BY f.path, c.chat_id, c.zone_id
          ORDER BY 3 DESC LIMIT ?2",
    )
    .bind(&session)
    .bind(NOTE_PAGE)
    .fetch_all(db)
    .await?;
    let edit_json: Vec<Value> = edits
        .into_iter()
        .map(|(path, agent, at)| json!({ "path": path, "agent": agent, "minutes_ago": (now - at) / 60_000 }))
        .collect();

    let notes: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT author_name, kind, text, created_at FROM work_notes
          WHERE session_id = ?1 ORDER BY created_at DESC LIMIT ?2",
    )
    .bind(&session)
    .bind(NOTE_PAGE)
    .fetch_all(db)
    .await?;
    // Oldest first: the board reads as a story, and the model's attention lands
    // on the newest note at the end of the tool result rather than the top.
    let note_json: Vec<Value> = notes
        .into_iter()
        .rev()
        .map(|(author, kind, text, created)| {
            json!({
                "from": author,
                "kind": kind,
                "text": text,
                "minutes_ago": (now - created) / 60_000,
            })
        })
        .collect();

    Ok(json!({
        "status": "ok",
        "agents": agents(db, &session).await?,
        "recent_edits": edit_json,
        "board": note_json,
    }))
}

/// `claim_files` / `release_files`, retired in 0.23.3: files are coordinated
/// by the edit tools now. A model quoting an old prompt is told so, once.
// shortcut: remove these names (here, in dispatch and the approval lists) in 0.24.
pub fn retired_claim() -> String {
    json!({ "ok": true, "note": "Files are coordinated automatically; no claim needed." }).to_string()
}

/// `post_note` — broadcast to the session board.
pub async fn note(
    args: &Value,
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
) -> AppResult<String> {
    let text = str_arg(args, "text");
    if text.is_empty() {
        return Ok(err("post_note requires 'text'"));
    }
    let kind = match args.get("kind").and_then(|v| v.as_str()).unwrap_or("note") {
        k @ ("note" | "decision" | "blocked" | "done") => k,
        _ => "note",
    };
    let session = session_root(db, chat_id).await?;
    let me = owner_name(db, chat_id, zone_id).await;
    post(db, &session, chat_id, &me, kind, &text).await?;
    Ok(json!({
        "status": "ok",
        "note": "Posted. Every agent in this session sees it on their next team_status.",
    })
    .to_string())
}

// ─── Edit conflicts (0.23.3) ──────────────────────────────────────────────────

/// Conflicts on one path, by one agent, before it is told to stop editing it.
const CONFLICT_STRIKES: i64 = 2;

/// After `edit` or `write`: name whose change an edit ran into, put conflicts
/// and rebases over another agent's change on the board, and after
/// [`CONFLICT_STRIKES`] conflicts on one file tell the agent to leave it. A
/// result with neither — nearly all of them — comes back untouched.
pub async fn after_edit(
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
    project_dir: Option<&str>,
    out: String,
) -> String {
    if !out.contains("\"changed_by_chat\"") {
        return out;
    }
    let Ok(mut v) = serde_json::from_str::<Value>(&out) else { return out };
    let session = session_root(db, chat_id).await.unwrap_or_else(|_| chat_id.to_string());
    let shared = is_shared_session(db, &session).await.unwrap_or(false);
    let me = owner_name(db, chat_id, zone_id).await;

    let conflict = v.get("error_kind").and_then(Value::as_str) == Some("conflict");
    let mut events: Vec<&mut Value> = if v.get("files").is_some_and(Value::is_array) {
        v["files"].as_array_mut().expect("checked").iter_mut().filter(|f| f.get("changed_by_chat").is_some()).collect()
    } else {
        vec![&mut v]
    };
    let mut strike_path = None;
    let mut shortened = Vec::new();
    for e in events.iter_mut() {
        let full = e.get("path").and_then(Value::as_str).unwrap_or("").to_string();
        // The board and the refusal read better with the path as the agents write it.
        let path = project_dir
            .and_then(|d| std::path::Path::new(&full).strip_prefix(d).ok())
            .map_or(full.clone(), |p| p.to_string_lossy().replace('\\', "/"));
        if path != full {
            shortened.push((full, path.clone()));
        }
        let other = e.get("changed_by_chat").and_then(Value::as_str).map(str::to_string);
        let other_name = match &other {
            Some(c) => owner_name(db, c, chat_zone(db, c).await.as_deref()).await,
            None => "someone outside the agents (the user, a formatter or a shell command)".to_string(),
        };
        if let Some(o) = e.as_object_mut() {
            o.remove("changed_by_chat");
            o.insert("changed_by".into(), json!(other_name));
        }
        if !shared || (!conflict && other.is_none()) {
            continue;
        }
        let (kind, text) = if conflict {
            ("conflict", format!("{path}: {me}'s change ran into {other_name}'s and was refused"))
        } else {
            ("rebased", format!("{path}: {me}'s edit was applied on top of {other_name}'s change"))
        };
        let _ = post(db, &session, chat_id, &me, kind, &text).await;
        if conflict {
            let n: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM work_notes WHERE session_id = ?1 AND author_chat_id = ?2
                   AND kind = 'conflict' AND substr(text, 1, length(?3) + 1) = ?3 || ':'",
            )
            .bind(&session)
            .bind(chat_id)
            .bind(&path)
            .fetch_one(db)
            .await
            .unwrap_or(0);
            if n >= CONFLICT_STRIKES {
                strike_path = Some(path);
            }
        }
    }
    // `path` itself stays absolute for the code that reads it.
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        let err = shortened.iter().fold(err.to_string(), |t, (full, rel)| t.replace(full.as_str(), rel));
        v["error"] = json!(err);
    }
    if let Some(path) = strike_path {
        v["error"] = json!(format!(
            "{} This is your second conflict on {path}: stop editing this file — the lead has been told.",
            v["error"].as_str().unwrap_or_default()
        ));
        v["next"] = json!("Leave this file alone. Finish the rest of your task and say in your reply what you could not change here.");
    }
    v.to_string()
}

async fn chat_zone(db: &SqlitePool, chat_id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT zone_id FROM chats WHERE id = ?1").bind(chat_id).fetch_optional(db).await.ok().flatten().flatten()
}

/// The last board row each leader has been shown conflicts up to, so each is
/// reported once. By rowid, not time: two notes can share a millisecond.
static CONFLICTS_SEEN: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, i64>>> =
    std::sync::OnceLock::new();

/// Conflicts posted in `leader`'s session since it last asked — attached to
/// `collect_subagents` and a blocking `spawn_subagent` result, so the lead hears
/// of them without polling the board. Empty, and nothing to attach, otherwise.
pub async fn new_conflicts(db: &SqlitePool, leader: &str) -> Vec<Value> {
    let Ok(session) = session_root(db, leader).await else { return Vec::new() };
    let seen = |set: Option<i64>| {
        let mut map = CONFLICTS_SEEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        match set {
            Some(r) => map.insert(leader.to_string(), r).unwrap_or(0),
            None => map.get(leader).copied().unwrap_or(0),
        }
    };
    let rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
        "SELECT rowid, author_name, text, created_at FROM work_notes
          WHERE session_id = ?1 AND kind = 'conflict' AND rowid > ?2 ORDER BY rowid ASC",
    )
    .bind(&session)
    .bind(seen(None))
    .fetch_all(db)
    .await
    .unwrap_or_default();
    if let Some((last, ..)) = rows.last() {
        seen(Some(*last));
    }
    let now = now_ts();
    rows.into_iter()
        .map(|(_, from, text, at)| json!({ "from": from, "text": text, "minutes_ago": (now - at) / 60_000 }))
        .collect()
}

// ─── Helpers ──────────────────────────────────────────────────────────────────

fn str_arg(args: &Value, key: &str) -> String {
    args.get(key).and_then(|v| v.as_str()).unwrap_or("").trim().to_string()
}



fn err(message: &str) -> String {
    json!({ "error": message }).to_string()
}


/// The root chat of a sub-agent family — the session every member shares.
///
/// Walks `parent_chat_id` only while the current chat is itself a subchat, so a
/// *branch* (which also has a parent) is its own session rather than being folded
/// back into the chat it forked from.
///
/// Shared with [`crate::tools::terminal`], which scopes a terminal's visibility to
/// the same family: a leader's dev server is one its own sub-agents can query, and
/// one an unrelated chat cannot see.
pub(crate) async fn session_root(db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let mut cur = chat_id.to_string();
    for _ in 0..64 {
        let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT parent_chat_id, initiated_by_zone_id FROM chats WHERE id = ?1",
        )
        .bind(&cur)
        .fetch_optional(db)
        .await?;
        match row {
            Some((Some(parent), Some(_owner))) => cur = parent,
            _ => break,
        }
    }
    Ok(cur)
}

/// True when this session has sub-agents — i.e. more than one agent could be
/// writing. A plain chat skips the coordination machinery entirely.
async fn is_shared_session(db: &SqlitePool, session: &str) -> AppResult<bool> {
    let n: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM chats WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL",
    )
    .bind(session)
    .fetch_one(db)
    .await
    .unwrap_or(0);
    Ok(n > 0)
}

/// Display name for an agent: a one-off agent's own name, else its zone's name,
/// falling back to the chat's title.
async fn owner_name(db: &SqlitePool, chat_id: &str, zone_id: Option<&str>) -> String {
    if let Ok(Some(Some(name))) =
        sqlx::query_scalar::<_, Option<String>>("SELECT json_extract(agent_spec, '$.name') FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await
    {
        return name;
    }
    if let Some(z) = zone_id {
        if let Ok(Some(name)) = sqlx::query_scalar::<_, String>("SELECT name FROM zones WHERE id = ?1")
            .bind(z)
            .fetch_optional(db)
            .await
        {
            return name;
        }
    }
    sqlx::query_scalar::<_, String>("SELECT title FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "an agent".into())
}

/// Every agent in the session: the root chat plus its sub-agents.
async fn agents(db: &SqlitePool, session: &str) -> AppResult<Vec<Value>> {
    let rows: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT c.id, COALESCE(json_extract(c.agent_spec, '$.name'), z.name),
                CASE WHEN c.parent_chat_id IS NULL THEN 0 ELSE 1 END AS is_sub
           FROM chats c LEFT JOIN zones z ON z.id = c.zone_id
          WHERE c.id = ?1
             OR (c.parent_chat_id = ?1 AND c.initiated_by_zone_id IS NOT NULL)
          ORDER BY is_sub ASC, c.created_at ASC",
    )
    .bind(session)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, is_sub)| {
            json!({
                "agent": name.unwrap_or_else(|| "Quick chat".into()),
                "role": if is_sub == 0 { "lead" } else { "sub-agent" },
                "subchat_id": id,
            })
        })
        .collect())
}

/// Append to the session board.
async fn post(
    db: &SqlitePool,
    session: &str,
    chat_id: &str,
    author: &str,
    kind: &str,
    text: &str,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO work_notes (id, session_id, author_chat_id, author_name, kind, text, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )
    .bind(new_id())
    .bind(session)
    .bind(chat_id)
    .bind(author)
    .bind(kind)
    .bind(text)
    .bind(now_ts())
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn team() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Coder', 'm', 0, 0)").execute(&db).await.unwrap();
        for (id, parent, by) in [("lead", None, None), ("sub-a", Some("lead"), Some("z")), ("sub-b", Some("lead"), Some("z"))] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at, parent_chat_id, initiated_by_zone_id) VALUES (?1, ?1, 0, 0, ?2, ?3)")
                .bind(id).bind(parent).bind(by).execute(&db).await.unwrap();
        }
        db
    }

    /// The retired claim tools answer "not needed" rather than "unknown tool",
    /// and are no longer offered.
    #[test]
    fn old_claim_names_are_answered_and_not_offered() {
        let v: Value = serde_json::from_str(&retired_claim()).unwrap();
        assert_eq!(v["ok"], true);
        assert!(v["note"].as_str().unwrap().contains("no claim needed"));
        let names: Vec<String> = definitions().into_iter().map(|t| t.function.name).collect();
        assert_eq!(names, vec!["team_status", "post_note"]);
    }

    /// A conflict names whose change it was, goes on the board, reaches the
    /// lead's next collect once, and the second one on a file says stop.
    #[tokio::test]
    async fn a_conflict_is_posted_reported_once_and_struck_out_at_two() {
        let db = team().await;
        let refusal = json!({ "error": "refused.", "error_kind": "conflict", "path": "/p/f.ts", "changed_by_chat": "sub-b" }).to_string();

        let v: Value = serde_json::from_str(&after_edit(&db, "sub-a", None, None, refusal.clone()).await).unwrap();
        assert_eq!(v["changed_by"], "sub-b");
        assert!(v.get("changed_by_chat").is_none());
        assert!(!v["error"].as_str().unwrap().contains("stop editing"), "{v}");

        let got = new_conflicts(&db, "lead").await;
        assert_eq!(got.len(), 1);
        assert!(got[0]["text"].as_str().unwrap().starts_with("/p/f.ts:"), "{got:?}");
        assert!(new_conflicts(&db, "lead").await.is_empty(), "reported once");

        let v: Value = serde_json::from_str(&after_edit(&db, "sub-a", None, None, refusal).await).unwrap();
        assert!(v["error"].as_str().unwrap().contains("stop editing this file"), "{v}");

        // A plain result is untouched, and a rebase over another agent is a note but no conflict.
        assert_eq!(after_edit(&db, "sub-a", None, None, "{\"ok\":true}".into()).await, "{\"ok\":true}");
        let rebased = json!({ "ok": true, "rebased": true, "path": "/p/g.ts", "changed_by_chat": "sub-b" }).to_string();
        after_edit(&db, "sub-a", None, None, rebased).await;
        let board = status_value(&db, "sub-b").await.unwrap();
        assert!(board["board"].as_array().unwrap().iter().any(|n| n["kind"] == "rebased"), "{board}");
        assert_eq!(new_conflicts(&db, "lead").await.len(), 1, "only the second conflict is new");
    }

    /// The refusal's text names the file as the agents write it; `path` stays absolute.
    #[tokio::test]
    async fn a_conflict_names_the_file_relative_to_the_project() {
        let db = team().await;
        let refusal = json!({ "error": "/p/src/f.ts changed since you read it, and both edits touch line 3",
            "error_kind": "conflict", "path": "/p/src/f.ts", "changed_by_chat": "sub-b" }).to_string();
        let v: Value = serde_json::from_str(&after_edit(&db, "sub-a", None, Some("/p"), refusal).await).unwrap();
        assert!(v["error"].as_str().unwrap().starts_with("src/f.ts changed since"), "{v}");
        assert_eq!(v["path"], "/p/src/f.ts");
    }
}
