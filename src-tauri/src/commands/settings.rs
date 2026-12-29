use crate::error::AppResult;
use crate::state::AppState;
use serde::Serialize;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::Path;
use tauri::{AppHandle, Emitter, State};

/// Settings keys mirrored to the installer-safe backup file. These are the
/// user-facing preferences (not seeding flags or transient state) that must
/// survive a version update even if the installer wipes the per-app data dir.
pub const BACKUP_KEYS: [&str; 3] = ["app_settings", "theme", "default_zone_id"];

/// Write the current values of [`BACKUP_KEYS`] to the installer-safe backup
/// file (a JSON map). The file lives *outside* the bundle-identifier app data
/// dir (see [`crate::state`]) so a reinstall/update that clears that dir doesn't
/// take the user's preferences with it. Best-effort: a failure here never blocks
/// the actual settings write.
pub async fn write_backup(db: &SqlitePool, backup_path: &Path) -> AppResult<()> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT key, value FROM settings WHERE key IN ('app_settings', 'theme', 'default_zone_id')",
    )
    .fetch_all(db)
    .await?;
    let map: HashMap<String, String> = rows.into_iter().collect();
    if let Some(parent) = backup_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Whole or not at all: a file cut off by a crash restores nothing.
    crate::util::atomic::write(backup_path, serde_json::to_string_pretty(&map)?.as_bytes())?;
    Ok(())
}

/// On startup, if the settings table has no `app_settings` row — i.e. a fresh or
/// installer-wiped database — restore the backed-up keys from the installer-safe
/// backup file. A genuine first-ever install has no backup, so this is a no-op
/// there. Best-effort: any error degrades to "start with defaults".
pub async fn restore_from_backup_if_empty(db: &SqlitePool, backup_path: &Path) -> AppResult<()> {
    let existing: Option<(String,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await?;
    if existing.is_some() {
        return Ok(()); // DB already carries the user's settings — nothing to restore.
    }
    let Ok(raw) = std::fs::read_to_string(backup_path) else {
        return Ok(()); // No backup (first install) — start fresh.
    };
    let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw) else {
        return Ok(()); // Corrupt backup — don't block startup.
    };
    let mut restored = 0;
    for (k, v) in map {
        if !BACKUP_KEYS.contains(&k.as_str()) || k == "default_zone_id" {
            continue;
        }
        let v = if k == "app_settings" { for_an_empty_database(&v) } else { v };
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(&k)
        .bind(&v)
        .execute(db)
        .await?;
        restored += 1;
    }
    if restored > 0 {
        tracing::info!("restored {restored} setting(s) from installer-safe backup");
    }
    Ok(())
}

/// The database is new, so what the backed-up settings say about the old one's
/// rows is not true here: with the seeding flags kept, a wiped install got no
/// starter zones, library or skills, and with onboarding marked skipped no
/// setup either. Those flags and the ids of rows that are gone are dropped
/// (`default_zone_id` is skipped for the same reason).
fn for_an_empty_database(app_settings: &str) -> String {
    const ABOUT_THE_OLD_ROWS: [&str; 12] = [
        "seededStarterZones", "seededLibrary", "seededSkills", "seededSkillsVersion", "libraryCuratedVersion",
        "onboardingSkipped", "onboardingStarted", "baseZoneId", "sttProviderId", "ttsProviderId", "notebookSttProviderId", "notebookVisionProviderId",
    ];
    match serde_json::from_str::<serde_json::Value>(app_settings) {
        Ok(serde_json::Value::Object(mut m)) => {
            for k in ABOUT_THE_OLD_ROWS {
                m.remove(k);
            }
            // A provider and the model picked from it go together.
            for (of, keys) in [("brain", &["embedProviderId", "embedModel", "extractProviderId", "extractModel"][..]), ("reviewDefault", &["providerId", "model"][..])] {
                if let Some(o) = m.get_mut(of).and_then(serde_json::Value::as_object_mut) {
                    for k in keys {
                        o.remove(*k);
                    }
                }
            }
            serde_json::Value::Object(m).to_string()
        }
        _ => app_settings.to_string(),
    }
}

#[tauri::command(root = "crate")]
pub async fn get_setting(
    state: State<'_, AppState>,
    key: String,
) -> AppResult<Option<String>> {
    let row: Option<(String,)> =
        sqlx::query_as("SELECT value FROM settings WHERE key = ?1")
            .bind(&key)
            .fetch_optional(&state.db)
            .await?;
    Ok(row.map(|(v,)| v))
}

/// Write one settings row.
///
/// `app` is here for the emit: a settings row is not only the window's own
/// state any more. The API and the `app_control` tool write these rows too, and
/// a theme the user asked a model to change has to actually change — otherwise
/// the write lands in the database and the open window keeps rendering the old
/// value until it is restarted, and then overwrites it on the next preference
/// the user touches. The window reloads the key it is told about; a write the
/// window itself made re-reads the value it just wrote, so there is no loop.
#[tauri::command(root = "crate")]
pub async fn set_setting(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    value: String,
) -> AppResult<()> {
    {
        let _one_at_a_time = WRITES.lock().await;
        write_row(&state.db, &key, &value).await?;
    }
    after_write(&app, &state, &key).await;
    Ok(())
}

/// Every settings write takes this, so a write cannot land between a merge's
/// read and its write and then be overwritten by it.
pub(super) static WRITES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Merge `entries` into a settings row that holds one JSON object of booleans (what a provider's listing says
/// about each model), under the same lock as every other write.
pub(crate) async fn merge_bool_map(db: &SqlitePool, key: &str, entries: &[(String, bool)]) -> AppResult<()> {
    if entries.is_empty() { return Ok(()); }
    let _one_at_a_time = WRITES.lock().await;
    let raw: Option<Option<String>> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(key).fetch_optional(db).await?;
    let mut map: serde_json::Map<String, serde_json::Value> =
        raw.flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    for (k, v) in entries { map.insert(k.clone(), serde_json::Value::Bool(*v)); }
    write_row(db, key, &serde_json::Value::Object(map).to_string()).await
}

async fn write_row(db: impl sqlx::SqliteExecutor<'_>, key: &str, value: &str) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
    )
    .bind(key)
    .bind(value)
    .execute(db)
    .await?;
    Ok(())
}

/// Delete one settings row, so whoever owns it reads its defaults again
/// (0.22, `DELETE /api/settings/:key`). Returns whether there was a row.
pub async fn delete_setting(app: AppHandle, state: State<'_, AppState>, key: String) -> AppResult<bool> {
    let gone = {
        let _one_at_a_time = WRITES.lock().await;
        sqlx::query("DELETE FROM settings WHERE key = ?1")
            .bind(&key)
            .execute(&state.db)
            .await?
            .rows_affected()
            > 0
    };
    if gone {
        after_write(&app, &state, &key).await;
    }
    Ok(gone)
}

/// What every change to a settings row sets off, written or deleted.
pub(super) async fn after_write(app: &AppHandle, state: &AppState, key: &str) {
    // The default directory + auto-reindex toggle live in app_settings; re-sync
    // the knowledge watcher so a change takes effect immediately.
    if key == "app_settings" {
        crate::knowledge::watcher::resync().await;
        // Re-evaluate the markdown two-way-sync watch (mirror dir / enabled may
        // have changed).
        crate::commands::mirror::resync().await;
        #[cfg(desktop)]
        crate::tray::sync(&state.db).await;
        crate::quick::sync(app, &state.db).await;
        crate::chat_lock::sync_idle(&state.db).await;
        crate::commands::boards::sync_limits(&state.db).await;
        // `apiTailnetHttps`, applied at once (a no-op unless it or the API's address changed).
        crate::remote::tailnet::sync(&state.db).await;
        crate::graphics::mirror(&state.db, &state.app_data_dir).await;
        crate::goal_week::ensure_schedule(&state.db).await;
        crate::goals::prices_changed(app);
    }
    // Mirror user-facing preferences to the installer-safe backup so they survive
    // a version update that clears the per-app data dir. Best-effort — a failed
    // backup must not fail the settings write the user just made.
    if BACKUP_KEYS.contains(&key) {
        if let Err(e) = write_backup(&state.db, &state.settings_backup_path).await {
            tracing::warn!("settings backup failed: {e}");
        }
    }
    let _ = app.emit("settings-updated", serde_json::json!({ "key": key }));
}

/// Merge a JSON object into a settings row that already holds one, and return
/// the merged value.
///
/// Every user-facing preference lives in one of three JSON blobs (`theme`,
/// `app_settings`, and the per-key scalars), so "switch to dark mode" through
/// [`set_setting`] means read the blob, parse it, change one field, and write
/// the whole thing back — three round trips in which a preference the user
/// changes in the window is silently reverted by the stale copy the caller
/// started from. A merge is one call and only claims the keys it names.
///
/// Top-level merge only: a named key replaces its old value outright rather
/// than being merged into recursively. Deep-merging would make it impossible to
/// *remove* anything from a nested map (`colorsDark`, `visionOverrides`), and
/// "set this sub-map to exactly this" is the commoner intent.
///
/// The window writes its preferences this way too: sending only what
/// changed is what stops a tab holding an old copy of the settings (left open
/// while the app restarted, or while the phone changed something) from
/// writing that copy back over the newer values.
#[tauri::command(root = "crate")]
pub async fn patch_setting(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    patch: serde_json::Map<String, serde_json::Value>,
) -> AppResult<serde_json::Value> {
    let value = merge_row(&state.db, &key, patch).await?;
    after_write(&app, &state, &key).await;
    Ok(value)
}

/// The kind of each `app_settings` field, or its choices when it has fixed ones,
/// generated from the window's types by scripts/gen-setting-kinds.mjs.
const SETTING_KINDS: &str = include_str!("setting_kinds.json");

fn kind_of(v: &serde_json::Value) -> &'static str {
    match v {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "boolean",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Array(_) => "array",
        serde_json::Value::Object(_) => "object",
    }
}

/// Refuse an `app_settings` write that gives a field the wrong kind
/// (`fontSize: "huge"`). It used to be stored as sent, and the window then
/// held a string where every reader expected a number. Null clears a field to
/// its default, and fields the table does not know are let through.
pub fn check_kinds(key: &str, fields: &serde_json::Map<String, serde_json::Value>) -> AppResult<()> {
    if key != "app_settings" {
        return Ok(());
    }
    static KINDS: std::sync::OnceLock<serde_json::Map<String, serde_json::Value>> = std::sync::OnceLock::new();
    let kinds = KINDS.get_or_init(|| serde_json::from_str(SETTING_KINDS).unwrap_or_default());
    let wrong: Vec<String> = fields
        .iter()
        .filter_map(|(k, v)| {
            if v.is_null() {
                return None;
            }
            match kinds.get(k)? {
                serde_json::Value::Array(choices) => (!choices.contains(v)).then(|| {
                    let list: Vec<&str> = choices.iter().filter_map(|c| c.as_str()).collect();
                    format!("{k} is one of {}, not {v}", list.join(", "))
                }),
                want => {
                    let want = want.as_str()?;
                    (kind_of(v) != want).then(|| format!("{k} takes a {want}, not a {}", kind_of(v)))
                }
            }
        })
        .collect();
    // A string the shortcut plugin can't read was saved, and showed only as an
    // error in GET /api/quick while the old shortcut was already let go.
    let mut wrong = wrong;
    if let Some(keys) = fields.get("quickShortcut").and_then(|v| v.as_str()).map(str::trim).filter(|k| !k.is_empty()) {
        if let Err(why) = crate::quick::parse_shortcut(keys) {
            wrong.push(format!("quickShortcut {why} (e.g. CmdOrCtrl+Shift+Space)"));
        }
    }
    wrong.extend(board_ranges(fields));
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(crate::error::AppError::Invalid(format!("nothing was saved: {}", wrong.join("; "))))
    }
}

/// The board pen settings the window reads without a second look: a width step, a 0 to 1 slider,
/// a hold time that is a timer delay (below 0 snaps at once), colours that are drawn as given.
fn board_ranges(fields: &serde_json::Map<String, serde_json::Value>) -> Vec<String> {
    let num = |k: &str| fields.get(k).and_then(|v| v.as_f64());
    let mut bad = vec![];
    if num("boardSize").is_some_and(|n| ![0.0, 1.0, 2.0, 3.0, 4.0].contains(&n)) { bad.push("boardSize is 0 (thinnest) to 4 (thickest)".to_string()); }
    if num("boardSmoothing").is_some_and(|n| !(0.0..=1.0).contains(&n)) { bad.push("boardSmoothing is between 0 and 1".into()); }
    if num("boardPressureAmount").is_some_and(|n| !(0.0..=0.95).contains(&n)) { bad.push("boardPressureAmount is between 0 and 0.95".into()); }
    for k in ["boardOpacity", "boardHighlighterOpacity"] {
        if num(k).is_some_and(|n| !(0.1..=1.0).contains(&n)) { bad.push(format!("{k} is between 0.1 and 1")); }
    }
    for (k, most) in [("boardMaxMb", 4096.0), ("boardMaxPages", 10000.0), ("boardUndo", 100000.0)] {
        if num(k).is_some_and(|n| n.fract() != 0.0 || !(0.0..=most).contains(&n)) { bad.push(format!("{k} is a whole number from 0 to {most}; 0 is no limit")); }
    }
    if num("unattendedSilenceMinutes").is_some_and(|n| !(0.0..=240.0).contains(&n)) { bad.push("unattendedSilenceMinutes is between 0 and 240; 0 never gives up".into()); }
    if num("maxSessionTokens").is_some_and(|n| n.fract() != 0.0 || n < 0.0) { bad.push("maxSessionTokens is a whole number of tokens; 0 is no limit".into()); }
    if num("gridCardUpdatesPerSecond").is_some_and(|n| !(1.0..=60.0).contains(&n)) { bad.push("gridCardUpdatesPerSecond is between 1 and 60".into()); }
    if num("goalMaxWorkers").is_some_and(|n| n.fract() != 0.0 || !(1.0..=12.0).contains(&n)) { bad.push("goalMaxWorkers is a whole number from 1 to 12".into()); }
    if fields.get("goalWeeklyAt").and_then(|v| v.as_str()).is_some_and(|t| chrono::NaiveTime::parse_from_str(t, "%H:%M").is_err()) { bad.push("goalWeeklyAt is a time as HH:MM".into()); }
    if num("goalMinFreeGb").is_some_and(|n| n.fract() != 0.0 || !(0.0..=1000.0).contains(&n)) { bad.push("goalMinFreeGb is a whole number of GB from 0 to 1000; 0 is no guard".into()); }
    if num("gridLiveWindows").is_some_and(|n| n.fract() != 0.0 || !(1.0..=8.0).contains(&n)) { bad.push("gridLiveWindows is a whole number from 1 to 8".into()); }
    if num("boardHoldMs").is_some_and(|n| !(0.0..=1500.0).contains(&n)) { bad.push("boardHoldMs is between 0 and 1500".into()); }
    if num("boardHoldDelay").is_some_and(|n| !(200.0..=1500.0).contains(&n)) { bad.push("boardHoldDelay is between 200 and 1500".into()); }
    if num("boardControlSize").is_some_and(|n| n != 0.0 && !(1.0..=2.0).contains(&n)) { bad.push("boardControlSize is 1 to 2, or 0 for the same size as the rest of the app".into()); }
    for (k, empty) in [("boardColour", false), ("boardPaperColor", true)] {
        if let Some(c) = fields.get(k).and_then(|v| v.as_str()) {
            let hex = c.strip_prefix('#').is_some_and(|h| [3, 4, 6, 8].contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit()));
            if !(hex || (empty && c.is_empty()) || (k == "boardColour" && c == "ink")) { bad.push(format!("{k} is a #hex colour{}", if k == "boardColour" { " or ink" } else { " or empty" })); }
        }
    }
    bad
}

/// Read, merge and write the row as one step under [`WRITES`].
async fn merge_row(
    db: &SqlitePool,
    key: &str,
    patch: serde_json::Map<String, serde_json::Value>,
) -> AppResult<serde_json::Value> {
    let _one_at_a_time = WRITES.lock().await;
    merge_row_on(&mut *db.acquire().await?, key, patch).await
}

/// The caller holds [`WRITES`].
pub(super) async fn merge_row_on(c: &mut sqlx::SqliteConnection, key: &str, patch: serde_json::Map<String, serde_json::Value>) -> AppResult<serde_json::Value> {
    let existing: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?1")
        .bind(key)
        .fetch_optional(&mut *c)
        .await?;

    // An absent row starts from `{}` — the app's own defaults are applied on
    // read by whoever owns the blob, and inventing them here would be a second
    // copy of them.
    let mut merged = match existing.as_ref().map(|(v,)| serde_json::from_str(v)) {
        Some(Ok(serde_json::Value::Object(map))) => map,
        None => serde_json::Map::new(),
        Some(_) => {
            return Err(crate::error::AppError::Invalid(format!(
                "settings row '{key}' does not hold a JSON object, so it cannot be merged into; \
                 write it whole instead"
            )))
        }
    };
    if let Some(new) = patch.get(crate::secret_places::SETTING).filter(|_| key == "app_settings") {
        crate::secret_places::check_new(new, merged.get(crate::secret_places::SETTING), &crate::secret_places::home())
            .map_err(|e| crate::error::AppError::Invalid(format!("nothing was saved: {e}")))?;
    }
    // A size sent on its own is meant to be used, not held under "to suit the screen".
    let sized = ["uiFontSize", "fontSize", "fontSizeLinked"].iter().any(|k| patch.get(*k).is_some_and(|v| !v.is_null()));
    if key == "app_settings" && sized && !patch.contains_key("uiSizeAuto") {
        merged.insert("uiSizeAuto".into(), false.into());
    }
    for (k, v) in patch {
        merged.insert(k, v);
    }
    let value = serde_json::Value::Object(merged);
    write_row(c, key, &value.to_string()).await?;
    Ok(value)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbStats {
    pub chats: i64,
    pub messages: i64,
    pub zones: i64,
    pub projects: i64,
    pub tags: i64,
}

#[tauri::command(root = "crate")]
pub async fn get_db_stats(state: State<'_, AppState>) -> AppResult<DbStats> {
    let (chats,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM chats WHERE deleting_at IS NULL")
        .fetch_one(&state.db).await?;
    let (messages,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM messages")
        .fetch_one(&state.db).await?;
    let (zones,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM zones WHERE chat_id IS NULL")
        .fetch_one(&state.db).await?;
    let (projects,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM projects WHERE id != ?1 AND id != ?2 AND deleting_at IS NULL")
        .bind(crate::knowledge::GLOBAL_KB_ID)
        .bind(crate::brain::BRAIN_ID)
        .fetch_one(&state.db).await?;
    let (tags,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM tags")
        .fetch_one(&state.db).await?;
    Ok(DbStats { chats, messages, zones, projects, tags })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VacuumResult {
    /// The database file plus its write-ahead log, before and after.
    pub bytes_before: u64,
    pub bytes_after: u64,
}

/// Compact the database: `VACUUM`, fold the WAL back in, then `PRAGMA optimize`.
///
/// Refused, not queued, while any chat is mid-turn. VACUUM rewrites the whole
/// file under SQLite's write lock, and a turn writes every streamed step; a
/// writer blocked past the pool's 10 s busy timeout fails, and a failed write
/// mid-turn loses that step. A queued vacuum would only move that risk to some
/// unattended moment later. The streams lock is held for the whole run, so a
/// turn that starts meanwhile waits at the same lock every sender passes
/// (`send_message_inner`) instead of racing the vacuum.
#[tauri::command(root = "crate")]
pub async fn vacuum_database(state: State<'_, AppState>) -> AppResult<VacuumResult> {
    let streams = state.active_streams.write().await;
    if !streams.is_empty() {
        let n = streams.len();
        return Err(crate::error::AppError::Invalid(format!(
            "{n} chat{} still working. The database can only be compacted when no chat is running; \
             try again when {} finished.",
            if n == 1 { " is" } else { "s are" },
            if n == 1 { "it has" } else { "they have" },
        )));
    }
    let result = vacuum(&state.db, &state.app_data_dir.join("multizone.db")).await;
    drop(streams);
    result
}

/// How many long command results older versions left in the temporary folder, and their size. Nothing is deleted.
#[tauri::command(root = "crate")]
pub async fn count_old_results(state: State<'_, AppState>) -> AppResult<crate::tools::outputs::Old> {
    Ok(crate::tools::outputs::old(&state.db, &crate::tools::shell::old_spill_dir()).await?)
}

/// Delete the `files` that were counted.
#[tauri::command(root = "crate")]
pub async fn delete_old_results(state: State<'_, AppState>, files: usize) -> AppResult<usize> {
    crate::tools::outputs::delete_old(&state.db, &crate::tools::shell::old_spill_dir(), files).await
}

pub(crate) async fn vacuum(db: &SqlitePool, db_path: &Path) -> AppResult<VacuumResult> {
    // The word index may be on its move just after the start; refused with "database is locked" otherwise.
    let _one = crate::db::words::ONE.lock().await;
    let bytes_before = on_disk(db_path);
    sqlx::query("VACUUM").execute(db).await?;
    crate::knowledge::fit_words(db).await?;
    // In WAL mode the rewritten pages sit in the -wal file until a checkpoint;
    // without this the main file doesn't shrink and the log grows instead.
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(db).await?;
    sqlx::query("PRAGMA optimize").execute(db).await?;
    // Not the files' size: while someone reads, the log can't be emptied yet and holds all of it a second time.
    let bytes_after: i64 = sqlx::query_scalar("SELECT page_count * page_size FROM pragma_page_count, pragma_page_size").fetch_one(db).await?;
    Ok(VacuumResult { bytes_before, bytes_after: bytes_after as u64 })
}

fn on_disk(db_path: &Path) -> u64 {
    ["", "-wal"]
        .iter()
        .filter_map(|ext| std::fs::metadata(format!("{}{ext}", db_path.display())).ok())
        .map(|m| m.len())
        .sum()
}

/// Closes all DB connections, deletes the database file and attachments
/// directory, then exits the process. On next launch everything starts fresh.
#[tauri::command(root = "crate")]
pub async fn reset_database(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<()> {
    // Cancel any in-flight streams so they don't hold the pool open.
    state.active_streams.write().await.clear();
    // Drain the connection pool before deleting the file.
    state.db.close().await;

    let db_path = state.app_data_dir.join("multizone.db");
    if db_path.exists() {
        std::fs::remove_file(&db_path)?;
    }
    // Remove SQLx's write-ahead-log and shared-memory sidecar files if present.
    for ext in &["-wal", "-shm"] {
        let p = state.app_data_dir.join(format!("multizone.db{ext}"));
        if p.exists() { let _ = std::fs::remove_file(p); }
    }
    crate::db::upgrade_copy::remove(&state.app_data_dir);
    if state.attachments_dir.exists() {
        let _ = std::fs::remove_dir_all(&state.attachments_dir);
    }
    let _ = std::fs::remove_dir_all(crate::tools::outputs::root());
    // Drop the installer-safe settings backup too, so the reset is a true fresh
    // start and isn't silently undone by restore-on-launch.
    if state.settings_backup_path.exists() {
        let _ = std::fs::remove_file(&state.settings_backup_path);
    }

    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod merge_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_field_of_the_wrong_kind_is_refused_and_null_or_unknown_ones_are_not() {
        let m = |v: serde_json::Value| v.as_object().unwrap().clone();
        let err = check_kinds("app_settings", &m(json!({"fontSize": "huge", "autoTitle": true}))).unwrap_err().to_string();
        assert!(err.contains("fontSize takes a number, not a string"), "{err}");
        assert!(check_kinds("app_settings", &m(json!({"fontSize": 18, "sendKey": "enter", "approvals": {}}))).is_ok());
        assert!(check_kinds("app_settings", &m(json!({"fontSize": null, "somethingNew": [1]}))).is_ok());
        assert!(check_kinds("theme", &m(json!({"fontSize": "huge"}))).is_ok());
        let err = check_kinds("app_settings", &m(json!({"sendKey": "s27"}))).unwrap_err().to_string();
        assert!(err.contains("sendKey is one of enter, ctrl_enter, not \"s27\""), "{err}");
        assert!(check_kinds("app_settings", &m(json!({"sendKey": "ctrl_enter", "autoApproveLevel": null}))).is_ok());
        assert!(check_kinds("app_settings", &m(json!({"planUsagePauseAt": "x"}))).is_err());
        for bad in [json!({"boardSize": -5}), json!({"boardSize": 5}), json!({"boardSmoothing": 7}), json!({"boardPressureAmount": 1}), json!({"boardOpacity": 0}), json!({"boardHighlighterOpacity": 2}), json!({"notebookPages": "yes"}), json!({"boardHoldMs": -1}), json!({"boardMaxMb": -1}), json!({"boardMaxMb": 1.5}), json!({"boardMaxMb": "big"}), json!({"boardMaxPages": 99999}), json!({"boardUndo": -2}), json!({"boardHoldDelay": 50}), json!({"boardControlSize": 0.5}), json!({"boardColour": "zzz"}), json!({"boardPaperColor": "red;}"})] {
            assert!(check_kinds("app_settings", &m(bad.clone())).is_err(), "{bad}");
        }
        assert!(check_kinds("app_settings", &m(json!({"boardSize": 2, "boardSmoothing": 0.5, "boardPressureAmount": 0.8, "boardOpacity": 0.5, "notebookPages": true, "boardHoldMs": 0, "boardMaxMb": 0, "boardMaxPages": 500, "boardUndo": 1000, "boardColour": "ink", "boardPaperColor": "", "boardPaper": "grid"}))).is_ok());
        assert!(check_kinds("app_settings", &m(json!({"boardColour": "#2563eb", "boardPaperColor": "#fff"}))).is_ok());
        let err = check_kinds("app_settings", &m(json!({"quickShortcut": "Alt+Nope"}))).unwrap_err().to_string();
        assert!(err.contains("quickShortcut \"Alt+Nope\" is not a shortcut") && !err.contains("report"), "{err}");
        assert!(check_kinds("app_settings", &m(json!({"quickShortcut": "CmdOrCtrl+Alt+Shift+J"}))).is_ok());
        assert!(check_kinds("app_settings", &m(json!({"quickShortcut": ""}))).is_ok(), "blank: the default");
        assert!(check_kinds("app_settings", &m(json!({"planUsagePauseAt": 80, "baseZoneId": null}))).is_ok());
        for bad in [json!({"unattendedSilenceMinutes": -1}), json!({"unattendedSilenceMinutes": 241}), json!({"maxSessionTokens": -5})] {
            assert!(check_kinds("app_settings", &m(bad.clone())).is_err(), "{bad}");
        }
        assert!(check_kinds("app_settings", &m(json!({"unattendedSilenceMinutes": 2.5, "maxSessionTokens": 0}))).is_ok());
    }

    async fn pool() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    fn obj(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        v.as_object().unwrap().clone()
    }

    async fn row(db: &SqlitePool) -> serde_json::Value {
        let (v,): (String,) = sqlx::query_as("SELECT value FROM settings WHERE key = 'app_settings'").fetch_one(db).await.unwrap();
        serde_json::from_str(&v).unwrap()
    }

    #[tokio::test]
    async fn a_merge_only_claims_the_keys_it_names() {
        let db = pool().await;
        write_row(&db, "app_settings", &json!({"autoTitle": true, "researchSearches": 23}).to_string()).await.unwrap();
        merge_row(&db, "app_settings", obj(json!({"autoTitle": false}))).await.unwrap();
        assert_eq!(row(&db).await, json!({"autoTitle": false, "researchSearches": 23}));
    }

    #[tokio::test]
    async fn a_size_sent_on_its_own_is_used() {
        let db = pool().await;
        let auto = |v: &serde_json::Value| v["uiSizeAuto"].clone();
        let row = merge_row(&db, "app_settings", obj(json!({"uiSizeAuto": true}))).await.unwrap();
        assert_eq!(auto(&row), true);
        assert_eq!(auto(&merge_row(&db, "app_settings", obj(json!({"autoTitle": false}))).await.unwrap()), true);
        assert_eq!(auto(&merge_row(&db, "app_settings", obj(json!({"uiFontSize": null}))).await.unwrap()), true);
        assert_eq!(auto(&merge_row(&db, "app_settings", obj(json!({"uiFontSize": 20}))).await.unwrap()), false);
        assert_eq!(auto(&merge_row(&db, "app_settings", obj(json!({"uiFontSize": 20, "uiSizeAuto": true}))).await.unwrap()), true);
        assert!(check_kinds("app_settings", &obj(json!({"sideColumns": "wide"}))).is_err());
        assert!(check_kinds("app_settings", &obj(json!({"uiSizeAuto": 1}))).is_err());
        assert!(check_kinds("app_settings", &obj(json!({"sideColumns": "share"}))).is_ok());
    }

    #[tokio::test]
    async fn concurrent_merges_all_land() {
        let db = pool().await;
        let writes = (0..20).map(|i| {
            let db = db.clone();
            tokio::spawn(async move { merge_row(&db, "app_settings", obj(json!({ format!("k{i}"): i }))).await.unwrap() })
        });
        for w in writes.collect::<Vec<_>>() {
            w.await.unwrap();
        }
        assert_eq!(row(&db).await.as_object().unwrap().len(), 20);
    }

    #[tokio::test]
    async fn a_row_that_is_not_an_object_is_refused_not_replaced() {
        let db = pool().await;
        write_row(&db, "default_zone_id", "z1").await.unwrap();
        assert!(merge_row(&db, "default_zone_id", obj(json!({"a": 1}))).await.is_err());
    }
}

#[cfg(test)]
mod vacuum_tests {
    use super::*;

    #[tokio::test]
    async fn vacuum_shrinks_a_file_with_deleted_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("multizone.db");
        let db = crate::db::init(dir.path()).await.unwrap();
        sqlx::query("CREATE TABLE t (v TEXT)").execute(&db).await.unwrap();
        for _ in 0..200 {
            sqlx::query("INSERT INTO t VALUES (?1)").bind("x".repeat(10_000)).execute(&db).await.unwrap();
        }
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&db).await.unwrap();
        sqlx::query("DELETE FROM t").execute(&db).await.unwrap();

        let r = vacuum(&db, &path).await.unwrap();
        assert!(r.bytes_after + 2_000_000 < r.bytes_before, "{r:?}");
        let (left,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM t").fetch_one(&db).await.unwrap();
        assert_eq!(left, 0);
    }

    /// The log can't be emptied while someone reads: the library was counted twice, in the file and in the log.
    #[tokio::test]
    async fn a_reader_at_work_does_not_double_the_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("multizone.db");
        let db = crate::db::init(dir.path()).await.unwrap();
        sqlx::query("CREATE TABLE t (v TEXT)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO t WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 400) SELECT hex(randomblob(5000)) FROM n").execute(&db).await.unwrap();
        let calm = vacuum(&db, &path).await.unwrap().bytes_after;
        let mut reader = db.acquire().await.unwrap();
        sqlx::query("BEGIN").execute(&mut *reader).await.unwrap();
        sqlx::query("SELECT COUNT(*) FROM t").execute(&mut *reader).await.unwrap();
        let r = vacuum(&db, &path).await.unwrap();
        assert!(on_disk(&path) > calm * 3 / 2, "the log was emptied: nothing tested");
        assert!(r.bytes_after < calm * 11 / 10, "{r:?}, alone {calm}");
    }
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    #[tokio::test]
    async fn a_wiped_database_gets_the_preferences_back_but_seeds_and_sets_up_again() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings-backup.json");
        let app = serde_json::json!({
            "fontSize": 15, "seededStarterZones": true, "seededSkills": true, "onboardingSkipped": true, "baseZoneId": "z-gone",
            "brain": { "enabled": true, "embedProviderId": "p-gone", "embedModel": "e", "extractProviderId": "p-gone", "extractModel": "m" },
            "reviewDefault": { "enabled": true, "providerId": "p-gone", "model": "m" },
        });
        let map = std::collections::HashMap::from([
            ("app_settings", app.to_string()),
            ("theme", "{\"mode\":\"dark\"}".to_string()),
            ("default_zone_id", "z-gone".to_string()),
        ]);
        std::fs::write(&path, serde_json::to_string(&map).unwrap()).unwrap();
        sqlx::query("DELETE FROM settings").execute(&db).await.unwrap();

        restore_from_backup_if_empty(&db, &path).await.unwrap();
        let get = |k: &'static str| {
            let db = db.clone();
            async move { sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = ?1").bind(k).fetch_optional(&db).await.unwrap() }
        };
        let restored: serde_json::Value = serde_json::from_str(&get("app_settings").await.unwrap()).unwrap();
        assert_eq!(restored, serde_json::json!({ "fontSize": 15, "brain": { "enabled": true }, "reviewDefault": { "enabled": true } }));
        assert_eq!(get("theme").await.as_deref(), Some("{\"mode\":\"dark\"}"));
        assert_eq!(get("default_zone_id").await, None);
    }
}
