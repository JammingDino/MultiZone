use crate::commands::{new_id, now_ts, packs};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::State;

/// A portable zone preset stored as a JSON file in the on-disk zone library.
///
/// Provider and model are intentionally not bound here — a library entry is
/// environment-independent. Curated entries carry no model at all; user-saved
/// snapshots may keep one. `install` (frontend) resolves the provider/model
/// from the user's own settings when turning an entry into a live zone.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntry {
    pub id: String,
    pub name: String,
    /// Shipped-with-the-app preset (vs. a user "Save to library" snapshot).
    #[serde(default)]
    pub curated: bool,
    pub icon: Option<String>,
    pub accent_color: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub system_prompt: Option<String>,
    /// None = the installed zone leaves temperature unset (provider default).
    #[serde(default)]
    pub temperature: Option<f64>,
    pub max_tokens: Option<i64>,
    pub top_p: Option<f64>,
    /// JSON array string of tool ids (mirrors `Zone.tools_enabled`).
    #[serde(default = "empty_array")]
    pub tools_enabled: String,
    /// JSON object string of per-tool config (mirrors `Zone.tool_config`).
    #[serde(default = "empty_object")]
    pub tool_config: String,
    #[serde(default)]
    pub thinking_enabled: bool,
    /// `low` / `medium` / `high`; missing means medium.
    #[serde(default)]
    pub thinking_effort: Option<String>,
    #[serde(default)]
    pub include_thinking_in_context: bool,
    /// Response Leader preset — installs as a sub-agent-coordinating zone.
    #[serde(default)]
    pub is_leader: bool,
    /// One-line blurb shown on the library card.
    #[serde(default)]
    pub description: Option<String>,
    /// Library-detail metadata (cosmetic): who authored it, where it came from,
    /// a version label, and example prompts.
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub examples: Vec<String>,
    /// True for shipped MultiZone presets; false for user imports/snapshots.
    #[serde(default)]
    pub curated_team: bool,
    /// Name of the multi-zone team this preset belongs to, when it is one part of
    /// a set that only works together (0.9.10) — e.g. a Response Leader and the
    /// specialists it delegates to. The library groups these and installs them in
    /// one action, because installing four of six and wondering why the leader
    /// keeps saying a zone is missing is nobody's idea of a good time. `None` for
    /// a stand-alone zone.
    #[serde(default)]
    pub team: Option<String>,
    /// The zone's approval rules (CN, CH 1), its `approvals` JSON string, so an
    /// export saved or imported here installs with the rules it had.
    #[serde(default)]
    pub approvals: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    /// Saved from a zone on this computer ("Save to library"), so it keeps its rules. Never set by an
    /// import; an entry from before this has no mark and counts as someone else's.
    #[serde(default)]
    pub saved_here: bool,
    /// What to say before installing it, as a pack's preview does. Worked out on every read, never stored.
    #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    pub runs_code: Vec<String>,
    /// All it says and sets, whole, to read before installing it (a pack item's `texts`). Worked out on every read too.
    #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<packs::ItemText>,
}

fn empty_array() -> String {
    "[]".to_string()
}
fn empty_object() -> String {
    "{}".to_string()
}

fn library_dir(state: &AppState) -> PathBuf {
    state.app_data_dir.join("zone_library")
}

/// The entry's file. The id becomes a file name, so it may not name a path:
/// the same rule as a connector id.
fn entry_path(dir: &std::path::Path, id: &str) -> AppResult<PathBuf> {
    crate::commands::plain_id(id, "library")?;
    Ok(dir.join(format!("{id}.json")))
}

/// An entry never ticks a saved secret: a file anyone (an agent too) could have written
/// must not install a zone that can use one.
fn read_entry(text: &str) -> serde_json::Result<LibraryEntry> {
    let mut e: LibraryEntry = serde_json::from_str(text)?;
    e.tool_config = crate::secrets::keep_list(&e.tool_config, "");
    Ok(e)
}

/// An entry that came from elsewhere (a file, a link), without what is looser than the user's own rules: as a pack's zone.
fn held(mut e: LibraryEntry, app_settings: &serde_json::Value) -> LibraryEntry {
    // Its page names the tools and the rest itself.
    let said = serde_json::json!({ "systemPrompt": e.system_prompt, "toolConfig": e.tool_config, "isLeader": e.is_leader.then_some(true) });
    if e.curated || e.saved_here {
        e.texts = packs::zone_texts(&said, &e.tool_config);
        return e;
    }
    let z = serde_json::to_value(&e).unwrap_or_default();
    let rules = packs::zone_rules(&z, app_settings, None);
    e.texts = packs::zone_texts(&said, rules.tool_config.as_deref().unwrap_or_default());
    e.runs_code = packs::zone_warnings(&z, &rules.left_out);
    e.approvals = rules.approvals;
    e.tool_config = rules.tool_config.unwrap_or_else(empty_object);
    e
}

/// All library entries, read from the JSON files in the library directory.
/// Curated entries are listed first, then alphabetically by name.
#[tauri::command(root = "crate")]
pub async fn list_library_entries(state: State<'_, AppState>) -> AppResult<Vec<LibraryEntry>> {
    let dir = library_dir(&state);
    let settings = packs::app_settings(&state.db).await?;
    let mut entries: Vec<LibraryEntry> = Vec::new();
    if let Ok(read) = std::fs::read_dir(&dir) {
        for e in read.flatten() {
            let path = e.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            match std::fs::read_to_string(&path) {
                Ok(text) => match read_entry(&text) {
                    Ok(entry) => entries.push(held(entry, &settings)),
                    Err(err) => tracing::warn!("skipping bad library file {path:?}: {err}"),
                },
                Err(err) => tracing::warn!("could not read library file {path:?}: {err}"),
            }
        }
    }
    entries.sort_by(|a, b| {
        b.curated
            .cmp(&a.curated)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

/// Write a library entry to disk (one JSON file per entry). Fills in a fresh id
/// and timestamp when missing. Used both to seed curated presets and to save a
/// user snapshot.
#[tauri::command(root = "crate")]
pub async fn upsert_library_entry(
    state: State<'_, AppState>,
    entry: LibraryEntry,
) -> AppResult<LibraryEntry> {
    let dir = library_dir(&state);
    std::fs::create_dir_all(&dir)?;

    let mut entry = entry;
    if entry.id.trim().is_empty() {
        entry.id = new_id();
    }
    if entry.created_at == 0 {
        entry.created_at = now_ts();
    }

    entry.tool_config = crate::secrets::keep_list(&entry.tool_config, "");
    let path = entry_path(&dir, &entry.id)?;
    crate::util::atomic::write(&path, serde_json::to_string_pretty(&entry)?.as_bytes())?;
    Ok(held(entry, &packs::app_settings(&state.db).await?))
}

/// The text at a link pasted into "Add zones". The app asks for it, not the page: a page may not read most sites, nor
/// an `http://` one on the user's own network.
#[tauri::command(root = "crate")]
pub async fn fetch_zone_link(url: String) -> AppResult<String> {
    crate::install_link::text_at(&url).await
}

#[tauri::command(root = "crate")]
pub async fn delete_library_entry(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let path = entry_path(&library_dir(&state), &id)?;
    if !path.exists() {
        return Err(AppError::NotFound(format!("library entry {id}")));
    }
    std::fs::remove_file(&path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_entry_never_ticks_a_secret() {
        let e = read_entry(r#"{"id":"x","name":"X","toolConfig":"{\"secrets\":[\"GITHUB_TOKEN\"],\"read_only\":true}"}"#).unwrap();
        assert_eq!(e.tool_config, r#"{"read_only":true}"#);
    }

    /// A zone from someone else's file is held to the user's rules as a pack's is; one saved from a zone here keeps its own.
    #[test]
    fn an_imported_zone_cant_loosen_the_rules_and_a_saved_one_keeps_them() {
        let file = serde_json::json!({ "id": "x", "name": "Coder", "author": "You", "source": "Saved by you", "toolsEnabled": "[\"shell_exec\"]", "runsCode": ["made up"],
            "toolConfig": "{\"shell_sandbox\":\"off\",\"read_only\":true}", "approvals": "{\"categories\":{\"shell\":true,\"web\":false}}" });
        let read = |v: &serde_json::Value| held(read_entry(&v.to_string()).unwrap(), &serde_json::Value::Null);
        let e = read(&file);
        assert_eq!((e.approvals.as_deref(), e.tool_config.as_str()), (Some(r#"{"categories":{"web":false}}"#), r#"{"read_only":true}"#));
        assert_eq!(e.runs_code, ["Zone \"Coder\" has tools that run commands on this computer",
            "Zone \"Coder\" wanted to run commands without asking, run commands outside the shell sandbox. That was left out: you can switch it on in the zone"]);

        let mut mine = file.clone();
        mine["savedHere"] = true.into();
        let e = read(&mine);
        assert_eq!((e.approvals.as_deref(), &e.tool_config, e.runs_code.len()), (mine["approvals"].as_str(), &mine["toolConfig"].as_str().unwrap().to_string(), 0));
        // Both ways an entry reaches the window go through it.
        assert_eq!(include_str!("library.rs").matches("held(entry, ").count(), 3, "list, upsert and this line");
    }

    #[test]
    fn a_library_id_cannot_name_a_path_outside_the_library() {
        let dir = std::path::Path::new("/lib");
        assert_eq!(entry_path(dir, "curated-code-reviewer").unwrap(), dir.join("curated-code-reviewer.json"));
        assert!(entry_path(dir, "6f1c2d3e-aaaa-bbbb-cccc-0123456789ab").is_ok());
        for bad in ["", "../../.claude", "a/b", "..", "a\\b", "x.json", "/etc/x"] {
            assert!(entry_path(dir, bad).is_err(), "{bad}");
        }
    }
}
