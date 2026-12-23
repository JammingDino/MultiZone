//! Saved parameterised runs (0.15.4) — CRUD, and turning one into a prompt.

use crate::commands::now_ts;
use crate::error::{AppError, AppResult};
use crate::runs::{self, RunParam, SavedRun};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::State;

pub const RUN_COLS: &str = "id, name, description, template, params, zone_id, created_at, updated_at";

#[tauri::command(root = "crate")]
pub async fn list_saved_runs(state: State<'_, AppState>) -> AppResult<Vec<SavedRun>> {
    Ok(
        sqlx::query_as::<_, SavedRun>(&format!("SELECT {RUN_COLS} FROM saved_runs ORDER BY name"))
            .fetch_all(&state.db)
            .await?,
    )
}

/// What the editor and the importer both send. `id` absent means create.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedRunInput {
    pub id: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub template: String,
    #[serde(default)]
    pub params: Vec<RunParam>,
    pub zone_id: Option<String>,
}

#[tauri::command(root = "crate")]
pub async fn upsert_saved_run(
    state: State<'_, AppState>,
    run: SavedRunInput,
) -> AppResult<SavedRun> {
    upsert_saved_run_in(&state.db, run).await
}

pub(super) async fn upsert_saved_run_in(db: &sqlx::SqlitePool, run: SavedRunInput) -> AppResult<SavedRun> {
    let name = run.name.trim();
    if name.is_empty() {
        return Err(AppError::Invalid("a saved run needs a name".into()));
    }
    if run.template.trim().is_empty() {
        return Err(AppError::Invalid("a saved run needs a prompt".into()));
    }
    let id = crate::commands::id_or_new(run.id);
    let now = now_ts();
    let params = serde_json::to_string(&runs::with_blanks(&run.template, run.params)).unwrap_or_else(|_| "[]".into());

    sqlx::query(
        "INSERT INTO saved_runs (id, name, description, template, params, zone_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
         ON CONFLICT(id) DO UPDATE SET
           name = ?2, description = ?3, template = ?4, params = ?5, zone_id = ?6, updated_at = ?7",
    )
    .bind(&id)
    .bind(name)
    .bind(&run.description)
    .bind(&run.template)
    .bind(&params)
    .bind(&run.zone_id)
    .bind(now)
    .execute(db)
    .await?;

    Ok(
        sqlx::query_as::<_, SavedRun>(&format!("SELECT {RUN_COLS} FROM saved_runs WHERE id = ?1"))
            .bind(&id)
            .fetch_one(db)
            .await?,
    )
}

#[tauri::command(root = "crate")]
pub async fn delete_saved_run(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let gone = sqlx::query("DELETE FROM saved_runs WHERE id = ?1")
        .bind(&id)
        .execute(&state.db)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("saved run {id}")));
    }
    Ok(())
}

/// The prompt a run produces for a given set of values, plus anything required
/// that is still unfilled.
///
/// Rendering is a separate call from sending so the caller can show the user
/// what is about to be sent. A run is a thing you keep because it worked once —
/// seeing the filled-in prompt before it goes is how you tell it still does.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedRun {
    pub prompt: String,
    pub missing: Vec<String>,
    pub zone_id: Option<String>,
}

#[tauri::command(root = "crate")]
pub async fn render_saved_run(
    state: State<'_, AppState>,
    id: String,
    values: Option<Value>,
) -> AppResult<RenderedRun> {
    let run =
        sqlx::query_as::<_, SavedRun>(&format!("SELECT {RUN_COLS} FROM saved_runs WHERE id = ?1"))
            .bind(&id)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("saved run {id}")))?;

    let values = values.unwrap_or_else(|| Value::Object(Default::default()));
    // A run saved before blanks were declared on save still asks for them.
    let params = runs::with_blanks(&run.template, run.params());
    Ok(RenderedRun {
        prompt: runs::render(&run.template, &params, &values),
        missing: runs::missing_required(&params, &values),
        zone_id: run.zone_id.clone(),
    })
}
