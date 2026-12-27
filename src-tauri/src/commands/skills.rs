use crate::commands::now_ts;
use crate::db::models::Skill;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::Deserialize;
use sqlx::SqlitePool;
use tauri::State;

const SKILL_COLS: &str =
    "id, name, description, content, enabled, authored_by_zone_id, created_at, updated_at";

#[tauri::command(root = "crate")]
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
#[tauri::command(root = "crate")]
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
/// description, DB skills and packs alike. It reads every skill folder, once: the
/// composer asks for it whenever its menu opens. With a chat, its project
/// folder's own skills are in the list too, as they are in its catalog.
#[tauri::command(root = "crate")]
pub async fn list_skill_commands(
    state: State<'_, AppState>,
    chat_id: Option<String>,
    project_id: Option<String>,
) -> AppResult<Vec<serde_json::Value>> {
    use crate::tools::skills::{catalog_and_off, command_name};
    let dir = skills_dir(&state.db, chat_id.as_deref(), project_id.as_deref()).await;
    let (on, off) = catalog_and_off(&state.db, dir.as_deref()).await;
    let mut out: Vec<serde_json::Value> = on
        .into_iter()
        // The name as typed after the slash, so one with spaces is still one word.
        .map(|(name, description, _)| serde_json::json!({ "name": command_name(&name), "description": description }))
        .collect();
    // Turned-off skills too, so `/name` of one can say it is off.
    out.extend(off.into_iter().map(
        |(name, _)| serde_json::json!({ "name": command_name(&name), "description": "", "off": true }),
    ));
    out.retain(|c| c["name"] != ""); // a name of only signs or emoji has no word to type
    Ok(out)
}

/// What `/name` in a prompt hands the model (0.20.1): exactly what `load_skill`
/// would return for it, so a skill invoked by the user and one the model loads
/// itself read the same. `status` is `loaded` when the name is a skill.
#[tauri::command(root = "crate")]
pub async fn invoke_skill(state: State<'_, AppState>, name: String, chat_id: Option<String>) -> AppResult<String> {
    let dir = chat_dir(&state.db, chat_id.as_deref()).await;
    crate::tools::skills::run(&serde_json::json!({ "name": name }), &state.db, dir.as_deref()).await
}

/// The managed skills folder — where the app tells the user to install packs.
#[tauri::command(root = "crate")]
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
    /// The one it was read with: refused with "stale: …" when it was changed since. Left out: written over.
    #[serde(default)]
    pub updated_at: Option<i64>,
}

#[tauri::command(root = "crate")]
pub async fn upsert_skill(state: State<'_, AppState>, skill: SkillInput) -> AppResult<Skill> {
    save_skill(&state.db, skill).await
}

/// From a file or a pack: the `updatedAt` it carries says nothing about the skill here.
pub(super) async fn upsert_skill_in(db: &SqlitePool, skill: SkillInput) -> AppResult<Skill> {
    save_skill(db, SkillInput { updated_at: None, ..skill }).await
}

async fn save_skill(db: &SqlitePool, skill: SkillInput) -> AppResult<Skill> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let row = save_skill_on(&mut tx, skill).await?;
    tx.commit().await?;
    Ok(row)
}

pub(super) async fn save_skill_on(tx: &mut sqlx::SqliteConnection, skill: SkillInput) -> AppResult<Skill> {
    // The editor trims and refuses a blank name; the API does the same, out loud.
    let name = skill_name(&skill.name)?;
    let id = crate::commands::id_or_new(skill.id);
    if let Some(other) = clashing_name(&mut *tx, &id, name).await? {
        return Err(AppError::Conflict(format!(
            "there is already a skill named \"{other}\"; skill names can't differ only in case"
        )));
    }
    let now = now_ts();
    let content = skill.content.unwrap_or_default();
    let enabled = skill.enabled.unwrap_or(true);
    crate::commands::unchanged_since(tx, "skills", "skill", &id, skill.updated_at).await?;
    sqlx::query(
        "INSERT INTO skills (id, name, description, content, enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           description = excluded.description,
           content = excluded.content,
           enabled = excluded.enabled,
           updated_at = MAX(excluded.updated_at, skills.updated_at + 1)",
    )
    .bind(&id)
    .bind(name)
    .bind(&skill.description)
    .bind(&content)
    .bind(enabled)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    let row = sqlx::query_as::<_, Skill>(&format!(
        "SELECT {SKILL_COLS} FROM skills WHERE id = ?1"
    ))
    .bind(&id)
    .fetch_one(tx)
    .await?;
    Ok(row)
}

/// Toggle whether a skill appears in the catalog offered to agents.
#[tauri::command(root = "crate")]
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

/// Another skill's name that `name` matches ignoring case, when `name` is new
/// for skill `id` (a create or a rename). A skill that already carries a name
/// shared up to case (from before this check) keeps saving under it.
async fn clashing_name(db: impl sqlx::SqliteExecutor<'_>, id: &str, name: &str) -> AppResult<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT name FROM skills WHERE lower(name) = lower(?1) AND id != ?2
           AND NOT EXISTS (SELECT 1 FROM skills WHERE id = ?2 AND name = ?1)
         LIMIT 1",
    )
    .bind(name)
    .bind(id)
    .fetch_optional(db)
    .await?)
}

/// Logs skills whose names differ only in case: `/name` reaches only the first.
pub async fn warn_duplicate_names(db: &sqlx::SqlitePool) {
    let groups: Vec<String> = sqlx::query_scalar(
        "SELECT group_concat(name, ', ') FROM skills GROUP BY lower(name) HAVING count(*) > 1",
    )
    .fetch_all(db)
    .await
    .unwrap_or_default();
    for g in groups {
        tracing::warn!("skills whose names differ only in case, /name reaches only the first: {g}");
    }
}

fn skill_name(name: &str) -> AppResult<&str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Invalid("a skill's name can't be blank".into()));
    }
    Ok(name)
}

#[tauri::command(root = "crate")]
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
    async fn a_name_another_skill_has_up_to_case_is_refused_unless_already_its_own() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE skills (id TEXT PRIMARY KEY, name TEXT)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO skills VALUES ('a', 'Review'), ('b', 'Other'), ('c', 'dup'), ('d', 'DUP')").execute(&db).await.unwrap();
        // A new skill, or a rename, onto another's name up to case.
        assert_eq!(clashing_name(&db, "new", "review").await.unwrap().as_deref(), Some("Review"));
        assert_eq!(clashing_name(&db, "b", "REVIEW").await.unwrap().as_deref(), Some("Review"));
        // A skill's own name in another case, and an unrelated name, are fine.
        assert_eq!(clashing_name(&db, "a", "review").await.unwrap(), None);
        assert_eq!(clashing_name(&db, "new", "fresh").await.unwrap(), None);
        // An existing pair keeps saving under its names.
        assert_eq!(clashing_name(&db, "d", "DUP").await.unwrap(), None);
    }

    #[tokio::test]
    async fn turning_on_a_skill_that_is_not_there_is_not_found() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE skills (id TEXT PRIMARY KEY, enabled INTEGER, updated_at INTEGER)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO skills VALUES ('s', 1, 0)").execute(&db).await.unwrap();
        assert!(set_enabled(&db, "s", false).await.is_ok());
        assert!(matches!(set_enabled(&db, "gone", true).await, Err(AppError::NotFound(_))));
    }

    /// An editor back from no connection names the version its form was read with: it doesn't write over a newer one, nor
    /// bring back a deleted one. Left out, all is as it was.
    #[tokio::test]
    async fn a_skill_read_before_a_change_is_not_saved_over_it() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let input = |v: serde_json::Value| serde_json::from_value::<SkillInput>(v).unwrap();
        let read = save_skill(&db, input(serde_json::json!({ "name": "A" }))).await.unwrap();
        let second = save_skill(&db, input(serde_json::json!({ "id": read.id, "name": "B", "updatedAt": read.updated_at }))).await.unwrap();
        assert!(second.updated_at > read.updated_at, "never the same version twice");
        let e = save_skill(&db, input(serde_json::json!({ "id": read.id, "name": "C", "updatedAt": read.updated_at }))).await.unwrap_err();
        assert!(matches!(&e, AppError::Conflict(m) if m.starts_with("stale: ")), "{e}");
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT name FROM skills WHERE id = ?1").bind(&read.id).fetch_one(&db).await.unwrap(), "B");
        assert_eq!(save_skill(&db, input(serde_json::json!({ "id": read.id, "name": "D" }))).await.unwrap().name, "D");
        sqlx::query("DELETE FROM skills").execute(&db).await.unwrap();
        assert!(save_skill(&db, input(serde_json::json!({ "id": read.id, "name": "E", "updatedAt": second.updated_at }))).await.is_err());
        // A file's says nothing about the one here.
        assert!(upsert_skill_in(&db, input(serde_json::json!({ "id": read.id, "name": "F", "updatedAt": 5 }))).await.is_ok());
    }
}
