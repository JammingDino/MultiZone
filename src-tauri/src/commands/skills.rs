use crate::commands::now_ts;
use crate::db::models::Skill;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::Deserialize;
use tauri::State;

const SKILL_COLS: &str =
    "id, name, description, content, enabled, authored_by_zone_id, created_at, updated_at";

#[tauri::command]
pub async fn list_skills(state: State<'_, AppState>) -> AppResult<Vec<Skill>> {
    let rows = sqlx::query_as::<_, Skill>(&format!(
        "SELECT {SKILL_COLS} FROM skills ORDER BY name"
    ))
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

/// Folder-backed skills found on disk (impeccable, HyperFrames, any Agent
/// Skills tree). Discovered fresh on every call — an installer can add or remove
/// one between calls and Settings should reflect that without a restart.
#[tauri::command]
pub async fn list_skill_packs(state: State<'_, AppState>) -> AppResult<Vec<crate::skillpacks::SkillPack>> {
    let packs = crate::skillpacks::discover(&state.db).await;
    // The counts cost a full walk per pack, so they are filled here (Settings is
    // open) and never on the per-message catalog path.
    Ok(tokio::task::spawn_blocking(move || crate::skillpacks::with_file_counts(packs))
        .await
        .unwrap_or_default())
}

/// The project folder a chat's skills come from, if it has one.
async fn chat_dir(db: &sqlx::SqlitePool, chat_id: Option<&str>) -> Option<std::path::PathBuf> {
    let id = chat_id.filter(|c| !c.is_empty())?;
    crate::commands::messages::resolve_working_dir(db, id).await.ok().flatten().map(Into::into)
}

/// The folder a composer's skills come from: its chat's, or — on the home
/// screen, before there is a chat — the chosen project's.
async fn skills_dir(db: &sqlx::SqlitePool, chat_id: Option<&str>, project_id: Option<&str>) -> Option<std::path::PathBuf> {
    if let Some(dir) = chat_dir(db, chat_id).await {
        return Some(dir);
    }
    let id = project_id.filter(|p| !p.is_empty())?;
    let dir: Option<String> = sqlx::query_scalar("SELECT directory FROM projects WHERE id = ?1")
        .bind(id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten();
    dir.filter(|d| !d.trim().is_empty()).map(Into::into)
}

/// Every enabled skill a prompt can invoke as `/name` (0.20.1): name and
/// description, DB skills and packs alike. Cheap — no file walk — because the
/// composer asks for it whenever its menu opens. With a chat, its project
/// folder's own skills are in the list too, as they are in its catalog.
#[tauri::command]
pub async fn list_skill_commands(
    state: State<'_, AppState>,
    chat_id: Option<String>,
    project_id: Option<String>,
) -> AppResult<Vec<serde_json::Value>> {
    use crate::tools::skills::{catalog_entries, command_name, turned_off};
    let dir = skills_dir(&state.db, chat_id.as_deref(), project_id.as_deref()).await;
    let mut out: Vec<serde_json::Value> = catalog_entries(&state.db, dir.as_deref())
        .await
        .into_iter()
        // The name as typed after the slash, so one with spaces is still one word.
        .map(|(name, description, _)| serde_json::json!({ "name": command_name(&name), "description": description }))
        .collect();
    // Turned-off skills too, so `/name` of one can say it is off.
    out.extend(turned_off(&state.db, dir.as_deref()).await.into_iter().map(
        |(name, _)| serde_json::json!({ "name": command_name(&name), "description": "", "off": true }),
    ));
    Ok(out)
}

/// What `/name` in a prompt hands the model (0.20.1): exactly what `load_skill`
/// would return for it, so a skill invoked by the user and one the model loads
/// itself read the same. `status` is `loaded` when the name is a skill.
#[tauri::command]
pub async fn invoke_skill(state: State<'_, AppState>, name: String, chat_id: Option<String>) -> AppResult<String> {
    let dir = chat_dir(&state.db, chat_id.as_deref()).await;
    crate::tools::skills::run(&serde_json::json!({ "name": name }), &state.db, dir.as_deref()).await
}

/// The managed skills folder — where the app tells the user to install packs.
#[tauri::command]
pub async fn skill_packs_root() -> AppResult<String> {
    Ok(crate::skillpacks::managed_root()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillInput {
    pub id: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub content: Option<String>,
    pub enabled: Option<bool>,
}

#[tauri::command]
pub async fn upsert_skill(state: State<'_, AppState>, skill: SkillInput) -> AppResult<Skill> {
    // The editor trims and refuses a blank name; the API does the same, out loud.
    let name = skill_name(&skill.name)?;
    let id = crate::commands::id_or_new(skill.id);
    let now = now_ts();
    let content = skill.content.unwrap_or_default();
    let enabled = skill.enabled.unwrap_or(true);
    sqlx::query(
        "INSERT INTO skills (id, name, description, content, enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           description = excluded.description,
           content = excluded.content,
           enabled = excluded.enabled,
           updated_at = excluded.updated_at",
    )
    .bind(&id)
    .bind(name)
    .bind(&skill.description)
    .bind(&content)
    .bind(enabled)
    .bind(now)
    .execute(&state.db)
    .await?;

    let row = sqlx::query_as::<_, Skill>(&format!(
        "SELECT {SKILL_COLS} FROM skills WHERE id = ?1"
    ))
    .bind(&id)
    .fetch_one(&state.db)
    .await?;
    Ok(row)
}

/// Toggle whether a skill appears in the catalog offered to agents.
#[tauri::command]
pub async fn set_skill_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> AppResult<()> {
    set_enabled(&state.db, &id, enabled).await
}

async fn set_enabled(db: &sqlx::SqlitePool, id: &str, enabled: bool) -> AppResult<()> {
    let hit = sqlx::query("UPDATE skills SET enabled = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(enabled)
        .bind(now_ts())
        .bind(id)
        .execute(db)
        .await?;
    if hit.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("skill {id}")));
    }
    Ok(())
}

fn skill_name(name: &str) -> AppResult<&str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Invalid("a skill's name can't be blank".into()));
    }
    Ok(name)
}

#[tauri::command]
pub async fn delete_skill(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let gone = sqlx::query("DELETE FROM skills WHERE id = ?1")
        .bind(&id)
        .execute(&state.db)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("skill {id}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_home_screen_lists_the_chosen_projects_skills() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE projects (id TEXT PRIMARY KEY, directory TEXT)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO projects VALUES ('p', '/work/app'), ('blank', '  ')").execute(&db).await.unwrap();
        assert_eq!(skills_dir(&db, None, Some("p")).await, Some("/work/app".into()));
        assert_eq!(skills_dir(&db, Some(""), Some("p")).await, Some("/work/app".into()));
        assert_eq!(skills_dir(&db, None, Some("blank")).await, None);
        assert_eq!(skills_dir(&db, None, Some("gone")).await, None);
        assert_eq!(skills_dir(&db, None, None).await, None);
    }

    #[test]
    fn a_skill_name_is_trimmed_and_may_not_be_blank() {
        assert_eq!(skill_name("  review  ").ok(), Some("review"));
        assert!(matches!(skill_name("   "), Err(AppError::Invalid(_))));
    }

    #[tokio::test]
    async fn turning_on_a_skill_that_is_not_there_is_not_found() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE skills (id TEXT PRIMARY KEY, enabled INTEGER, updated_at INTEGER)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO skills VALUES ('s', 1, 0)").execute(&db).await.unwrap();
        assert!(set_enabled(&db, "s", false).await.is_ok());
        assert!(matches!(set_enabled(&db, "gone", true).await, Err(AppError::NotFound(_))));
    }
}
