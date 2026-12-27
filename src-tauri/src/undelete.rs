//! Undo for a deleted chat, or for a deleted project, with its chats or without. It is hidden at once (`deleting_at`), as a chat under
//! a lock nobody can open, and really deleted when the time is over, at quitting, or at the next start after a crash.

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, State};

/// The longest Undo can be offered.
const MOST: u32 = 300;

/// Undo and the real delete never cross: what was brought back stays, and what is being deleted can't come back half.
static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How long Undo is offered; None: the caller didn't ask for it, and it is deleted at once.
pub fn asked(seconds: Option<u32>) -> Option<u32> {
    seconds.filter(|s| *s > 0).map(|s| s.min(MOST))
}

/// The mark of a new deletion: its own even for two in one millisecond, since the rows of one deletion are found by it.
async fn new_mark(tx: &mut sqlx::SqliteConnection) -> AppResult<i64> {
    Ok(sqlx::query_scalar("SELECT MAX(?1, COALESCE((SELECT MAX(deleting_at) FROM chats), 0) + 1, COALESCE((SELECT MAX(deleting_at) FROM projects), 0) + 1)")
        .bind(crate::commands::now_ts()).fetch_one(tx).await?)
}

/// Marks `table`'s row and what is deleted with it (`sets`: also the study sets chat `id` made). The mark, and the chats now hidden.
async fn mark(db: &SqlitePool, table: &str, id: &str, sets: bool) -> AppResult<(i64, Vec<String>)> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let at = new_mark(&mut tx).await?;
    let top = if table == "projects" { "project_id" } else { "id" };
    if table == "projects" {
        let done = sqlx::query("UPDATE projects SET deleting_at = ?2 WHERE id = ?1 AND deleting_at IS NULL").bind(id).bind(at).execute(&mut *tx).await?;
        if done.rows_affected() == 0 {
            return Err(AppError::NotFound(format!("project {id}")));
        }
    }
    // A competition's candidates go with their chat (`compete::run::delete_chats_of`).
    let gone: Vec<String> = sqlx::query_scalar(&format!(
        "UPDATE chats SET deleting_at = ?2, deleting_sets = (?3 AND id = ?1) WHERE deleting_at IS NULL AND ({top} = ?1
            OR (work_dir IS NOT NULL AND initiated_by_zone_id IS NOT NULL AND parent_chat_id IN (SELECT id FROM chats WHERE {top} = ?1 AND deleting_at IS NULL)))
         RETURNING id"
    ))
    .bind(id).bind(at).bind(sets).fetch_all(&mut *tx).await?;
    if table == "chats" && !gone.iter().any(|c| c == id) {
        return Err(AppError::NotFound(format!("chat {id}")));
    }
    tx.commit().await?;
    Ok((at, gone))
}

/// Marks a project alone. What is in it and stays leaves it at once, as if it were gone, and is noted for Undo.
async fn mark_alone(db: &SqlitePool, id: &str) -> AppResult<i64> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let at = new_mark(&mut tx).await?;
    let done = sqlx::query(
        "UPDATE projects SET deleting_at = ?2, deleting_links = json_object(
            'chats', (SELECT json_group_array(id) FROM chats WHERE project_id = ?1),
            'shown', (SELECT json_group_array(id) FROM chats WHERE project_id = ?1 AND archived_at IS NULL),
            'boards', (SELECT json_group_array(id) FROM boards WHERE project_id = ?1),
            'triggers', (SELECT json_group_array(id) FROM triggers WHERE project_id = ?1)) WHERE id = ?1 AND deleting_at IS NULL",
    )
    .bind(id).bind(at).execute(&mut *tx).await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("project {id}")));
    }
    crate::commands::projects::let_go(&mut tx, id).await?;
    for table in ["chats", "boards"] {
        sqlx::query(&format!("UPDATE {table} SET project_id = NULL WHERE project_id = ?1")).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(at)
}

/// Undo of [`mark_alone`], for what was not put in another project meanwhile.
async fn link_again(tx: &mut sqlx::SqliteConnection, at: i64) -> AppResult<()> {
    let noted = |what: &str| format!("SELECT j.value FROM projects p, json_each(p.deleting_links, '$.{what}') j WHERE p.deleting_at = ?1");
    let project = "(SELECT id FROM projects WHERE deleting_at = ?1)";
    // The chats of an archived project were put away as it went (`let_go`).
    sqlx::query(&format!("UPDATE chats SET archived_at = NULL, edited_at = ?2 WHERE project_id IS NULL AND archived_at = (SELECT archived_at FROM projects WHERE deleting_at = ?1) AND id IN ({})", noted("shown")))
        .bind(at).bind(crate::commands::now_ts()).execute(&mut *tx).await?;
    for table in ["chats", "boards", "triggers"] {
        sqlx::query(&format!("UPDATE {table} SET project_id = {project} WHERE project_id IS NULL AND id IN ({})", noted(table))).bind(at).execute(&mut *tx).await?;
    }
    Ok(())
}

/// Hides a project whose chats stay, and deletes it in `seconds` unless brought back.
pub async fn hide_project_alone(app: &AppHandle, state: &AppState, id: &str, seconds: u32) -> AppResult<()> {
    let at = mark_alone(&state.db, id).await?;
    let _ = app.emit("chats-changed", serde_json::json!({}));
    finish_later(app, at, seconds);
    Ok(())
}

/// Hides a chat, or (`table` "projects") a project and its chats, and deletes them in `seconds` unless brought back.
/// Whether the caller may delete it was asked before.
pub async fn hide(app: &AppHandle, state: &AppState, table: &str, id: &str, sets: bool, seconds: u32) -> AppResult<()> {
    let (at, chats) = mark(&state.db, table, id, sets).await?;
    for chat in &chats {
        crate::commands::messages::cancel_chat(app, &state.active_streams, &state.tool_approvals, chat).await;
        crate::chat_lock::close_everywhere(chat);
        crate::commands::mirror::unmirror_chat_best_effort(&state.db, chat).await;
    }
    crate::remote::share::chat_deleted(); // a guest reading it is out now
    // Every window keeps what was typed there and not sent until the time is over.
    let _ = app.emit("chats-changed", serde_json::json!({ "deleted": chats, "undoSeconds": seconds }));
    finish_later(app, at, seconds);
    Ok(())
}

fn finish_later(app: &AppHandle, at: i64, seconds: u32) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(seconds.into())).await;
        finish(&app, Some(at)).await;
    });
}

/// [`finish`] at quitting, which can't take long: what is left after a few seconds stays hidden, and the next start deletes it.
pub async fn finish_quitting(app: &AppHandle) {
    finish_by(app, None, Some(std::time::Instant::now() + std::time::Duration::from_secs(3))).await
}

/// Really deletes what is hidden: one deletion's, or (None) all of it.
pub async fn finish(app: &AppHandle, at: Option<i64>) {
    finish_by(app, at, None).await
}

async fn finish_by(app: &AppHandle, at: Option<i64>, end: Option<std::time::Instant>) {
    let _one = ONE.lock().await;
    let state = app.state::<AppState>();
    let hidden = |what: &str| format!("SELECT {what} WHERE deleting_at IS NOT NULL AND (?1 IS NULL OR deleting_at = ?1)");
    let chats: Vec<(String, bool)> = sqlx::query_as(&hidden("id, deleting_sets FROM chats")).bind(at).fetch_all(&state.db).await.unwrap_or_default();
    let projects: Vec<String> = sqlx::query_scalar(&hidden("id FROM projects")).bind(at).fetch_all(&state.db).await.unwrap_or_default();
    for (id, sets) in &chats {
        if end.is_some_and(|end| std::time::Instant::now() > end) {
            return;
        }
        match crate::commands::chats::delete_now(app, &state, id, *sets).await {
            // A competition's candidate went with its chat a moment ago.
            Ok(()) | Err(AppError::NotFound(_)) => {}
            Err(e) => tracing::warn!("a deleted chat stays hidden until the next start: {e}"),
        }
    }
    for id in &projects {
        if let Err(e) = crate::commands::projects::remove_row(&state.db, id).await {
            tracing::warn!("a deleted project stays hidden until the next start: {e}");
        }
    }
    if !projects.is_empty() {
        crate::knowledge::watcher::resync().await;
    }
}

/// Brings back all that was deleted together with `table`'s row `id`: its chats.
async fn unmark(db: &SqlitePool, table: &str, id: &str) -> AppResult<Vec<String>> {
    let _one = ONE.lock().await;
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let at: Option<Option<i64>> = sqlx::query_scalar(&format!("SELECT deleting_at FROM {table} WHERE id = ?1")).bind(id).fetch_optional(&mut *tx).await?;
    // There and not deleted: brought back already, by the same request sent again.
    if at == Some(None) {
        return Ok(vec![]);
    }
    let Some(at) = at.flatten() else { return Err(AppError::NotFound(format!("a deleted {} {id}: the time for Undo is over", table.trim_end_matches('s')))) };
    let chats: Vec<String> = sqlx::query_scalar("UPDATE chats SET deleting_at = NULL, deleting_sets = 0 WHERE deleting_at = ?1 RETURNING id").bind(at).fetch_all(&mut *tx).await?;
    link_again(&mut tx, at).await?;
    sqlx::query("UPDATE projects SET deleting_at = NULL, deleting_links = NULL WHERE deleting_at = ?1").bind(at).execute(&mut *tx).await?;
    for chat in &chats {
        crate::sync::unlocked(&mut tx, chat).await?; // what a sync passed over meanwhile
    }
    tx.commit().await?;
    Ok(chats)
}

async fn bring_back(app: &AppHandle, db: &SqlitePool, table: &str, id: &str) -> AppResult<()> {
    let chats = unmark(db, table, id).await?;
    crate::chat_lock::changed();
    for chat in &chats {
        crate::commands::mirror::mirror_chat_best_effort(db, chat).await;
    }
    let _ = app.emit("chats-changed", serde_json::json!({}));
    Ok(())
}

/// In a list of chats, what hangs under a hidden one stands on its own, as it will once that is really deleted, and shows
/// the lock it is under through it.
pub async fn cut_loose(db: &SqlitePool, rows: &mut [crate::db::models::Chat]) -> AppResult<()> {
    let hidden: std::collections::HashMap<String, Option<String>> =
        sqlx::query_as::<_, (String, Option<String>)>("SELECT id, lock_kind FROM chats WHERE deleting_at IS NOT NULL").fetch_all(db).await?.into_iter().collect();
    for c in rows.iter_mut().filter(|_| !hidden.is_empty()) {
        if let Some(kind) = c.parent_chat_id.as_ref().and_then(|p| hidden.get(p)) {
            c.parent_chat_id = None;
            if c.lock_kind.is_none() {
                c.lock_kind = match kind {
                    Some(k) => Some(k.clone()),
                    None => crate::chat_lock::own_root(db, &c.id).await?.map(|_| crate::chat_lock::KIND_APP.into()),
                };
            }
        }
    }
    Ok(())
}

/// Undo of `delete_chat` with `undo_seconds`.
#[tauri::command(root = "crate")]
pub async fn restore_chat(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<()> {
    bring_back(&app, &state.db, "chats", &id).await
}

/// Undo of `delete_project` with `undo_seconds`.
#[tauri::command(root = "crate")]
pub async fn restore_project(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<()> {
    bring_back(&app, &state.db, "projects", &id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat_lock;

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'P', 0, 0)").execute(&db).await.unwrap();
        for (id, project, parent, lock) in [("a", None, None, None), ("b", Some("p"), None, None), ("c", Some("p"), None, None), ("l", None, None, Some("app")), ("l-branch", None, Some("l"), None)] {
            sqlx::query("INSERT INTO chats (id, title, project_id, parent_chat_id, lock_kind, created_at, updated_at) VALUES (?1, ?1, ?2, ?3, ?4, 0, 0)")
                .bind(id).bind(project).bind(parent).bind(lock).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m-' || ?1, ?1, 'user', '[{\"type\":\"text\",\"text\":\"plums\"}]', 0)")
                .bind(id).execute(&db).await.unwrap();
        }
        db
    }

    async fn found(db: &SqlitePool) -> Vec<String> {
        let mut v: Vec<String> = crate::search::search_messages(db, "plums").await.unwrap().into_iter().map(|h| h.chat_id).collect();
        v.sort();
        v
    }

    /// Its own deletion ends it, with what the user said becomes of its study sets, and it can still come back.
    #[tokio::test]
    async fn a_project_deleted_at_once_leaves_a_chat_deleted_before_it_to_its_own_undo() {
        let db = db().await;
        mark(&db, "chats", "b", true).await.unwrap();
        assert_eq!(crate::commands::chats::delete_rows(&db, "project_id", "p").await.unwrap(), ["c"]);
        crate::commands::projects::remove_row(&db, "p").await.unwrap();
        assert_eq!(unmark(&db, "chats", "b").await.unwrap(), ["b"]);
    }

    /// Undo sent twice (a lost answer, a script that retries) says yes twice; an id that isn't there still says so.
    #[tokio::test]
    async fn undo_a_second_time_is_not_an_error() {
        let db = db().await;
        mark(&db, "chats", "a", false).await.unwrap();
        assert_eq!(unmark(&db, "chats", "a").await.unwrap(), ["a"]);
        assert!(unmark(&db, "chats", "a").await.unwrap().is_empty());
        assert!(unmark(&db, "projects", "p").await.unwrap().is_empty());
        assert!(unmark(&db, "chats", "nope").await.is_err());
    }

    async fn sent(db: &SqlitePool, since: i64) -> Vec<String> {
        crate::sync::changes(db, since, None, i64::MAX).await.unwrap().changes.into_iter().filter(|c| c.tbl == "messages").map(|c| c.id).collect()
    }

    #[tokio::test]
    async fn a_hidden_chat_is_gone_for_everyone_and_comes_back_whole() {
        let db = db().await;
        assert_eq!(found(&db).await, ["a", "b", "c"]);
        let (_, chats) = mark(&db, "chats", "a", false).await.unwrap();
        assert_eq!(chats, ["a"]);
        assert_eq!(found(&db).await, ["b", "c"]);
        assert!(!sent(&db, 0).await.contains(&"m-a".into()), "sync doesn't send it");
        for r in [chat_lock::ensure_open(&db, "a").await, chat_lock::ensure_reachable(&db, Some("b"), "a").await, chat_lock::ensure_may_delete(&db, "a", None).await] {
            assert!(matches!(r, Err(AppError::NotFound(_))), "{r:?}");
        }
        assert!(matches!(mark(&db, "chats", "a", false).await, Err(AppError::NotFound(_))), "deleted twice");
        let head: i64 = sqlx::query_scalar("SELECT MAX(seq) FROM sync_log").fetch_one(&db).await.unwrap();
        assert_eq!(unmark(&db, "chats", "a").await.unwrap(), ["a"]);
        assert_eq!(found(&db).await, ["a", "b", "c"]);
        assert_eq!(sent(&db, head).await, ["m-a"], "and what a sync passed over goes out after all");
        assert!(unmark(&db, "chats", "a").await.unwrap().is_empty(), "nothing left to bring back");
    }

    #[tokio::test]
    async fn a_project_comes_back_with_the_chats_that_went_with_it_and_no_others() {
        let db = db().await;
        mark(&db, "chats", "b", false).await.unwrap();
        let (_, chats) = mark(&db, "projects", "p", false).await.unwrap();
        assert_eq!(chats, ["c"], "b went before, on its own");
        assert_eq!(unmark(&db, "projects", "p").await.unwrap(), ["c"]);
        assert_eq!(found(&db).await, ["a", "c"]);
        assert_eq!(unmark(&db, "chats", "b").await.unwrap(), ["b"]);
    }

    /// Without its chats: they are out of it at once, and Undo puts all of it back but what was filed elsewhere meanwhile.
    #[tokio::test]
    async fn a_project_deleted_alone_comes_back_with_its_words_and_its_chats_in_it() {
        let db = db().await;
        for q in [
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('q', 'Q', 0, 0)",
            "INSERT INTO chats (id, title, project_id, archived_at, created_at, updated_at) VALUES ('put-away', 't', 'p', 7, 0, 0)",
            "UPDATE projects SET context_snippet = 'Be brief', approvals = '{}', kb_embedding_model = 'e', archived_at = 5 WHERE id = 'p'",
            "INSERT INTO kb_documents (id, project_id, path, title, hash, status, indexed_at) VALUES ('d', 'p', 'a.md', 'a', 'h', 'indexed', 0)",
            "INSERT INTO boards (id, project_id, title, created_at, updated_at) VALUES ('bo', 'p', 'B', 0, 0)",
            "INSERT INTO triggers (id, name, kind, project_id, prompt, config, created_at, updated_at) VALUES ('tr', 'T', 'schedule', 'p', '', '{}', 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let links = || async {
            let q = "SELECT id || ':' || COALESCE(project_id, '-') || ':' || COALESCE(archived_at, '-') FROM chats WHERE id IN ('b', 'c', 'put-away')
                UNION ALL SELECT id || ':' || COALESCE(project_id, '-') FROM boards UNION ALL SELECT id || ':' || COALESCE(project_id, '-') FROM triggers ORDER BY 1";
            sqlx::query_scalar::<_, String>(q).fetch_all(&db).await.unwrap()
        };
        let before = links().await;
        let row = || async { sqlx::query_as::<_, (String, String, String, Option<i64>)>("SELECT context_snippet, approvals, kb_embedding_model, archived_at FROM projects WHERE id = 'p'").fetch_one(&db).await.unwrap() };
        let words = row().await;

        mark_alone(&db, "p").await.unwrap();
        assert_eq!(links().await, ["b:-:5", "bo:-", "c:-:5", "put-away:-:7", "tr:-"], "as if it were gone: an archived one's chats stay out of the lists");
        assert!(matches!(mark_alone(&db, "p").await, Err(AppError::NotFound(_))), "deleted twice");
        assert!(unmark(&db, "projects", "p").await.unwrap().is_empty(), "no chat was hidden");
        assert_eq!((links().await, row().await), (before, words.clone()));
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM kb_documents").fetch_one(&db).await.unwrap(), 1);

        mark_alone(&db, "p").await.unwrap();
        sqlx::query("UPDATE chats SET project_id = 'q' WHERE id = 'b'").execute(&db).await.unwrap();
        unmark(&db, "projects", "p").await.unwrap();
        assert!(links().await.contains(&"b:q:5".to_string()), "{:?}", links().await);

        mark_alone(&db, "p").await.unwrap();
        crate::commands::projects::remove_row(&db, "p").await.unwrap();
        assert!(links().await.contains(&"c:-:5".to_string()), "really deleted, the chats stay");
    }

    #[tokio::test]
    async fn a_locked_chat_stays_locked_and_so_does_what_hangs_under_it() {
        let db = db().await;
        chat_lock::tests_support::open_session("l");
        assert!(chat_lock::ensure_open(&db, "l").await.is_ok());
        mark(&db, "chats", "l", false).await.unwrap();
        chat_lock::close_everywhere("l");
        assert!(chat_lock::ensure_open(&db, "l").await.is_err());
        assert_eq!(chat_lock::lock_root(&db, "l-branch").await.unwrap().as_deref(), Some("l"));
        assert_eq!(chat_lock::own_root(&db, "l").await.unwrap().as_deref(), Some("l"), "what the real delete hands down");
        unmark(&db, "chats", "l").await.unwrap();
        assert!(matches!(chat_lock::ensure_open(&db, "l").await, Err(AppError::Invalid(_))), "its password is asked for again");
    }

    /// What was said about a locked chat's study sets is still known when the time for Undo is over, and not after an Undo.
    #[tokio::test]
    async fn the_answer_about_study_sets_waits_with_the_chat() {
        let db = db().await;
        let set = crate::study::create_cheatsheet(&db, "p", Some("l"), "S", "words").await.unwrap().set.id;
        let with = |db: SqlitePool| async move { sqlx::query_scalar::<_, bool>("SELECT deleting_sets FROM chats WHERE id = 'l'").fetch_one(&db).await.unwrap() };
        mark(&db, "chats", "l", true).await.unwrap();
        assert!(with(db.clone()).await);
        assert_eq!(crate::study::sets_to_delete(&db, "l", Some("delete"), None).await.unwrap(), [set]);
        unmark(&db, "chats", "l").await.unwrap();
        assert!(!with(db.clone()).await);
    }

    /// The goal an open chat leads keeps its words while that chat can still come back, as it does once it is gone.
    #[tokio::test]
    async fn a_deleted_chats_goal_does_not_turn_locked() {
        let db = db().await;
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_chat_id, created_at, updated_at) VALUES ('g', 'Shed', '', '', '', '', 'a', 0, 0)").execute(&db).await.unwrap();
        mark(&db, "chats", "a", false).await.unwrap();
        let g = crate::goals::get(&db, "g").await.unwrap();
        assert!(!chat_lock::results::goal_shut(&db, &g).await && !chat_lock::results::under_lock(&db, Some("a")).await);
        // A locked one is refused before it is hidden, not when nobody is there to be told.
        sqlx::query("UPDATE goals SET lead_chat_id = 'l'").execute(&db).await.unwrap();
        assert!(chat_lock::results::ensure_leads_no_goal(&db, "l").await.is_err());
        assert!(chat_lock::results::ensure_leads_no_goal(&db, "a").await.is_ok());
    }
}
