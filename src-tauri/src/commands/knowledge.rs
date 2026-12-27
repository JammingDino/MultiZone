//! Tauri commands for project knowledge (RAG, 0.4.3): configuring the embedding
//! model, (re)indexing the project directory, inspecting the index, and the
//! per-chat opt-in toggle. Retrieval itself happens through the `search_knowledge`
//! tool during a turn, not via a command.

use crate::commands::now_ts;
use crate::db::models::Project;
use crate::error::{AppError, AppResult};
use crate::knowledge::{self, IndexSummary, GLOBAL_KB_ID};
use crate::state::AppState;
use serde::Serialize;
use tauri::State;

const PROJECT_COLS: &str = crate::commands::projects::PROJECT_COLS;

/// Read the app's default directory from the `app_settings` JSON blob.
async fn default_directory(state: &AppState) -> Option<String> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
    raw.and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| {
            v.get("defaultDirectory")
                .and_then(|d| d.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(String::from)
        })
}

/// A row in the knowledge base viewer.
#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct KbDocument {
    pub id: String,
    pub path: String,
    pub title: String,
    pub chunk_count: i64,
    pub status: String,
    pub error: Option<String>,
    pub indexed_at: i64,
}

/// Index summary surfaced to the viewer header.
#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeStatus {
    pub document_count: i64,
    pub chunk_count: i64,
    /// An index run is going or queued: the counts are still growing.
    pub indexing: bool,
}

async fn fetch_project(state: &AppState, id: &str) -> AppResult<Project> {
    sqlx::query_as::<_, Project>(&format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1"))
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(Into::into)
}

/// Set the project's embedding provider + model. Because the embedding model
/// defines the index's vector space, changing it (or the provider) invalidates
/// every stored chunk — so we clear the index and reset its indexed state,
/// forcing a fresh re-index. Setting the same values again is a no-op for data.
#[tauri::command(root = "crate")]
pub async fn set_project_kb_config(
    state: State<'_, AppState>,
    project_id: String,
    provider_id: Option<String>,
    embedding_model: Option<String>,
) -> AppResult<Project> {
    apply_kb_config(&state, &project_id, provider_id, embedding_model).await?;
    knowledge::watcher::resync().await;
    let p = fetch_project(&state, &project_id).await?;
    let has_dir = p.directory.as_deref().is_some_and(|d| !d.trim().is_empty());
    if has_dir {
        rebuild(&state, &p);
    }
    Ok(p)
}

/// "Apply & rebuild": a model with an empty index is indexed at once, in the
/// background; `indexing` in the status says when it is done.
fn rebuild(state: &AppState, p: &Project) {
    if p.kb_provider_id.is_none() || p.kb_embedding_model.is_none() || p.kb_indexed_at.is_some() {
        return;
    }
    let (db, http, id) = (state.db.clone(), state.http.clone(), p.id.clone());
    tokio::spawn(async move {
        match knowledge::index_project(&db, &http, &id).await {
            Ok(_) => knowledge::watcher::resync().await,
            Err(e) => tracing::warn!("knowledge rebuild of {id} failed: {e}"),
        }
    });
}

/// Shared by per-project and global config. Changing the provider/model changes
/// the vector space, so the existing index is discarded and its indexed state
/// reset, forcing a fresh re-index.
async fn apply_kb_config(
    state: &AppState,
    project_id: &str,
    provider_id: Option<String>,
    embedding_model: Option<String>,
) -> AppResult<()> {
    // One transaction: a run on the old model checks the model in its own
    // write (`still_current`), so none can land between the clear and the switch.
    let mut tx = state.db.begin_with(crate::db::WRITE).await?;
    kb_config_on(&mut tx, project_id, provider_id, embedding_model).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn kb_config_on(tx: &mut sqlx::SqliteConnection, project_id: &str, provider_id: Option<String>, embedding_model: Option<String>) -> AppResult<()> {
    let current: Project = sqlx::query_as(&format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1")).bind(project_id).fetch_one(&mut *tx).await?;
    let model = embedding_model.filter(|s| !s.trim().is_empty());
    let provider = provider_id.filter(|s| !s.trim().is_empty());

    let changed = current.kb_provider_id != provider || current.kb_embedding_model != model;
    if changed {
        // Different vector space — discard the old index (chunks cascade).
        sqlx::query("DELETE FROM kb_documents WHERE project_id = ?1 AND status <> 'removed'")
            .bind(project_id)
            .execute(&mut *tx)
            .await?;
    }

    sqlx::query(
        "UPDATE projects SET kb_provider_id = ?1, kb_embedding_model = ?2,
           kb_dimensions = CASE WHEN ?4 THEN NULL ELSE kb_dimensions END,
           kb_indexed_at = CASE WHEN ?4 THEN NULL ELSE kb_indexed_at END,
           updated_at = ?3
         WHERE id = ?5",
    )
    .bind(&provider)
    .bind(&model)
    .bind(now_ts())
    .bind(changed)
    .bind(project_id)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Walk the project directory and (re)build its index. Long-running: embeds
/// every changed/new file via the configured provider.
#[tauri::command(root = "crate")]
pub async fn index_project_knowledge(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<IndexSummary> {
    knowledge::let_back(&state.db, &project_id, None).await?;
    let summary = knowledge::index_project(&state.db, &state.http, &project_id).await?;
    // Now indexed → ensure it's being watched for live re-index.
    knowledge::watcher::resync().await;
    Ok(summary)
}

/// Counts for the viewer header.
#[tauri::command(root = "crate")]
pub async fn get_knowledge_status(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<KnowledgeStatus> {
    let document_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM kb_documents WHERE project_id = ?1 AND status <> 'removed'")
            .bind(&project_id)
            .fetch_one(&state.db)
            .await?;
    let chunk_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM kb_chunks WHERE project_id = ?1")
            .bind(&project_id)
            .fetch_one(&state.db)
            .await?;
    Ok(KnowledgeStatus { document_count, chunk_count, indexing: knowledge::is_indexing(&project_id) })
}

/// Documents in the index, most-recently-indexed first.
#[tauri::command(root = "crate")]
pub async fn list_knowledge_documents(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<Vec<KbDocument>> {
    let rows = sqlx::query_as::<_, KbDocument>(
        "SELECT id, path, title, chunk_count, status, error, indexed_at
         FROM kb_documents WHERE project_id = ?1 AND status <> 'removed' ORDER BY indexed_at DESC, path ASC",
    )
    .bind(&project_id)
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

/// Remove a single document (and its chunks) from the index.
#[tauri::command(root = "crate")]
pub async fn remove_knowledge_document(
    state: State<'_, AppState>,
    document_id: String,
) -> AppResult<()> {
    if !knowledge::leave_out(&state.db, &document_id).await? {
        return Err(AppError::NotFound(format!("knowledge document {document_id}")));
    }
    Ok(())
}

/// Wipe the project's entire index (keeps the embedding config).
#[tauri::command(root = "crate")]
pub async fn clear_project_knowledge(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<()> {
    let found: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)").bind(&project_id).fetch_one(&state.db).await?;
    if !found {
        return Err(AppError::NotFound(format!("project {project_id}")));
    }
    sqlx::query("DELETE FROM kb_documents WHERE project_id = ?1")
        .bind(&project_id)
        .execute(&state.db)
        .await?;
    sqlx::query("UPDATE projects SET kb_dimensions = NULL, kb_indexed_at = NULL WHERE id = ?1")
        .bind(&project_id)
        .execute(&state.db)
        .await?;
    knowledge::watcher::resync().await;
    Ok(())
}

/// Per-project default for whether new chats start with knowledge enabled.
/// `None` clears the override (inherit the global setting).
#[tauri::command(root = "crate")]
pub async fn set_project_kb_default(
    state: State<'_, AppState>,
    project_id: String,
    enabled: Option<bool>,
) -> AppResult<Project> {
    sqlx::query("UPDATE projects SET kb_default_enabled = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(enabled)
        .bind(now_ts())
        .bind(&project_id)
        .execute(&state.db)
        .await?;
    fetch_project(&state, &project_id).await
}

/// Per-chat opt-in for project knowledge.
#[tauri::command(root = "crate")]
pub async fn set_chat_knowledge(
    state: State<'_, AppState>,
    chat_id: String,
    enabled: bool,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    sqlx::query("UPDATE chats SET knowledge_enabled = ?1, edited_at = ?2 WHERE id = ?3")
        .bind(enabled)
        .bind(now_ts())
        .bind(&chat_id)
        .execute(&state.db)
        .await?;
    Ok(())
}

// ─── Global knowledge base (default directory) ──────────────────────────────────

/// The default embedding config + global-KB index status, surfaced in
/// Settings → Knowledge. `directory` is the app's default directory (the global
/// KB's source); `configured` is whether an embedding provider+model is set.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalKbView {
    pub provider_id: Option<String>,
    pub embedding_model: Option<String>,
    pub directory: Option<String>,
    pub indexed_at: Option<i64>,
    pub dimensions: Option<i64>,
    pub document_count: i64,
    pub chunk_count: i64,
    pub indexing: bool,
}

#[tauri::command(root = "crate")]
pub async fn get_global_kb(state: State<'_, AppState>) -> AppResult<GlobalKbView> {
    knowledge::ensure_global_project(&state.db).await?;
    let project = fetch_project(&state, GLOBAL_KB_ID).await?;
    let document_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM kb_documents WHERE project_id = ?1 AND status <> 'removed'")
            .bind(GLOBAL_KB_ID)
            .fetch_one(&state.db)
            .await?;
    let chunk_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM kb_chunks WHERE project_id = ?1")
            .bind(GLOBAL_KB_ID)
            .fetch_one(&state.db)
            .await?;
    Ok(GlobalKbView {
        provider_id: project.kb_provider_id,
        embedding_model: project.kb_embedding_model,
        directory: default_directory(&state).await,
        indexed_at: project.kb_indexed_at,
        dimensions: project.kb_dimensions,
        document_count,
        chunk_count,
        indexing: knowledge::is_indexing(GLOBAL_KB_ID),
    })
}

/// Set the global KB's embedding provider + model (also the default new projects
/// inherit). Changing it discards the global index.
#[tauri::command(root = "crate")]
pub async fn set_global_kb_config(
    state: State<'_, AppState>,
    provider_id: Option<String>,
    embedding_model: Option<String>,
) -> AppResult<GlobalKbView> {
    knowledge::ensure_global_project(&state.db).await?;
    apply_kb_config(&state, GLOBAL_KB_ID, provider_id, embedding_model).await?;
    rebuild_global(&state).await?;
    get_global_kb(state).await
}

pub(super) async fn rebuild_global(state: &AppState) -> AppResult<()> {
    if sync_global_directory(state).await.is_ok() {
        rebuild(state, &fetch_project(state, GLOBAL_KB_ID).await?);
    }
    Ok(())
}

/// The global KB indexes the default directory; copy it onto the hidden project first.
async fn sync_global_directory(state: &AppState) -> AppResult<()> {
    let dir = default_directory(state)
        .await
        .ok_or_else(|| AppError::Provider("no default folder is set. Pick one in Settings → Chat".into()))?;
    sqlx::query("UPDATE projects SET directory = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(&dir)
        .bind(now_ts())
        .bind(GLOBAL_KB_ID)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// (Re)index the app's default directory into the global knowledge base. The
/// global KB's directory is synced from the default-directory setting first.
#[tauri::command(root = "crate")]
pub async fn index_global_knowledge(state: State<'_, AppState>) -> AppResult<IndexSummary> {
    knowledge::ensure_global_project(&state.db).await?;
    sync_global_directory(&state).await?;
    knowledge::let_back(&state.db, GLOBAL_KB_ID, None).await?;
    let summary = knowledge::index_project(&state.db, &state.http, GLOBAL_KB_ID).await?;
    knowledge::watcher::resync().await;
    Ok(summary)
}

#[tauri::command(root = "crate")]
pub async fn list_global_kb_documents(state: State<'_, AppState>) -> AppResult<Vec<KbDocument>> {
    let rows = sqlx::query_as::<_, KbDocument>(
        "SELECT id, path, title, chunk_count, status, error, indexed_at
         FROM kb_documents WHERE project_id = ?1 AND status <> 'removed' ORDER BY indexed_at DESC, path ASC",
    )
    .bind(GLOBAL_KB_ID)
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

#[tauri::command(root = "crate")]
pub async fn clear_global_knowledge(state: State<'_, AppState>) -> AppResult<()> {
    sqlx::query("DELETE FROM kb_documents WHERE project_id = ?1")
        .bind(GLOBAL_KB_ID)
        .execute(&state.db)
        .await?;
    sqlx::query("UPDATE projects SET kb_dimensions = NULL, kb_indexed_at = NULL WHERE id = ?1")
        .bind(GLOBAL_KB_ID)
        .execute(&state.db)
        .await?;
    knowledge::watcher::resync().await;
    Ok(())
}
