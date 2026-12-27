use crate::commands::now_ts;
use crate::db::models::{Project, Tag};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, State};

// ─── Projects ────────────────────────────────────────────────────────────────

pub const PROJECT_COLS: &str = "id, name, icon, accent_color, default_zone_id, context_snippet, directory, default_context_enabled, lint_command, test_command, kb_provider_id, kb_embedding_model, kb_dimensions, kb_indexed_at, kb_default_enabled, study_mode, approvals, spend_limit, review, created_at, updated_at, archived_at";

#[tauri::command(root = "crate")]
pub async fn list_projects(state: State<'_, AppState>) -> AppResult<Vec<Project>> {
    // The reserved global-KB project is hidden — it backs the default-directory
    // knowledge base, not a user-facing project.
    let rows = sqlx::query_as::<_, Project>(
        &format!("SELECT {PROJECT_COLS} FROM projects WHERE id != ?1 AND id != ?2 AND deleting_at IS NULL ORDER BY name"),
    )
    .bind(crate::knowledge::GLOBAL_KB_ID)
    .bind(crate::brain::BRAIN_ID)
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

/// Absent → `None`, `null` → `Some(None)`, a value → `Some(Some(v))`.
///
/// What makes a partial save possible: an agent sending `{"icon": "Code"}`
/// must not clear the directory it never mentioned, while `{"directory": null}`
/// must still clear it.
fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// A project write. Every field but `id` is optional: on an existing project an
/// absent field keeps its value and `null` clears it, so the same body serves
/// a full save from the editor and a one-field change from an agent. Unknown
/// keys are refused rather than ignored, so a typo (`"color"`) is an error the
/// caller sees instead of a change that silently did not happen.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectInput {
    pub id: Option<String>,
    /// Out of the lists with its chats, keeping everything; `false` brings it back.
    pub archived: Option<bool>,
    /// Required when creating.
    pub name: Option<String>,
    /// A shipped icon id (see [`SHIPPED_ICONS`]) or `gen:<id>` of a drawn one.
    #[serde(default, deserialize_with = "present")]
    pub icon: Option<Option<String>>,
    /// `#rrggbb` (or `#rgb`).
    #[serde(default, deserialize_with = "present")]
    pub accent_color: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub default_zone_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub context_snippet: Option<Option<String>>,
    /// An existing absolute directory.
    #[serde(default, deserialize_with = "present")]
    pub directory: Option<Option<String>>,
    pub default_context_enabled: Option<bool>,
    /// Commands run against this project's own tree once a turn's edits have
    /// landed (0.14.5). Empty clears the stored one.
    #[serde(default, deserialize_with = "present")]
    pub lint_command: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub test_command: Option<Option<String>>,
    pub study_mode: Option<bool>,
    /// Whether new chats start with knowledge on; `null` inherits the global.
    #[serde(default, deserialize_with = "present")]
    pub kb_default_enabled: Option<Option<bool>>,
    /// Approval overrides: an object (or its JSON string) in the zone
    /// `approvals` shape plus `planEntry`. See `approvals::check_config`.
    #[serde(default, deserialize_with = "present")]
    pub approvals: Option<Option<Value>>,
    /// Session token ceiling for chats here; 0 = unmetered.
    #[serde(default, deserialize_with = "present")]
    pub spend_limit: Option<Option<i64>>,
    /// The reviewer (0.24): `{enabled, providerId?, model?}`; `null` inherits
    /// app_settings `reviewDefault`. See `reviewer::ReviewSetting`.
    #[serde(default, deserialize_with = "present")]
    pub review: Option<Option<Value>>,
    /// Fields `GET /api/projects/:id` returns that a write doesn't set (the
    /// knowledge index is set by `/knowledge/config`, its times by the app), taken
    /// and ignored so a read-modify-write of a GET body works. Typos still fail.
    #[serde(default, rename = "kbProviderId")]
    _kb_provider_id: Option<serde::de::IgnoredAny>,
    #[serde(default, rename = "kbEmbeddingModel")]
    _kb_embedding_model: Option<serde::de::IgnoredAny>,
    #[serde(default, rename = "kbDimensions")]
    _kb_dimensions: Option<serde::de::IgnoredAny>,
    #[serde(default, rename = "kbIndexedAt")]
    _kb_indexed_at: Option<serde::de::IgnoredAny>,
    #[serde(default, rename = "archivedAt")]
    _archived_at: Option<serde::de::IgnoredAny>,
    #[serde(default, rename = "createdAt")]
    _created_at: Option<serde::de::IgnoredAny>,
    /// The one it was read with: refused with "stale: …" when it was changed since. Left out: written over.
    #[serde(default)]
    pub updated_at: Option<i64>,
}

/// The icon ids the picker offers, read out of the frontend's own icon table
/// at compile time so the two cannot disagree about which ids exist.
pub fn shipped_icons() -> &'static [String] {
    static ICONS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    ICONS.get_or_init(|| {
        include_str!("../../../src/lib/zoneIcons.tsx")
            .split("{ id: \"")
            .skip(1)
            .filter_map(|s| s.split('"').next().map(str::to_string))
            .collect()
    })
}

/// The picker's preset colours, from the same file. Any `#rrggbb` is accepted;
/// these are what to choose from when nothing in particular was asked for.
pub fn preset_colors() -> Vec<String> {
    let src = include_str!("../../../src/lib/zoneIcons.tsx");
    let Some((_, rest)) = src.split_once("ZONE_COLOR_PRESETS = [") else { return vec![] };
    let list = rest.split(']').next().unwrap_or_default();
    list.split('"').skip(1).step_by(2).map(str::to_string).collect()
}

pub(crate) fn normalize_color(raw: &str) -> AppResult<String> {
    let hex = raw.trim().trim_start_matches('#');
    let hex = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => hex.to_string(),
        _ => String::new(),
    };
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppError::Invalid(format!(
            "accentColor `{raw}` is not a hex colour: use #rrggbb, e.g. one of {}",
            preset_colors().join(", ")
        )));
    }
    Ok(format!("#{}", hex.to_ascii_lowercase()))
}

pub(crate) async fn check_icon(db: &SqlitePool, icon: &str) -> AppResult<()> {
    if shipped_icons().iter().any(|i| i == icon) {
        return Ok(());
    }
    if let Some(id) = icon.strip_prefix(crate::project_setup::GENERATED_PREFIX) {
        let found: Option<String> = sqlx::query_scalar("SELECT id FROM generated_icons WHERE id = ?1")
            .bind(id)
            .fetch_optional(db)
            .await?;
        if found.is_some() {
            return Ok(());
        }
    }
    Err(AppError::Invalid(format!(
        "unknown icon `{icon}`: use an id from GET /api/projects/schema (icons), e.g. Code, BookOpen, \
         Brain, Briefcase — or gen:<id> of a drawn icon from GET /api/icons"
    )))
}

/// Empty and whitespace-only text means "none", whichever client sent it.
fn text(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The chat's project's approval overrides, if it is in a project that has
/// any. Read by the approval policy and by plan-entry, which both layer it
/// between the global setting and the zone.
pub async fn approvals_for_chat(db: &SqlitePool, chat_id: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT p.approvals FROM chats c JOIN projects p ON p.id = c.project_id WHERE c.id = ?1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .flatten()
}

/// What a chat is asked less about, or kept from less, under the approval rules `to` than under `from`: each a zone's own and
/// its chat's project's, over the app's own in `app_settings`, as `approvals::Policy` layers them. Each in words that follow
/// "it", and whether it is a refusal that is missing rather than a question. Empty: `to` is as strict.
pub fn approvals_looser(from: [Option<&str>; 2], to: [Option<&str>; 2], app_settings: &Value) -> Vec<(String, bool)> {
    let read = |layers: [Option<&str>; 2]| layers.map(|raw| raw.and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or_default());
    let (from, to, app) = (read(from), read(to), &app_settings["approvals"]);
    // How freely one goes ahead: 0 asks, 1 by the tool's danger, 2 never asks.
    let level = match app_settings["autoApproveLevel"].as_str() {
        Some("none") => 0,
        Some("safe" | "safe_moderate") => 1,
        _ => 2,
    };
    let auto = |p: &[Value; 2], k: &str| match p.iter().chain([app]).find_map(|l| l["categories"][k].as_bool()) {
        Some(yes) => if yes { 2 } else { 0 },
        None if k == "submit" => 0,
        None => level,
    };
    let list = |p: &[Value; 2], k: &str| -> Vec<String> {
        p.iter().chain([app]).filter_map(|l| l[k].as_array()).flatten().filter_map(Value::as_str).map(String::from).collect()
    };
    // What `a` lists and `b` doesn't, quoted; none when nothing.
    let missing = |a: Vec<String>, b: Vec<String>| {
        let mut only: Vec<String> = a.into_iter().filter(|x| !b.contains(x)).map(|x| format!("“{x}”")).collect();
        only.dedup();
        (!only.is_empty()).then(|| only.join(", "))
    };
    let plan = |p: &[Value; 2]| match p.iter().chain([app_settings]).find_map(|l| l["planEntry"].as_str()) {
        Some("auto") => 2,
        Some("manual") => 0,
        _ => 1,
    };
    let pick = |p: &[Value; 2]| p.iter().chain([app_settings]).find_map(|l| l["competeAutoPick"].as_bool()).unwrap_or(false);

    let mut out: Vec<(String, bool)> = ["read", "edit", "shell", "web", "mcp", "spawn", "state", "submit"].into_iter()
        .filter(|k| auto(&to, k) > auto(&from, k))
        .filter_map(crate::approvals::Category::from_key)
        .map(|c| (format!("asks less before it may {}", c.words()), false))
        .collect();
    for (k, what) in [("shellDeny", "commands starting with"), ("editDeny", "changes in"), ("mcpDeny", "the tools of the MCP server")] {
        out.extend(missing(list(&from, k), list(&to, k)).map(|l| (format!("doesn't refuse {what} {l}"), true)));
    }
    if auto(&from, "shell") < 2 {
        out.extend(missing(list(&to, "shellAllow"), list(&from, "shellAllow")).map(|l| (format!("runs {l} without asking"), false)));
    }
    // An edit list is a boundary as well: outside it an edit is asked about.
    let (edit_from, edit_to) = (list(&from, "editAllow"), list(&to, "editAllow"));
    if !edit_from.is_empty() && edit_to.is_empty() {
        out.push(("isn't kept to certain folders for its changes".into(), false));
    } else if !edit_from.is_empty() || auto(&from, "edit") < 2 {
        out.extend(missing(edit_to, edit_from).map(|l| (format!("changes files in {l} without asking"), false)));
    }
    if plan(&to) > plan(&from) {
        out.push(("starts planning more freely".into(), plan(&from) == 0));
    }
    if pick(&to) && !pick(&from) {
        out.push(("applies a competition's winner without asking".into(), false));
    }
    out
}

pub async fn get_project(db: &SqlitePool, id: &str) -> AppResult<Project> {
    sqlx::query_as::<_, Project>(&format!("SELECT {PROJECT_COLS} FROM projects WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("project {id}")))
}

/// Held by whatever writes more than one column of a project.
pub(crate) static SAVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Create or update a project: validate what was sent, keep what was not.
///
/// Only the fields present are validated. A project whose stored directory has
/// since been deleted must still be renamable, so the merged row is not
/// re-checked — only what this write changes.
pub async fn save_project(db: &SqlitePool, input: ProjectInput) -> AppResult<Project> {
    // One at a time: each writes the whole row, with what it was not given as it read it.
    let _one = SAVING.lock().await;
    let old = match &input.id {
        Some(id) => get_project(db, id).await.ok(),
        None => None,
    };
    let is_new = old.is_none();
    let id = crate::commands::id_or_new(input.id.clone());

    // Absent keeps the old name; blank is an error, not "keep".
    let given = input.name.as_deref().map(crate::util::names::shown);
    let name = match (given.as_deref(), &old) {
        (Some(n), _) if !n.is_empty() => n.to_string(),
        (None, Some(p)) => p.name.clone(),
        _ => return Err(AppError::Invalid("a project needs a non-empty name".into())),
    };

    // A field's new value, and whether it needs checking: only a value this
    // write changes. The editor resends every field on each autosave, and a
    // project whose folder was since deleted must still be renamable.
    let keep = |v: Option<Option<String>>, was: Option<&String>| -> (Option<String>, bool) {
        match v {
            None => (was.cloned(), false),
            Some(v) => {
                let v = text(v);
                let check = v.is_some() && v.as_ref() != was;
                (v, check)
            }
        }
    };

    let (icon, check) = keep(input.icon, old.as_ref().and_then(|p| p.icon.as_ref()));
    if let (true, Some(i)) = (check, &icon) {
        check_icon(db, i).await?;
    }

    let (accent_color, check) = keep(input.accent_color, old.as_ref().and_then(|p| p.accent_color.as_ref()));
    let accent_color = match (check, accent_color) {
        (true, Some(c)) => Some(normalize_color(&c)?),
        (_, c) => c,
    };

    let (default_zone_id, check) = keep(input.default_zone_id, old.as_ref().and_then(|p| p.default_zone_id.as_ref()));
    if let (true, Some(z)) = (check, &default_zone_id) {
        let found: Option<String> = sqlx::query_scalar("SELECT id FROM zones WHERE id = ?1")
            .bind(z)
            .fetch_optional(db)
            .await?;
        if found.is_none() {
            return Err(AppError::Invalid(format!(
                "no zone `{z}`: defaultZoneId takes a zone id from GET /api/zones"
            )));
        }
    }

    let (directory, check) = keep(input.directory, old.as_ref().and_then(|p| p.directory.as_ref()));
    if let (true, Some(d)) = (check, &directory) {
        let path = std::path::Path::new(d);
        if !path.is_absolute() || !path.is_dir() {
            return Err(AppError::Invalid(format!(
                "directory `{d}` is not an existing absolute folder on this machine: create it first \
                 (create_folder), or check the path"
            )));
        }
    }

    let approvals = match input.approvals {
        None => old.as_ref().and_then(|p| p.approvals.clone()),
        Some(None) => None,
        Some(Some(v)) => {
            // A JSON string is accepted too, which is how the editor holds it.
            let v = match v {
                Value::String(s) if s.trim().is_empty() => Value::Null,
                Value::String(s) => serde_json::from_str(&s)
                    .map_err(|e| AppError::Invalid(format!("approvals is not valid JSON: {e}")))?,
                v => v,
            };
            if v.is_null() {
                None
            } else {
                crate::approvals::check_config(&v).map_err(AppError::Invalid)?;
                // `{}` overrides nothing, which NULL already means.
                v.as_object().filter(|o| !o.is_empty()).map(|_| v.to_string())
            }
        }
    };

    let spend_limit = match input.spend_limit {
        None => old.as_ref().and_then(|p| p.spend_limit),
        Some(Some(n)) if n < 0 => {
            return Err(AppError::Invalid("spendLimit is a token count: 0 (unmetered) or more".into()))
        }
        Some(v) => v,
    };

    let review = match input.review {
        None => old.as_ref().and_then(|p| p.review.clone()),
        Some(None) | Some(Some(Value::Null)) => None,
        Some(Some(v)) => Some(crate::reviewer::check_setting(db, &v).await.map_err(AppError::Invalid)?),
    };

    let context_snippet = match input.context_snippet {
        None => old.as_ref().and_then(|p| p.context_snippet.clone()),
        // Kept as written apart from blank meaning none: it is prompt text.
        Some(v) => v.filter(|s| !s.trim().is_empty()),
    };
    let (lint_command, _) = keep(input.lint_command, old.as_ref().and_then(|p| p.lint_command.as_ref()));
    let (test_command, _) = keep(input.test_command, old.as_ref().and_then(|p| p.test_command.as_ref()));
    let default_context = input
        .default_context_enabled
        .unwrap_or_else(|| old.as_ref().is_some_and(|p| p.default_context_enabled));
    let study_mode = input.study_mode.unwrap_or_else(|| old.as_ref().is_some_and(|p| p.study_mode));
    let kb_default = match input.kb_default_enabled {
        None => old.as_ref().and_then(|p| p.kb_default_enabled),
        Some(v) => v,
    };

    let mut tx = db.begin_with(crate::db::WRITE).await?;
    crate::commands::unchanged_since(&mut tx, "projects", "project", &id, input.updated_at).await?;
    sqlx::query(
        "INSERT INTO projects (id, name, icon, accent_color, default_zone_id, context_snippet, directory,
           default_context_enabled, lint_command, test_command, study_mode, kb_default_enabled,
           approvals, spend_limit, review, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?16, ?15, ?15)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           icon = excluded.icon,
           accent_color = excluded.accent_color,
           default_zone_id = excluded.default_zone_id,
           context_snippet = excluded.context_snippet,
           directory = excluded.directory,
           default_context_enabled = excluded.default_context_enabled,
           lint_command = excluded.lint_command,
           test_command = excluded.test_command,
           study_mode = excluded.study_mode,
           kb_default_enabled = excluded.kb_default_enabled,
           approvals = excluded.approvals,
           spend_limit = excluded.spend_limit,
           review = excluded.review,
           updated_at = MAX(excluded.updated_at, projects.updated_at + 1)",
    )
    .bind(&id)
    .bind(&name)
    .bind(&icon)
    .bind(&accent_color)
    .bind(&default_zone_id)
    .bind(&context_snippet)
    .bind(&directory)
    .bind(default_context)
    .bind(&lint_command)
    .bind(&test_command)
    .bind(study_mode)
    .bind(kb_default)
    .bind(&approvals)
    .bind(spend_limit)
    .bind(now_ts())
    .bind(&review)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    // New projects inherit the global default embedding provider+model so the
    // user doesn't reconfigure it per project (they can still override it).
    if is_new {
        let (provider, model) = crate::knowledge::default_embedding_config(db).await;
        if provider.is_some() || model.is_some() {
            sqlx::query(
                "UPDATE projects SET kb_provider_id = ?1, kb_embedding_model = ?2 WHERE id = ?3",
            )
            .bind(&provider)
            .bind(&model)
            .bind(&id)
            .execute(db)
            .await?;
        }
    }
    if let Some(on) = input.archived {
        crate::archive::set_project(db, &id, on).await?;
    }
    get_project(db, &id).await
}

#[tauri::command(root = "crate")]
pub async fn upsert_project(app: AppHandle, state: State<'_, AppState>, project: ProjectInput) -> AppResult<Project> {
    let archiving = project.archived.is_some();
    let row = save_project(&state.db, project).await?;
    // Directory may have changed — re-sync the knowledge watcher.
    crate::knowledge::watcher::resync().await;
    if archiving {
        crate::grid::poke(&app);
        let _ = app.emit("chats-changed", json!({}));
    }
    Ok(row)
}

/// What a project write accepts, for a caller that has not read this file —
/// an agent setting a project up. Served at `GET /api/projects/schema`.
pub async fn project_schema(db: &SqlitePool) -> AppResult<Value> {
    let zones: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM zones WHERE chat_id IS NULL ORDER BY name")
        .fetch_all(db)
        .await?;
    let drawn: Vec<(String, String)> =
        sqlx::query_as("SELECT id, name FROM generated_icons ORDER BY created_at DESC")
            .fetch_all(db)
            .await?;
    Ok(json!({
        "create": "POST /api/projects with a body (no id); `name` is required.",
        "update": "PATCH /api/projects/:id with only the fields to change; null clears one.",
        "fields": {
            "name": "string, required on create",
            "archived": "boolean: true takes the project and its chats out of the lists (everything is kept, its automations keep running), false brings it back",
            "icon": "one of `icons` below, or gen:<id> of a drawn icon (`drawnIcons`); POST /api/projects/:id/draw-icon draws a new one",
            "accentColor": "#rrggbb; `colors` are the picker's presets",
            "directory": "absolute path of an existing folder; the file tools are scoped to it",
            "defaultZoneId": "zone id from `zones` below; new chats in the project start on it",
            "contextSnippet": "text prepended to the system prompt of chats with project context on",
            "defaultContextEnabled": "boolean: new chats start with the context snippet on",
            "lintCommand": "command run in the directory after a turn's edits",
            "testCommand": "command run in the directory after a turn's edits",
            "studyMode": "boolean: chats answer only from the project's sources",
            "kbDefaultEnabled": "boolean or null (inherit): new chats start with knowledge search on",
            "approvals": {
                "about": "permission overrides for every chat in the project, layered over Settings → Approvals and under a zone's own",
                "categories": "object of category → true (auto-approve) | false (always ask)",
                "categoryKeys": ["read", "edit", "shell", "web", "mcp", "spawn", "state"],
                "shellAllow": "command prefixes that run without asking",
                "shellDeny": "command prefixes that are refused",
                "editAllow": "paths edits may touch without asking; {project} is the project directory, {granted} each folder or file handed to the chat",
                "editDeny": "paths edits are refused in",
                "planEntry": ["auto", "ask", "manual"],
                "competeAutoPick": "boolean: the compete lead's pick is applied without asking (over app_settings competeAutoPick); a deny list still asks"
            },
            "spendLimit": "integer tokens per session for chats with no limit of their own; 0 = unmetered, null = global default. An agent may set one up to the limit in force and lower it; raising or removing it is the user's",
            "review": "the reviewer: {enabled: boolean, providerId?: provider id from GET /api/providers, model?: string}, or null to follow app_settings reviewDefault (off by default). When on, each agent response here that changed files is checked in the background by a read-only agent (read, grep, glob) on that provider and model — by default the answering zone's provider on its side model — and a card under the response lists what it found, with a Fix prompt for the user to send"
        },
        "icons": shipped_icons(),
        "drawnIcons": drawn.into_iter().map(|(id, name)| json!({ "icon": format!("{}{id}", crate::project_setup::GENERATED_PREFIX), "name": name })).collect::<Vec<_>>(),
        "colors": preset_colors(),
        "zones": zones.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
        "example": {
            "name": "Garden Planner",
            "icon": "Leaf",
            "accentColor": "#22c55e",
            "directory": "C:\\Users\\me\\code\\garden",
            "approvals": { "categories": { "read": true, "edit": true, "shell": false }, "editAllow": ["{project}"], "shellDeny": ["git push"], "planEntry": "ask" }
        }
    }))
}

/// Delete a project. By default its chats are kept and moved to "Ungrouped"
/// (the `chats.project_id` FK is `ON DELETE SET NULL`). Pass `delete_chats =
/// true` to also delete every chat in the project (and, via cascade, their
/// messages) before removing the project.
#[tauri::command(root = "crate")]
pub async fn delete_project(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    delete_chats: Option<bool>,
    undo_seconds: Option<u32>,
) -> AppResult<()> {
    if delete_chats.unwrap_or(false) {
        goals_ended(&state.db, &id).await?;
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM chats WHERE project_id = ?1 AND deleting_at IS NULL").bind(&id).fetch_all(&state.db).await?;
        // A locked chat needs its own password to be deleted, so a project
        // can't take one with it while it is closed.
        let hidden: Vec<String> = serde_json::from_str(&crate::chat_lock::hidden_chats_json(&state.db).await?).unwrap_or_default();
        let closed = ids.iter().filter(|c| hidden.contains(c)).count();
        if closed > 0 {
            let (s, verb) = if closed == 1 { ("", "is") } else { ("s", "are") };
            return Err(crate::error::AppError::Invalid(format!(
                "{closed} chat{s} in this project {verb} locked: unlock {} or delete {} first, or keep the chats",
                if closed == 1 { "it" } else { "them" }, if closed == 1 { "it" } else { "them" }
            )));
        }
        for chat in &ids {
            if crate::study::sets_to_delete(&state.db, chat, None, Some(&id)).await.is_err() {
                return Err(AppError::Invalid("a locked chat in this project has study sets in another project: delete that chat by itself first, and say what becomes of them, or keep the chats".into()));
            }
            crate::chat_lock::results::ensure_leads_no_goal(&state.db, chat).await?;
        }
        if let Some(seconds) = crate::undelete::asked(undo_seconds) {
            return crate::undelete::hide(&app, &state, "projects", &id, false, seconds).await;
        }
        for chat in &ids {
            crate::chat_lock::hand_down(&state.db, chat).await?;
            crate::archive::hand_down(&state.db, chat).await?;
            // A turn still running would go on calling the model, its chat gone.
            crate::commands::chats::stop_before_delete(&app, &state, chat).await;
        }
        for chat in crate::commands::chats::delete_rows(&state.db, "project_id", &id).await? {
            crate::commands::chats::after_delete(&state.db, &chat).await;
        }
        crate::db::empty_log(&state.db).await;
    } else if let Some(seconds) = crate::undelete::asked(undo_seconds) {
        return crate::undelete::hide_project_alone(&app, &state, &id, seconds).await;
    }
    if remove_row(&state.db, &id).await? == 0 {
        return Err(AppError::NotFound(format!("project {id}")));
    }
    crate::knowledge::watcher::resync().await;
    Ok(())
}

/// A goal still going can't lose its chats: its lead and workers live in them.
async fn goals_ended(db: &SqlitePool, id: &str) -> AppResult<()> {
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT g.title, g.lead_chat_id FROM goals g JOIN chats c ON c.id = g.lead_chat_id WHERE c.project_id = ?1 AND g.status NOT IN ('done', 'cancelled') ORDER BY g.created_at",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let mut live = vec![];
    for (title, lead) in rows {
        live.push(crate::chat_lock::results::goal_title(db, title, lead.as_deref()).await);
    }
    let (is, it) = if live.len() == 1 { ("is", "it") } else { ("are", "them") };
    Err(AppError::Invalid(format!("the goal{} “{}” {is} still going: cancel {it} first, or keep the chats", if live.len() == 1 { "" } else { "s" }, live.join("”, “"))))
}

/// The project's row, and its automations' link to it: that one has no foreign key, and an
/// automation filed in a project that is gone can't open a chat, so every run would fail.
pub(crate) async fn remove_row(db: &SqlitePool, id: &str) -> AppResult<u64> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let_go(&mut tx, id).await?;
    let gone = sqlx::query("DELETE FROM projects WHERE id = ?1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(gone.rows_affected())
}

/// What a project's going means for what stays, beyond its foreign keys.
pub(crate) async fn let_go(tx: &mut sqlx::SqliteConnection, id: &str) -> AppResult<()> {
    // An archived project's chats were out of the lists through it alone: they stay out.
    sqlx::query("UPDATE chats SET archived_at = (SELECT archived_at FROM projects WHERE id = ?1), edited_at = ?2
                  WHERE project_id = ?1 AND archived_at IS NULL AND ?1 IN (SELECT id FROM projects WHERE archived_at IS NOT NULL)")
        .bind(id).bind(crate::commands::now_ts()).execute(&mut *tx).await?;
    sqlx::query("UPDATE triggers SET project_id = NULL WHERE project_id = ?1").bind(id).execute(&mut *tx).await?;
    Ok(())
}

// ─── Projects the model sets up (see `project_setup`) ─────────────────────────

/// Name a just-created project, choose its icon and colour from the lists
/// given, and make its folder under the save directory, from `prompt` — the
/// message it was started with. The lists come from the frontend, which owns
/// the icon set, so the two cannot disagree about which ids exist. Drawing an
/// icon is `draw_project_icon`, called separately because nothing should wait
/// on it.
#[tauri::command(root = "crate")]
pub async fn setup_new_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    chat_id: String,
    prompt: String,
    icon_ids: Vec<String>,
    colors: Vec<String>,
) -> AppResult<Project> {
    crate::project_setup::setup(
        &state.db, &state.http, &app, &project_id, &chat_id, &prompt, &icon_ids, &colors,
    )
    .await
}

/// Have a model draw an SVG icon for the project and make it the project's
/// icon. It is kept, and offered in the icon picker under "Generated".
#[tauri::command(root = "crate")]
pub async fn draw_project_icon(
    state: State<'_, AppState>,
    project_id: String,
    chat_id: Option<String>,
) -> AppResult<Project> {
    crate::project_setup::draw_icon(&state.db, &state.http, &project_id, chat_id.as_deref()).await
}

#[tauri::command(root = "crate")]
pub async fn list_generated_icons(
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::project_setup::GeneratedIcon>> {
    crate::project_setup::list_icons(&state.db).await
}

#[tauri::command(root = "crate")]
pub async fn delete_generated_icon(state: State<'_, AppState>, icon_id: String) -> AppResult<()> {
    crate::project_setup::delete_icon(&state.db, &icon_id).await
}

/// Copy files into the project's folder and index it. GUI-only: the paths are
/// this machine's, picked in its file dialog.
#[tauri::command(root = "crate")]
pub async fn add_project_sources(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    paths: Vec<String>,
) -> AppResult<usize> {
    crate::project_setup::add_sources(&state.db, &state.http, &app, &project_id, &paths).await
}

/// Save a web page into the project's folder as Markdown and index it.
/// Returns the file's name.
#[tauri::command(root = "crate")]
pub async fn add_project_url(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    url: String,
) -> AppResult<String> {
    crate::project_setup::add_url_source(&state.db, &state.http, &app, &project_id, &url).await
}

// ─── Tags ─────────────────────────────────────────────────────────────────────

#[tauri::command(root = "crate")]
pub async fn list_tags(state: State<'_, AppState>) -> AppResult<Vec<Tag>> {
    let rows = sqlx::query_as::<_, Tag>(
        "SELECT id, name, color, context_snippet, created_at, updated_at FROM tags ORDER BY name",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagInput {
    pub id: Option<String>,
    pub name: String,
    pub color: Option<String>,
    pub context_snippet: Option<String>,
    /// The one it was read with: refused with "stale: …" when it was changed since. Left out: written over.
    #[serde(default)]
    pub updated_at: Option<i64>,
}

#[tauri::command(root = "crate")]
pub async fn upsert_tag(state: State<'_, AppState>, tag: TagInput) -> AppResult<Tag> {
    save_tag(&state.db, tag).await
}

async fn save_tag(db: &SqlitePool, tag: TagInput) -> AppResult<Tag> {
    let id = crate::commands::id_or_new(tag.id);
    let now = now_ts();
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    crate::commands::unchanged_since(&mut tx, "tags", "tag", &id, tag.updated_at).await?;
    sqlx::query(
        "INSERT INTO tags (id, name, color, context_snippet, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           color = excluded.color,
           context_snippet = excluded.context_snippet,
           updated_at = MAX(excluded.updated_at, tags.updated_at + 1)",
    )
    .bind(&id)
    .bind(&tag.name)
    .bind(&tag.color)
    .bind(&tag.context_snippet)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let row = sqlx::query_as::<_, Tag>(
        "SELECT id, name, color, context_snippet, created_at, updated_at FROM tags WHERE id = ?1",
    )
    .bind(&id)
    .fetch_one(db)
    .await?;
    Ok(row)
}

#[tauri::command(root = "crate")]
pub async fn delete_tag(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let gone = sqlx::query("DELETE FROM tags WHERE id = ?1")
        .bind(&id)
        .execute(&state.db)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("tag {id}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        db
    }

    fn input(v: Value) -> ProjectInput {
        serde_json::from_value(v).unwrap()
    }

    #[tokio::test]
    async fn deleting_a_project_leaves_its_automations_able_to_run() {
        let db = db().await;
        for q in [
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'P', 0, 0)",
            "INSERT INTO triggers (id, name, kind, prompt, project_id, created_at, updated_at) VALUES ('t', 'T', 'schedule', 'x', 'p', 0, 0)",
            "INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('c', 'Goal: x', 'p', 0, 0)",
            "INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_chat_id, status, created_at, updated_at) VALUES ('g', 'x', 'x', '', '', '', 'c', 'running', 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        assert!(goals_ended(&db, "p").await.unwrap_err().to_string().contains("“x” is still going"));
        sqlx::query("UPDATE goals SET status = 'done'").execute(&db).await.unwrap();
        goals_ended(&db, "p").await.unwrap();
        assert_eq!(remove_row(&db, "p").await.unwrap(), 1);
        let (kept,): (Option<String>,) = sqlx::query_as("SELECT project_id FROM triggers WHERE id = 't'").fetch_one(&db).await.unwrap();
        assert_eq!(kept, None);
        crate::commands::chats::insert_chat(&db, None, kept).await.unwrap();
    }

    #[tokio::test]
    async fn an_archived_projects_kept_chats_stay_archived() {
        let db = db().await;
        for q in [
            "INSERT INTO projects (id, name, archived_at, created_at, updated_at) VALUES ('p', 'P', 7, 0, 0)",
            "INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('c', 'c', 'p', 0, 0)",
            "INSERT INTO chats (id, title, project_id, archived_at, created_at, updated_at) VALUES ('own', 'o', 'p', 3, 0, 0)",
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('other', 'x', 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        remove_row(&db, "p").await.unwrap();
        let at: Vec<(String, Option<i64>)> = sqlx::query_as("SELECT id, archived_at FROM chats ORDER BY id").fetch_all(&db).await.unwrap();
        assert_eq!(at, [("c".into(), Some(7)), ("other".into(), None), ("own".into(), Some(3))]);
    }

    #[test]
    fn the_icon_and_colour_lists_are_read_from_the_frontend() {
        let icons = shipped_icons();
        assert!(icons.len() > 50, "parsed {} icons — has zoneIcons.tsx changed shape?", icons.len());
        assert!(icons.iter().any(|i| i == "Code") && icons.iter().any(|i| i == "BookOpen"));
        let colors = preset_colors();
        assert!(colors.len() >= 8 && colors.iter().all(|c| c.starts_with('#') && c.len() == 7), "{colors:?}");
    }

    #[test]
    fn unknown_fields_are_refused() {
        assert!(serde_json::from_value::<ProjectInput>(json!({ "name": "x", "color": "#fff" })).is_err());
    }

    #[tokio::test]
    async fn a_bad_icon_colour_zone_or_policy_is_refused() {
        let db = db().await;
        for bad in [
            json!({ "name": "x", "icon": "BookStack" }),
            json!({ "name": "x", "icon": "gen:nope" }),
            json!({ "name": "x", "accentColor": "blue" }),
            json!({ "name": "x", "defaultZoneId": "nope" }),
            json!({ "name": "x", "directory": "not/absolute" }),
            json!({ "name": "x", "approvals": { "categories": { "shel": true } } }),
            json!({ "name": "x", "approvals": { "categories": { "shell": "yes" } } }),
            json!({ "name": "x", "approvals": { "planEntry": "sometimes" } }),
            json!({ "name": "x", "approvals": { "shellDeny": "git push" } }),
            json!({ "name": "x", "spendLimit": -1 }),
            json!({ "name": "  " }),
            json!({ "icon": "Code" }),
        ] {
            assert!(save_project(&db, input(bad.clone())).await.is_err(), "accepted {bad}");
        }
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM projects").fetch_one(&db).await.unwrap();
        assert_eq!(n, 0, "a refused write must not leave a row behind");
    }

    #[tokio::test]
    async fn defaults_apply_and_a_partial_update_keeps_the_rest() {
        let db = db().await;
        let dir = std::env::temp_dir().to_string_lossy().to_string();
        let p = save_project(
            &db,
            input(json!({
                "name": " Garden ",
                "icon": "Leaf",
                "accentColor": "#2C5",
                "directory": dir,
                "contextSnippet": "Be brief.",
                "approvals": { "categories": { "edit": true }, "planEntry": "manual" },
                "spendLimit": 5000
            })),
        )
        .await
        .unwrap();
        assert_eq!(p.name, "Garden");
        assert_eq!(p.accent_color.as_deref(), Some("#22cc55"));
        assert!(!p.default_context_enabled && !p.study_mode && p.kb_default_enabled.is_none());

        // One field changed: everything else stays.
        let q = save_project(&db, input(json!({ "id": p.id, "icon": "Code" }))).await.unwrap();
        assert_eq!(q.icon.as_deref(), Some("Code"));
        assert_eq!(q.name, "Garden");
        assert_eq!(q.directory.as_deref(), Some(dir.as_str()));
        assert_eq!(q.context_snippet.as_deref(), Some("Be brief."));
        assert_eq!(q.spend_limit, Some(5000));
        assert!(q.approvals.as_deref().unwrap().contains("manual"));

        // null clears; `{}` approvals is stored as none.
        let r = save_project(&db, input(json!({ "id": p.id, "directory": null, "approvals": {} }))).await.unwrap();
        assert!(r.directory.is_none() && r.approvals.is_none());
        assert_eq!(r.icon.as_deref(), Some("Code"));
    }

    /// What GET returns can be sent back as it is: the read-only fields are
    /// ignored, the rest is checked and kept.
    #[tokio::test]
    async fn a_get_body_round_trips() {
        let db = db().await;
        let dir = std::env::temp_dir().to_string_lossy().to_string();
        let p = save_project(&db, input(json!({ "name": "Round", "icon": "Leaf", "accentColor": "#2C5", "directory": dir, "approvals": { "planEntry": "manual" }, "spendLimit": 9 }))).await.unwrap();
        sqlx::query("UPDATE projects SET kb_dimensions = 3, kb_indexed_at = 5 WHERE id = ?1").bind(&p.id).execute(&db).await.unwrap();
        let mut body = serde_json::to_value(get_project(&db, &p.id).await.unwrap()).unwrap();
        body["name"] = json!("Round two");
        body["kbProviderId"] = json!("something else");
        body["createdAt"] = json!(1);
        body["kbDimensions"] = json!(99);
        let q = save_project(&db, input(body.clone())).await.unwrap();
        assert_eq!(q.name, "Round two");
        assert_eq!((q.icon.as_deref(), q.accent_color.as_deref(), q.spend_limit), (Some("Leaf"), Some("#22cc55"), Some(9)));
        assert!(q.approvals.as_deref().unwrap().contains("manual"));
        assert_eq!((q.kb_provider_id.as_deref(), q.kb_dimensions, q.kb_indexed_at, q.created_at), (None, Some(3), Some(5), p.created_at), "read-only fields are not written");
        // A bad value in a real field is still refused, and a typo still is.
        body["accentColor"] = json!("blue");
        assert!(save_project(&db, input(body.clone())).await.is_err());
        body["accentColor"] = json!("#22cc55");
        body["colour"] = json!("#fff");
        assert!(serde_json::from_value::<ProjectInput>(body).is_err());
    }

    #[test]
    fn one_projects_rules_are_looser_than_anothers() {
        let app = json!({ "autoApproveLevel": "all", "approvals": { "categories": { "web": false }, "shellDeny": ["sudo"] } });
        let looser = |from: Value, to: Value| !approvals_looser([None, Some(&from.to_string())], [None, Some(&to.to_string())], &app).is_empty();
        for (strict, loose) in [
            (json!({ "categories": { "shell": false } }), json!({})),
            (json!({}), json!({ "categories": { "web": true } })),
            (json!({}), json!({ "categories": { "submit": true } })),
            (json!({ "shellDeny": ["git push"] }), json!({ "shellDeny": ["rm"] })),
            (json!({ "editDeny": ["docs"] }), json!({})),
            (json!({ "mcpDeny": ["s"] }), json!({})),
            (json!({ "categories": { "shell": false } }), json!({ "categories": { "shell": false }, "shellAllow": ["git push"] })),
            (json!({ "editAllow": ["src"] }), json!({})),
            (json!({ "editAllow": ["src"] }), json!({ "editAllow": ["src", "docs"] })),
            (json!({ "planEntry": "manual" }), json!({})),
            (json!({}), json!({ "planEntry": "auto" })),
            (json!({}), json!({ "competeAutoPick": true })),
        ] {
            assert!(looser(strict.clone(), loose.clone()), "{strict} to {loose}");
            assert!(!looser(strict.clone(), strict.clone()), "{strict} to itself");
        }
        // Stricter, or only saying again what holds already.
        for (from, to) in [
            (json!({}), json!({ "categories": { "shell": false, "read": true, "web": false } })),
            (json!({}), json!({ "shellDeny": ["rm"], "editAllow": ["src"], "shellAllow": ["ls"], "planEntry": "manual" })),
            (json!({ "shellDeny": ["sudo"] }), json!({})),
            (json!({ "categories": { "shell": true } }), json!({})),
        ] {
            assert!(!looser(from.clone(), to.clone()), "{from} to {to}");
        }
        // A zone's own rules win over its project's, so a looser project changes nothing they decide; its lists add up with the project's.
        let (asks, free) = (Some(r#"{"categories":{"shell":false}}"#), Some(r#"{"categories":{"shell":true}}"#));
        assert!(approvals_looser([asks, asks], [asks, free], &app).is_empty());
        assert!(!approvals_looser([asks, None], [free, None], &app).is_empty() && !approvals_looser([None, asks], [free, asks], &app).is_empty());
        assert!(!approvals_looser([None, Some(r#"{"shellDeny":["rm"]}"#)], [Some(r#"{"shellDeny":["mv"]}"#), None], &app).is_empty());
        assert!(approvals_looser([None, Some(r#"{"shellDeny":["rm"]}"#)], [Some(r#"{"shellDeny":["rm"]}"#), None], &app).is_empty());
        assert!(approvals_looser([None, None], [None, None], &Value::Null).is_empty());
        assert!(!approvals_looser([None, None], [free, None], &json!({ "autoApproveLevel": "safe" })).is_empty());
    }

    #[tokio::test]
    async fn the_project_policy_reaches_its_chats() {
        let db = db().await;
        let p = save_project(
            &db,
            input(json!({ "name": "p", "approvals": { "planEntry": "manual" }, "spendLimit": 7000 })),
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('c', 't', ?1, 0, 0)")
            .bind(&p.id)
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(crate::plans::PlanEntry::load(&db, "c", None).await, crate::plans::PlanEntry::Manual);
        assert_eq!(crate::plans::PlanEntry::load(&db, "elsewhere", None).await, crate::plans::PlanEntry::Ask);
        // A zone's planEntry beats the project's, as its other approval settings do.
        let zone = Some(r#"{"planEntry":"auto"}"#);
        assert_eq!(crate::plans::PlanEntry::load(&db, "c", zone).await, crate::plans::PlanEntry::Auto);
        assert_eq!(crate::plans::PlanEntry::load(&db, "c", Some("{}")).await, crate::plans::PlanEntry::Manual);
        // The chat's own choice (0.22.1) beats its project's.
        sqlx::query("UPDATE chats SET plan_entry = 'auto' WHERE id = 'c'").execute(&db).await.unwrap();
        assert_eq!(crate::plans::PlanEntry::load(&db, "c", None).await, crate::plans::PlanEntry::Auto);
        // And the chat's own beats the zone's.
        sqlx::query("UPDATE chats SET plan_entry = 'ask' WHERE id = 'c'").execute(&db).await.unwrap();
        assert_eq!(crate::plans::PlanEntry::load(&db, "c", zone).await, crate::plans::PlanEntry::Ask);
        assert_eq!(crate::commands::messages::max_session_tokens(&db, "c").await, 7000);
    }

    /// The editor on one device, an agent's PATCH and a phone, each changing something else of one project at once.
    #[tokio::test]
    async fn changes_to_a_project_at_the_same_time_all_stay() {
        let db = db().await;
        let p = save_project(&db, input(json!({ "name": "P" }))).await.unwrap();
        let set = |k: &str, v: Value| save_project(&db, input(json!({ "id": p.id, k: v })));
        let (a, b, c, d) = tokio::join!(set("name", json!("New")), set("contextSnippet", json!("Be brief.")), set("spendLimit", json!(5)), set("approvals", json!({ "planEntry": "manual" })));
        for r in [a, b, c, d] { r.unwrap(); }
        let q = get_project(&db, &p.id).await.unwrap();
        assert_eq!((q.name.as_str(), q.context_snippet.as_deref(), q.spend_limit), ("New", Some("Be brief."), Some(5)));
        assert!(q.approvals.is_some_and(|a| a.contains("manual")));
    }

    /// An editor back from no connection names the version its form was read with: it doesn't write over a newer one, nor
    /// bring back a deleted one. Left out, all is as it was.
    #[tokio::test]
    async fn a_project_read_before_a_change_is_not_saved_over_it() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let input = |v: serde_json::Value| serde_json::from_value::<ProjectInput>(v).unwrap();
        let read = save_project(&db, input(serde_json::json!({ "name": "A" }))).await.unwrap();
        let second = save_project(&db, input(serde_json::json!({ "id": read.id, "name": "B", "updatedAt": read.updated_at }))).await.unwrap();
        assert!(second.updated_at > read.updated_at, "never the same version twice");
        let e = save_project(&db, input(serde_json::json!({ "id": read.id, "name": "C", "updatedAt": read.updated_at }))).await.unwrap_err();
        assert!(matches!(&e, AppError::Conflict(m) if m.starts_with("stale: ")), "{e}");
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT name FROM projects WHERE id = ?1").bind(&read.id).fetch_one(&db).await.unwrap(), "B");
        assert_eq!(save_project(&db, input(serde_json::json!({ "id": read.id, "name": "D" }))).await.unwrap().name, "D");
        sqlx::query("DELETE FROM projects").execute(&db).await.unwrap();
        assert!(save_project(&db, input(serde_json::json!({ "id": read.id, "name": "E", "updatedAt": second.updated_at }))).await.is_err());
    }

    #[tokio::test]
    async fn a_tag_read_before_a_change_is_not_saved_over_it() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let input = |v: serde_json::Value| serde_json::from_value::<TagInput>(v).unwrap();
        let read = save_tag(&db, input(serde_json::json!({ "name": "A" }))).await.unwrap();
        let second = save_tag(&db, input(serde_json::json!({ "id": read.id, "name": "B", "updatedAt": read.updated_at }))).await.unwrap();
        assert!(second.updated_at > read.updated_at, "never the same version twice");
        let e = save_tag(&db, input(serde_json::json!({ "id": read.id, "name": "C", "updatedAt": read.updated_at }))).await.unwrap_err();
        assert!(matches!(&e, AppError::Conflict(m) if m.starts_with("stale: ")), "{e}");
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT name FROM tags WHERE id = ?1").bind(&read.id).fetch_one(&db).await.unwrap(), "B");
        assert_eq!(save_tag(&db, input(serde_json::json!({ "id": read.id, "name": "D" }))).await.unwrap().name, "D");
        sqlx::query("DELETE FROM tags").execute(&db).await.unwrap();
        assert!(save_tag(&db, input(serde_json::json!({ "id": read.id, "name": "E", "updatedAt": second.updated_at }))).await.is_err());
    }
}
