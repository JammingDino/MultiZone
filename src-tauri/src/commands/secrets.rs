//! Settings → Secrets (docs/designs/secrets.md): names come back, values never do.

use crate::error::AppResult;
use crate::state::AppState;
use tauri::State;

#[tauri::command]
pub async fn list_secrets(state: State<'_, AppState>) -> AppResult<Vec<String>> {
    Ok(crate::secrets::names(&state.db).await)
}

/// Save a secret, or a new value for one → the names.
#[tauri::command]
pub async fn add_secret(state: State<'_, AppState>, name: String, value: String) -> AppResult<Vec<String>> {
    crate::secrets::add(&state.db, &name, &value).await
}

/// Rename (`rename`) and/or replace the value of a secret → the names.
#[tauri::command]
pub async fn update_secret(state: State<'_, AppState>, name: String, rename: Option<String>, value: Option<String>) -> AppResult<Vec<String>> {
    crate::secrets::update(&state.db, &name, rename.as_deref(), value.as_deref()).await
}

#[tauri::command]
pub async fn delete_secret(state: State<'_, AppState>, name: String) -> AppResult<Vec<String>> {
    crate::secrets::remove(&state.db, &name).await
}
