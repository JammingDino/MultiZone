//! Boards (Workings phase 1, docs/WORKINGS.md): a drawing canvas that opens as
//! a tab (`board:<id>`). The strokes are one JSON array, saved whole.

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, State};

/// shortcut: a board's strokes are rewritten whole on every save; past ~5 MB
/// that gets slow, so split strokes into rows of their own when boards grow.
const MAX_STROKES_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub id: String,
    pub title: String,
    pub project_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Left out of lists: only `get` and writes carry them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strokes: Option<Value>,
}

type Row = (String, String, Option<String>, i64, i64, String);

fn board(r: Row, with_strokes: bool) -> Board {
    let (id, title, project_id, created_at, updated_at, strokes) = r;
    Board {
        id,
        title,
        project_id,
        created_at,
        updated_at,
        strokes: with_strokes.then(|| serde_json::from_str(&strokes).unwrap_or_else(|_| json!([]))),
    }
}

const COLS: &str = "id, title, project_id, created_at, updated_at, strokes";

pub async fn list(db: &SqlitePool, project_id: Option<&str>) -> AppResult<Vec<Board>> {
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM boards WHERE ?1 IS NULL OR project_id = ?1 ORDER BY updated_at DESC"
    ))
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| board(r, false)).collect())
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Board> {
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM boards WHERE id = ?"))
        .bind(id)
        .fetch_optional(db)
        .await?;
    row.map(|r| board(r, true)).ok_or_else(|| AppError::NotFound(format!("board {id}")))
}

fn clean_title(title: &str) -> AppResult<String> {
    let t = title.trim();
    if t.is_empty() {
        return Err(AppError::Invalid("a board needs a title".into()));
    }
    Ok(t.chars().take(200).collect())
}

/// Strokes must be an array; the canvas skips any element it cannot draw.
fn strokes_text(strokes: &Value) -> AppResult<String> {
    if !strokes.is_array() {
        return Err(AppError::Invalid("strokes must be an array of {c, w, p}".into()));
    }
    let text = strokes.to_string();
    if text.len() > MAX_STROKES_BYTES {
        return Err(AppError::Invalid(format!("strokes are {} bytes; a board holds at most {MAX_STROKES_BYTES}", text.len())));
    }
    Ok(text)
}

pub async fn create(db: &SqlitePool, title: &str, project_id: Option<&str>, strokes: Option<&Value>) -> AppResult<Board> {
    let title = clean_title(title)?;
    let strokes = strokes.map(strokes_text).transpose()?.unwrap_or_else(|| "[]".into());
    let id = super::new_id();
    let now = super::now_ts();
    sqlx::query("INSERT INTO boards (id, title, project_id, strokes, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&title)
        .bind(project_id.filter(|p| !p.is_empty()))
        .bind(&strokes)
        .bind(now)
        .bind(now)
        .execute(db)
        .await?;
    get(db, &id).await
}

pub async fn update(db: &SqlitePool, id: &str, title: Option<&str>, strokes: Option<&Value>) -> AppResult<Board> {
    let title = title.map(clean_title).transpose()?;
    let strokes = strokes.map(strokes_text).transpose()?;
    let done = sqlx::query(
        "UPDATE boards SET title = COALESCE(?, title), strokes = COALESCE(?, strokes), updated_at = ? WHERE id = ?",
    )
    .bind(title)
    .bind(strokes)
    .bind(super::now_ts())
    .bind(id)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("board {id}")));
    }
    get(db, id).await
}

pub async fn delete(db: &SqlitePool, id: &str) -> AppResult<()> {
    let done = sqlx::query("DELETE FROM boards WHERE id = ?").bind(id).execute(db).await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("board {id}")));
    }
    Ok(())
}

/// Tell every window and paired device; `source` says which window saved it, so
/// that one does not reload the strokes it just drew.
pub fn announce(app: &AppHandle, id: &str, deleted: bool, source: Option<&str>) {
    let _ = app.emit("boards-changed", json!({ "id": id, "deleted": deleted, "source": source }));
}

#[tauri::command]
pub async fn list_boards(state: State<'_, AppState>, project_id: Option<String>) -> AppResult<Vec<Board>> {
    list(&state.db, project_id.as_deref()).await
}

#[tauri::command]
pub async fn get_board(state: State<'_, AppState>, board_id: String) -> AppResult<Board> {
    get(&state.db, &board_id).await
}

#[tauri::command]
pub async fn create_board(
    app: AppHandle,
    state: State<'_, AppState>,
    title: String,
    project_id: Option<String>,
) -> AppResult<Board> {
    let b = create(&state.db, &title, project_id.as_deref(), None).await?;
    announce(&app, &b.id, false, None);
    Ok(b)
}

#[tauri::command]
pub async fn update_board(
    app: AppHandle,
    state: State<'_, AppState>,
    board_id: String,
    title: Option<String>,
    strokes: Option<Value>,
    source: Option<String>,
) -> AppResult<Board> {
    let b = update(&state.db, &board_id, title.as_deref(), strokes.as_ref()).await?;
    announce(&app, &b.id, false, source.as_deref());
    Ok(b)
}

#[tauri::command]
pub async fn delete_board(app: AppHandle, state: State<'_, AppState>, board_id: String) -> AppResult<()> {
    delete(&state.db, &board_id).await?;
    announce(&app, &board_id, true, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_board_is_made_renamed_drawn_on_listed_and_deleted() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = create(&pool, "  Beam  ", None, None).await.unwrap();
        assert_eq!(b.title, "Beam");
        assert_eq!(b.strokes, Some(json!([])));
        let line = json!([{ "c": "#000", "w": 2, "p": [0, 0, 0.5, 10, 10, 0.5] }]);
        let b = update(&pool, &b.id, Some("Beam AB"), Some(&line)).await.unwrap();
        assert_eq!((b.title.as_str(), b.strokes), ("Beam AB", Some(line)));
        let all = list(&pool, None).await.unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].strokes.is_none(), "a list leaves the strokes out");
        assert!(list(&pool, Some("nope")).await.unwrap().is_empty());
        assert!(matches!(update(&pool, &b.id, Some(" "), None).await, Err(AppError::Invalid(_))));
        assert!(matches!(update(&pool, &b.id, None, Some(&json!({}))).await, Err(AppError::Invalid(_))));
        delete(&pool, &b.id).await.unwrap();
        assert!(matches!(get(&pool, &b.id).await, Err(AppError::NotFound(_))));
        assert!(matches!(delete(&pool, &b.id).await, Err(AppError::NotFound(_))));
    }
}
