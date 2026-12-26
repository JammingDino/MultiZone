//! Reviewer commands (0.24). The engine is [`crate::reviewer`].

use crate::error::AppResult;
use crate::reviewer::{self, Review};
use crate::state::AppState;
use tauri::{AppHandle, State};

/// A chat's reviews, newest first.
#[tauri::command(root = "crate")]
pub async fn list_reviews(state: State<'_, AppState>, chat_id: String) -> AppResult<Vec<Review>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    reviewer::list(&state.db, &chat_id).await
}

/// One review, with its findings and the Fix prompt.
#[tauri::command(root = "crate")]
pub async fn get_review(state: State<'_, AppState>, id: String) -> AppResult<Review> {
    crate::chat_lock::ensure_row_open(&state.db, "reviews", &id).await?;
    reviewer::get(&state.db, &id).await
}

/// Hide a review's card, everywhere it is shown.
#[tauri::command(root = "crate")]
pub async fn dismiss_review(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<Review> {
    crate::chat_lock::ensure_row_open(&state.db, "reviews", &id).await?;
    let review = reviewer::dismiss(&state.db, &id).await?;
    reviewer::announce(&app, &review);
    Ok(review)
}
