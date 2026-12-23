//! Reviewer commands (0.24). The engine is [`crate::reviewer`].

use crate::error::AppResult;
use crate::reviewer::{self, Review};
use crate::state::AppState;
use tauri::{AppHandle, State};

/// A chat's reviews, newest first.
#[tauri::command(root = "crate")]
pub async fn list_reviews(state: State<'_, AppState>, chat_id: String) -> AppResult<Vec<Review>> {
    reviewer::list(&state.db, &chat_id).await
}

/// One review, with its findings and the Fix prompt.
#[tauri::command(root = "crate")]
pub async fn get_review(state: State<'_, AppState>, id: String) -> AppResult<Review> {
    reviewer::get(&state.db, &id).await
}

/// Hide a review's card, everywhere it is shown.
#[tauri::command(root = "crate")]
pub async fn dismiss_review(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<Review> {
    let review = reviewer::dismiss(&state.db, &id).await?;
    reviewer::announce(&app, &review);
    Ok(review)
}
