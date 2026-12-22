use crate::commands::now_ts;
use crate::db::models::Provider;
use crate::error::{AppError, AppResult};
use crate::llm::client::LlmClient;
use crate::state::AppState;
use serde::Deserialize;
use tauri::State;

#[tauri::command]
pub async fn list_providers(state: State<'_, AppState>) -> AppResult<Vec<Provider>> {
    let rows = sqlx::query_as::<_, Provider>(
        "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers ORDER BY name",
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
}

#[tauri::command]
pub async fn upsert_provider(
    state: State<'_, AppState>,
    provider: ProviderInput,
) -> AppResult<Provider> {
    // A CLI provider runs a program on a computer (docs/PHONE_STANDALONE.md).
    if cfg!(mobile) && provider.base_url.trim().to_ascii_lowercase().starts_with("cli://") {
        return Err(crate::error::AppError::Invalid(
            "a CLI provider (Claude Code, Codex) runs on a computer: on the phone, add an API-key provider".into(),
        ));
    }
    let id = crate::commands::id_or_new(provider.id);
    let now = now_ts();

    sqlx::query(
        "INSERT INTO providers (id, name, base_url, api_key, default_model, created_at, max_parallel)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           base_url = excluded.base_url,
           api_key = excluded.api_key,
           default_model = excluded.default_model,
           max_parallel = CASE WHEN ?8 THEN excluded.max_parallel ELSE providers.max_parallel END",
    )
    .bind(&id)
    .bind(&provider.name)
    .bind(&provider.base_url)
    .bind(&provider.api_key)
    .bind(&provider.default_model)
    .bind(now)
    .bind(provider.max_parallel.flatten().map(|n| n.max(0)))
    .bind(provider.max_parallel.is_some())
    .execute(&state.db)
    .await?;

    let row = sqlx::query_as::<_, Provider>(
        "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers WHERE id = ?1",
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await?;
    Ok(row)
}

#[tauri::command]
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

#[tauri::command]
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
