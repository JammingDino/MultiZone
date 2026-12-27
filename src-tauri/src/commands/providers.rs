use crate::commands::now_ts;
use crate::db::models::Provider;
use crate::error::{AppError, AppResult};
use crate::llm::client::LlmClient;
use crate::state::AppState;
use serde::Deserialize;
use sqlx::{SqliteConnection, SqlitePool};
use tauri::State;

#[tauri::command(root = "crate")]
pub async fn list_providers(state: State<'_, AppState>) -> AppResult<Vec<Provider>> {
    let rows = sqlx::query_as::<_, Provider>(
        "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel, updated_at FROM providers ORDER BY name",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInput {
    pub id: Option<String>,
    pub name: String,
    pub base_url: String,
    pub api_key: Option<String>,
    pub default_model: Option<String>,
    /// Absent keeps the saved value; see `Provider::max_parallel`.
    #[serde(default, deserialize_with = "crate::provider_queue::some_or_null")]
    pub max_parallel: Option<Option<i64>>,
    /// The one it was read with: refused with "stale: …" when it was changed since. Left out: written over.
    #[serde(default)]
    pub updated_at: Option<i64>,
}

#[tauri::command(root = "crate")]
pub async fn upsert_provider(
    state: State<'_, AppState>,
    provider: ProviderInput,
) -> AppResult<Provider> {
    works_here(&provider)?;
    save_provider(&state.db, provider).await
}

/// A CLI provider runs a program on a computer (docs/PHONE_STANDALONE.md).
pub(super) fn works_here(provider: &ProviderInput) -> AppResult<()> {
    if cfg!(mobile) && provider.base_url.trim().to_ascii_lowercase().starts_with("cli://") {
        return Err(crate::error::AppError::Invalid(
            "a CLI provider (Claude Code, Codex) runs on a computer: on the phone, add an API-key provider".into(),
        ));
    }
    Ok(())
}

async fn save_provider(db: &SqlitePool, provider: ProviderInput) -> AppResult<Provider> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let row = save_provider_on(&mut tx, provider).await?;
    tx.commit().await?;
    Ok(row)
}

/// Inside the caller's transaction, as are the `_on`s beside every other save: an import is all of them, or none.
pub(super) async fn save_provider_on(tx: &mut SqliteConnection, provider: ProviderInput) -> AppResult<Provider> {
    let id = crate::commands::id_or_new(provider.id);
    let now = now_ts();

    crate::commands::unchanged_since(tx, "providers", "provider", &id, provider.updated_at).await?;
    sqlx::query(
        "INSERT INTO providers (id, name, base_url, api_key, default_model, created_at, max_parallel, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?6)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           base_url = excluded.base_url,
           api_key = excluded.api_key,
           default_model = excluded.default_model,
           max_parallel = CASE WHEN ?8 THEN excluded.max_parallel ELSE providers.max_parallel END,
           updated_at = MAX(excluded.updated_at, providers.updated_at + 1)",
    )
    .bind(&id)
    .bind(&provider.name)
    .bind(&provider.base_url)
    .bind(&provider.api_key)
    .bind(&provider.default_model)
    .bind(now)
    .bind(provider.max_parallel.flatten().map(|n| n.max(0)))
    .bind(provider.max_parallel.is_some())
    .execute(&mut *tx)
    .await?;

    let row = sqlx::query_as::<_, Provider>(
        "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel, updated_at FROM providers WHERE id = ?1",
    )
    .bind(&id)
    .fetch_one(tx)
    .await?;
    Ok(row)
}

#[tauri::command(root = "crate")]
pub async fn delete_provider(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let gone = sqlx::query("DELETE FROM providers WHERE id = ?1")
        .bind(&id)
        .execute(&state.db)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("provider {id}")));
    }
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn fetch_models(
    state: State<'_, AppState>,
    provider_id: String,
) -> AppResult<Vec<String>> {
    let row = sqlx::query_as::<_, Provider>(
        "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers WHERE id = ?1",
    )
    .bind(&provider_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("provider {provider_id}")))?;

    let client = LlmClient::new(&state.http, &row.base_url, row.api_key.as_deref());
    let models = client.list_models_detailed().await?;
    // What the server says about image input is kept per model id, so the send path (which knows only the
    // model name) can send pictures as pictures to a local VLM whose name hides it. Best effort.
    let seen: Vec<(String, bool)> = models.iter().filter_map(|m| Some((m.id.clone(), crate::ocr::vision_from_listing(&m.extra)?))).collect();
    let _ = crate::commands::settings::merge_bool_map(&state.db, "vision_detected", &seen).await;
    crate::llm::context_window::listed(&state.app_data_dir, &row.base_url, &models);
    Ok(models.into_iter().map(|m| m.id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A form read before someone else's change names the version it was read with: it doesn't write over a newer one, nor
    /// bring back a deleted one. Left out, all is as it was.
    #[tokio::test]
    async fn a_provider_read_before_a_change_is_not_saved_over_it() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        // One from before the column came.
        sqlx::query("INSERT INTO providers (id, name, base_url, api_key, created_at) VALUES ('p', 'A', 'http://x', 'k1', 5)").execute(&db).await.unwrap();
        let save = |v: serde_json::Value| save_provider(&db, serde_json::from_value(v).unwrap());
        let second = save(serde_json::json!({ "id": "p", "name": "B", "baseUrl": "http://x", "apiKey": "k2", "updatedAt": 0 })).await.unwrap();
        let third = save(serde_json::json!({ "id": "p", "name": "B", "baseUrl": "http://x", "apiKey": "k3", "updatedAt": second.updated_at })).await.unwrap();
        assert!(second.updated_at > 0 && third.updated_at > second.updated_at, "never the same version twice");
        let e = save(serde_json::json!({ "id": "p", "name": "C", "baseUrl": "http://x", "apiKey": "k2", "updatedAt": second.updated_at })).await.unwrap_err();
        assert!(matches!(&e, AppError::Conflict(m) if m.starts_with("stale: ") && !m.contains("k2") && !m.contains("k3")), "{e}");
        assert_eq!(sqlx::query_as::<_, (String, String)>("SELECT name, api_key FROM providers").fetch_one(&db).await.unwrap(), ("B".into(), "k3".into()));
        assert_eq!(save(serde_json::json!({ "id": "p", "name": "D", "baseUrl": "http://x" })).await.unwrap().name, "D");
        sqlx::query("DELETE FROM providers").execute(&db).await.unwrap();
        assert!(save(serde_json::json!({ "id": "p", "name": "E", "baseUrl": "http://x", "updatedAt": third.updated_at })).await.is_err());
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM providers").fetch_one(&db).await.unwrap(), 0);
    }
}
