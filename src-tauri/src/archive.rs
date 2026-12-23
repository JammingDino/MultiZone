//! Archive (0.23.13): a chat or project out of the lists, keeping everything. A project's chats go with it by
//! their link to it, never by a mark of their own, so bringing it back restores exactly what was there.

use crate::commands::now_ts;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, State};

/// Heads a query: `gone` holds every chat that is out of the lists, by itself, by its project or by the chat it hangs under.
pub const GONE: &str = "WITH RECURSIVE gone(id) AS (
    SELECT id FROM chats WHERE archived_at IS NOT NULL OR project_id IN (SELECT id FROM projects WHERE archived_at IS NOT NULL)
    UNION SELECT c.id FROM chats c JOIN gone g ON c.parent_chat_id = g.id) ";

/// A chat and the chats it hangs under.
const UP: &str = "WITH RECURSIVE up(id) AS (SELECT ?1 UNION SELECT c.parent_chat_id FROM chats c JOIN up ON c.id = up.id WHERE c.parent_chat_id IS NOT NULL) ";

pub async fn set_chat(db: &SqlitePool, id: &str, archived: bool) -> AppResult<()> {
    let done = sqlx::query("UPDATE chats SET archived_at = CASE WHEN ?2 THEN COALESCE(archived_at, ?3) END, edited_at = ?3 WHERE id = ?1")
        .bind(id).bind(archived).bind(now_ts()).execute(db).await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("chat {id}")));
    }
    Ok(())
}

pub async fn set_project(db: &SqlitePool, id: &str, archived: bool) -> AppResult<()> {
    sqlx::query("UPDATE projects SET archived_at = CASE WHEN ?2 THEN COALESCE(archived_at, ?3) END WHERE id = ?1")
        .bind(id).bind(archived).bind(now_ts()).execute(db).await?;
    Ok(())
}

/// A message was posted in `chat_id`: it, and what it hangs under, come back. A person's own message brings its
/// project back too; an automation's, schedule's or goal's leaves an archived project archived. Whether anything changed.
pub async fn posted(db: &SqlitePool, chat_id: &str, by_a_person: bool) -> AppResult<bool> {
    posted_at(&mut *db.acquire().await?, chat_id, by_a_person, i64::MAX).await
}

/// `posted`, of a message written at `at` on another device: what was archived after that stays so.
pub async fn posted_at(c: &mut sqlx::SqliteConnection, chat_id: &str, by_a_person: bool, at: i64) -> AppResult<bool> {
    let chats = sqlx::query(&format!("{UP}UPDATE chats SET archived_at = NULL, edited_at = ?2 WHERE archived_at < ?3 AND id IN up"))
        .bind(chat_id).bind(now_ts()).bind(at).execute(&mut *c).await?.rows_affected();
    let mut projects = 0;
    if by_a_person {
        projects = sqlx::query(&format!("{UP}UPDATE projects SET archived_at = NULL WHERE archived_at < ?2 AND id IN (SELECT project_id FROM chats WHERE id IN up)"))
            .bind(chat_id).bind(at).execute(&mut *c).await?.rows_affected();
    }
    Ok(chats + projects > 0)
}

/// Before `chat_id` is deleted: the chats under it that were out of the lists only through it stay out.
pub async fn hand_down(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    sqlx::query(&format!("{GONE}UPDATE chats SET archived_at = ?2, edited_at = ?2 WHERE parent_chat_id = ?1 AND archived_at IS NULL AND ?1 IN (SELECT id FROM gone)"))
        .bind(chat_id).bind(now_ts()).execute(db).await?;
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn set_chat_archived(app: AppHandle, state: State<'_, AppState>, chat_id: String, archived: bool) -> AppResult<()> {
    set_chat(&state.db, &chat_id, archived).await?;
    crate::grid::poke(&app); // its project's frames follow it
    let _ = app.emit("chats-changed", serde_json::json!({}));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'P', 0, 0)").execute(&db).await.unwrap();
        for (id, project, parent) in [("a", None, None), ("b", Some("p"), None), ("branch", None, Some("b")), ("c", Some("p"), None)] {
            sqlx::query("INSERT INTO chats (id, title, project_id, parent_chat_id, created_at, updated_at) VALUES (?1, ?1, ?2, ?3, 0, 0)")
                .bind(id).bind(project).bind(parent).execute(&db).await.unwrap();
        }
        db
    }

    async fn gone(db: &SqlitePool) -> Vec<String> {
        sqlx::query_scalar(&format!("{GONE}SELECT id FROM gone ORDER BY id")).fetch_all(db).await.unwrap()
    }

    /// A project takes its chats and their branches with it without marking them, and gives back exactly what was there.
    #[tokio::test]
    async fn a_project_takes_its_chats_and_gives_them_back() {
        let db = db().await;
        set_chat(&db, "c", true).await.unwrap();
        set_project(&db, "p", true).await.unwrap();
        assert_eq!(gone(&db).await, ["b", "branch", "c"]);
        set_project(&db, "p", false).await.unwrap();
        assert_eq!(gone(&db).await, ["c"], "the one archived on its own stays so");
    }

    #[tokio::test]
    async fn a_posted_message_brings_back_and_only_a_persons_brings_the_project() {
        let db = db().await;
        set_chat(&db, "b", true).await.unwrap();
        set_project(&db, "p", true).await.unwrap();
        // An automation: the chat's own mark goes, the project stays archived.
        assert!(posted(&db, "branch", false).await.unwrap());
        assert_eq!(gone(&db).await, ["b", "branch", "c"]);
        assert!(posted(&db, "branch", true).await.unwrap());
        assert!(gone(&db).await.is_empty());
        assert!(!posted(&db, "a", true).await.unwrap(), "nothing to bring back");
        assert!(set_chat(&db, "none", true).await.is_err());
    }

    #[tokio::test]
    async fn what_hung_under_a_deleted_archived_chat_stays_out_of_the_lists() {
        let db = db().await;
        hand_down(&db, "b").await.unwrap();
        assert!(gone(&db).await.is_empty(), "not archived: nothing to hand down");
        set_chat(&db, "b", true).await.unwrap();
        hand_down(&db, "b").await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'b'").execute(&db).await.unwrap();
        assert_eq!(gone(&db).await, ["branch"]);
        set_chat(&db, "branch", false).await.unwrap();
        assert!(gone(&db).await.is_empty(), "and can be brought back");
    }
}
