//! Folder triggers: a debounced watch on each enabled folder trigger's folder.
//!
//! The debouncer only says "this path changed", so created vs changed is told
//! from a list of the files that were there: a path not on it is new. A run's
//! own writes into its folder would fire it again, so events that arrive while
//! a run of the same trigger is going don't fire it. A new file the file tools
//! didn't write is recorded as skipped, so one dropped in mid-run isn't lost
//! without a word. shortcut: one a run's shell command wrote is listed too.

use crate::state::AppState;
use globset::{Glob, GlobSet, GlobSetBuilder};
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebounceEventResult, Debouncer};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Manager};

fn watchers() -> &'static Mutex<HashMap<String, Debouncer<RecommendedWatcher>>> {
    static W: OnceLock<Mutex<HashMap<String, Debouncer<RecommendedWatcher>>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

fn globs(patterns: &[String]) -> GlobSet {
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        if let Ok(g) = Glob::new(p) {
            b.add(g);
        }
    }
    b.build().unwrap_or_else(|_| GlobSet::empty())
}

/// Does a file match? Patterns are tried against the name and the path below the folder.
pub fn wanted(set: &GlobSet, root: &Path, path: &Path) -> bool {
    let name = path.file_name().map(PathBuf::from).unwrap_or_default();
    let rel = path.strip_prefix(root).unwrap_or(path);
    let hidden = rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
    !hidden && (set.is_match(&name) || set.is_match(rel))
}

fn list_files(root: &Path, recursive: bool) -> HashSet<PathBuf> {
    let mut out = HashSet::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(d) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if recursive && out.len() < 100_000 {
                    dirs.push(p);
                }
            } else {
                out.insert(p);
            }
        }
    }
    out
}

/// Rebuild the watches from the triggers table. Called at start and after any change to triggers.
pub async fn sync(app: &AppHandle) {
    let db = app.state::<AppState>().db.clone();
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, config FROM triggers WHERE enabled = 1 AND kind = 'folder'")
        .fetch_all(&db)
        .await
        .unwrap_or_default();
    let mut map = HashMap::new();
    for (id, config) in rows {
        let c: serde_json::Value = serde_json::from_str(&config).unwrap_or_default();
        match watch(app, &id, &c) {
            Ok(d) => {
                map.insert(id, d);
            }
            Err(e) => {
                tracing::warn!("folder trigger {id}: {e}");
                let _ = sqlx::query("UPDATE triggers SET last_error = ?1 WHERE id = ?2").bind(&e).bind(&id).execute(&db).await;
            }
        }
    }
    // Dropping the old debouncers ends their watches.
    if let Ok(mut w) = watchers().lock() {
        *w = map;
    }
}

fn watch(app: &AppHandle, id: &str, c: &serde_json::Value) -> Result<Debouncer<RecommendedWatcher>, String> {
    let root = PathBuf::from(c["path"].as_str().unwrap_or(""));
    let root = root.canonicalize().map_err(|e| format!("can't watch {}: {e}", root.display()))?;
    let recursive = c["recursive"].as_bool().unwrap_or(false);
    let patterns: Vec<String> = serde_json::from_value(c["globs"].clone()).unwrap_or_else(|_| vec!["*".into()]);
    let set = globs(&patterns);
    let events: Vec<String> = serde_json::from_value(c["events"].clone()).unwrap_or_default();
    let (on_create, on_change) = (events.is_empty() || events.iter().any(|e| e == "created"), events.is_empty() || events.iter().any(|e| e == "changed"));
    let debounce = Duration::from_millis(c["debounceMs"].as_u64().unwrap_or(2000));
    let started = std::time::Instant::now();
    let known = Arc::new(Mutex::new(list_files(&root, recursive)));
    let mut missed: HashSet<PathBuf> = HashSet::new();
    let (app, id, base) = (app.clone(), id.to_string(), root.clone());
    let mut debouncer = new_debouncer(debounce, move |res: DebounceEventResult| {
        let Ok(events) = res else { return };
        let mut paths: Vec<PathBuf> = events.into_iter().map(|e| e.path).collect();
        paths.sort();
        paths.dedup();
        for path in paths {
            if !path.is_file() || (!recursive && path.parent() != Some(base.as_path())) || !wanted(&set, &base, &path) {
                continue;
            }
            // One let go by mid-run is still new the next time it is saved.
            let created = known.lock().map(|mut k| k.insert(path.clone())).unwrap_or(false) || missed.contains(&path);
            if (created && !on_create) || (!created && !on_change) {
                continue;
            }
            let busy = super::busy(&id);
            if busy && (!created || !crate::tools::filesystem::writers_since(&path, started).is_empty()) {
                continue;
            }
            if !busy {
                missed.remove(&path);
            } else if !missed.insert(path.clone()) {
                continue; // said already
            }
            let what = if created { "created" } else { "changed" };
            let event = json!({
                "path": path.to_string_lossy(),
                "name": path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                "folder": base.to_string_lossy(),
                "change": what,
            });
            let source = format!("a file was {what}: {}", path.display());
            let (app, id) = (app.clone(), id.clone());
            tauri::async_runtime::spawn(async move {
                match busy {
                    true => super::skip(&app, &id, source, event, "Skipped: the file came while this automation was already running, which never sets itself off. Save the file again to run it.").await,
                    false => drop(super::fire(&app, &id, source, event, false).await),
                }
            });
        }
    })
    .map_err(|e| e.to_string())?;
    debouncer
        .watcher()
        .watch(&root, if recursive { RecursiveMode::Recursive } else { RecursiveMode::NonRecursive })
        .map_err(|e| format!("can't watch {}: {e}", root.display()))?;
    Ok(debouncer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_names_and_skip_hidden_files() {
        let root = Path::new("/scans");
        let set = globs(&["*.pdf".into(), "in/**/*.png".into()]);
        assert!(wanted(&set, root, Path::new("/scans/a.pdf")));
        assert!(wanted(&set, root, Path::new("/scans/in/x/b.png")));
        assert!(!wanted(&set, root, Path::new("/scans/a.txt")));
        assert!(!wanted(&set, root, Path::new("/scans/.a.pdf")), "editor temp files");
    }
}
