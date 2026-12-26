//! Study mode, as the window and the API see it. See `study`.

use crate::error::AppResult;
use crate::state::AppState;
use crate::study::{self, AnswerResult, Grade, StudyCard, StudyOverview, StudySetDetail};
use tauri::{AppHandle, Emitter, State};

fn changed(app: &AppHandle) {
    let _ = app.emit("study-changed", serde_json::json!({}));
}

/// The study tools a study chat offers beside its decks, quizzes and sheets.
#[tauri::command(root = "crate")]
pub async fn list_study_tools() -> AppResult<Vec<study::StudyTool>> {
    Ok(study::study_tools())
}

#[tauri::command(root = "crate")]
pub async fn study_overview(state: State<'_, AppState>, project_id: String, sources: Option<bool>) -> AppResult<StudyOverview> {
    if sources == Some(false) {
        return study::overview_without_sources(&state.db, &project_id).await;
    }
    study::overview(&state.db, &project_id).await
}

#[tauri::command(root = "crate")]
pub async fn get_study_set(state: State<'_, AppState>, set_id: String) -> AppResult<StudySetDetail> {
    study::set_detail(&state.db, &set_id).await
}

/// A level check: the next question, each topic's status, the curriculum and what to teach next.
#[tauri::command(root = "crate")]
pub async fn study_probe(state: State<'_, AppState>, set_id: String) -> AppResult<study::ProbeState> {
    study::probe_state(&state.db, &set_id).await
}

#[tauri::command(root = "crate")]
pub async fn due_study_cards(
    state: State<'_, AppState>,
    project_id: String,
    limit: Option<i64>,
) -> AppResult<Vec<StudyCard>> {
    study::due_cards(&state.db, &project_id, limit.unwrap_or(100)).await
}

#[tauri::command(root = "crate")]
pub async fn review_study_card(
    app: AppHandle,
    state: State<'_, AppState>,
    card_id: String,
    grade: Grade,
) -> AppResult<StudyCard> {
    let out = study::review_card(&state.db, &card_id, grade).await?;
    changed(&app);
    Ok(out)
}

#[tauri::command(root = "crate")]
pub async fn answer_study_question(
    app: AppHandle,
    state: State<'_, AppState>,
    question_id: String,
    chosen_index: i64,
) -> AppResult<AnswerResult> {
    let out = study::answer_question(&state.db, &question_id, chosen_index).await?;
    changed(&app);
    Ok(out)
}

/// The learner's own edit to a cheat sheet.
#[tauri::command(root = "crate")]
pub async fn update_study_cheatsheet(
    app: AppHandle,
    state: State<'_, AppState>,
    set_id: String,
    title: Option<String>,
    body: String,
    base: Option<String>,
) -> AppResult<StudySetDetail> {
    let out = study::update_cheatsheet(&state.db, &set_id, None, None, title.as_deref(), &body, base.as_deref()).await?;
    changed(&app);
    Ok(out)
}

/// The project's scratchpad, or `None` until something is put on it.
#[tauri::command(root = "crate")]
pub async fn get_study_scratchpad(
    state: State<'_, AppState>,
    project_id: String,
) -> AppResult<Option<StudySetDetail>> {
    study::scratchpad(&state.db, &project_id).await
}

/// Add a section to the scratchpad, or with `replace` set the whole page.
#[tauri::command(root = "crate")]
pub async fn write_study_scratchpad(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    title: Option<String>,
    content: String,
    replace: Option<bool>,
) -> AppResult<StudySetDetail> {
    let out = study::write_scratchpad(
        &state.db,
        &project_id,
        None,
        title.as_deref().unwrap_or(""),
        &content,
        replace.unwrap_or(false),
    )
    .await?;
    changed(&app);
    Ok(out)
}

#[tauri::command(root = "crate")]
pub async fn delete_study_set(app: AppHandle, state: State<'_, AppState>, set_id: String) -> AppResult<()> {
    study::delete_set(&state.db, &set_id).await?;
    changed(&app);
    Ok(())
}
