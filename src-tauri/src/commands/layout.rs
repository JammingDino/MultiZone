//! The main column's layout over the API (0.21.0), so a zone can see what is
//! open and rearrange it through `app_read` / `app_control`.
//!
//! The layout belongs to the window — it lives in the frontend's store and is
//! drawn by Trellis — so the backend only keeps the copy the window last
//! reported, and a change is a request the window carries out (and validates)
//! rather than a write here.

use crate::error::{AppError, AppResult};
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

// ponytail: one copy for the one window; per-window copies if there are ever several.
static LAST: Mutex<Option<(Value, Vec<String>)>> = Mutex::new(None);

/// What a tab id names, for whoever reads the layout without the source.
const TABS: &str = "A tab is `chat:<chat id>`, `@home` (the new-chat screen), `@settings` (Settings \
                    as a tab; one at most, and while it is open, opening Settings goes to it), \
                    `@sidebar` (the chat list), `@ws:<files|plan|chat|terminals|context|study|research|review>` \
                    (a workspace section), `study:set:<set id>`, \
                    `study:review:<project id>`, `plan:<chat id>` (a chat's plan in a tab), `board:<board id>` (a drawing board, GET /api/boards), or a file's absolute path. Three ids are overlays, \
                    not tabs, opened by any `show` but close: `@replay:<chat id>` (a chat's \
                    session replay), `@projects` or `@projects:<project id>` (the projects \
                    panel), and `@settings:<page>` (Settings on providers, zones, appearance, \
                    chat, notifications, agents, approvals, schedules, savedRuns, voice, speech, \
                    skills, mcp, knowledge, memory, remote, api or data). `root` is a tree of \
                    groups (a tab strip: `tabs`, `active`) and splits (`dir` row|col, `sizes` \
                    summing to 1); `floating` holds windows over it, `rect` in fractions of the \
                    column. `focused` is a group id.";

/// The window reports its layout after each change, and which panels are
/// folded behind their toggles (at phone width the sidebar and the workspace
/// are drawers, so a docked one is out of sight unless its drawer is out).
#[tauri::command]
pub async fn report_layout(layout: Value, folded: Option<Vec<String>>) -> AppResult<()> {
    *LAST.lock().unwrap() = Some((layout, folded.unwrap_or_default()));
    Ok(())
}

#[tauri::command]
pub async fn get_layout() -> AppResult<Value> {
    let last = LAST.lock().unwrap().clone();
    let (layout, folded) = last.map_or((Value::Null, vec![]), |(l, f)| (l, f));
    Ok(json!({ "layout": layout, "folded": folded, "tabs": TABS }))
}

/// A layout change is a request to a window, and nothing keeps it for later: with
/// the app window hidden or closed and no browser tab or phone on the event
/// stream, it would be dropped while the route said 204.
pub(crate) fn window_takes_it(app: &AppHandle) -> AppResult<()> {
    let visible = app.get_webview_window("main").and_then(|w| w.is_visible().ok()).unwrap_or(false);
    refuse_unless(visible || crate::api::events::clients() > 0)
}

fn refuse_unless(open: bool) -> AppResult<()> {
    if open {
        Ok(())
    } else {
        Err(AppError::Conflict(
            "no window is open to apply this: show the app window or open it in a browser tab, then ask again".into(),
        ))
    }
}

/// Replace the whole layout. The window checks its shape and ignores one it
/// cannot trust, as it does a stored layout at launch.
#[tauri::command]
pub async fn set_layout(app: AppHandle, layout: Value) -> AppResult<()> {
    if !layout.is_object() {
        return Err(AppError::Invalid("layout must be an object, as GET /api/layout returns it".into()));
    }
    window_takes_it(&app)?;
    let _ = app.emit("layout-set", json!({ "layout": layout }));
    Ok(())
}

/// The `@` tabs and the workspace sections, as the window's tabLayout.ts lists
/// them (AT_TABS, WS_SECTIONS); scripts/tab-layout.test.mjs reads these lines.
const AT_TABS: [&str; 3] = ["home", "sidebar", "settings"];
const WS_SECTIONS: [&str; 8] = ["chat", "plan", "study", "terminals", "files", "context", "research", "review"];

/// A tab id as the window names them; anything else would open as a file that
/// does not exist (a bare chat id did, 0.22).
fn is_tab_id(tab: &str) -> bool {
    let t = tab.trim();
    if let Some(at) = t.strip_prefix('@') {
        // The window's `isTabId`: overlays (`@replay:…`, `@projects`, `@settings:<page>`) are not tabs.
        return AT_TABS.contains(&at) || at.strip_prefix("ws:").is_some_and(|s| WS_SECTIONS.contains(&s));
    }
    // `/…` as the window takes it: on Windows `Path::is_absolute` wants a drive.
    ["chat:", "study:", "plan:", "board:"].iter().any(|p| t.starts_with(p) && t.len() > p.len())
        || t.starts_with('/')
        || std::path::Path::new(t).is_absolute()
}

/// `@replay:<chat id>`, `@projects[:<id>]`, `@settings:<page>`: opened by `show`, never laid out.
fn is_overlay(tab: &str) -> bool {
    let t = tab.trim();
    t.starts_with("@replay") || t.starts_with("@projects") || t.starts_with("@settings:")
}

/// Settings' pages, as `@settings:<page>` names them (SettingsModal's TAB_IDS).
const SETTINGS_PAGES: [&str; 19] = [
    "providers", "zones", "appearance", "chat", "notifications", "agents", "approvals", "schedules", "savedRuns",
    "voice", "speech", "skills", "mcp", "knowledge", "memory", "remote", "api", "usage", "data",
];

/// What is wrong with an overlay id that needs an argument: `@replay` without
/// its chat, or `@settings:` on a page that doesn't exist.
fn overlay_problem(tab: &str) -> Option<String> {
    let t = tab.trim();
    let (kind, arg) = t.split_once(':').map_or((t, None), |(k, a)| (k, Some(a.trim())));
    match (kind, arg) {
        ("@replay", None | Some("")) => Some("`@replay` needs the chat: `@replay:<chat id>`".into()),
        ("@settings", Some(page)) if !SETTINGS_PAGES.contains(&page) => Some(format!(
            "`{page}` is not a Settings page: `@settings:<page>` takes one of {}, or `@settings` alone for the Settings tab",
            SETTINGS_PAGES.join(", ")
        )),
        _ => None,
    }
}

/// Open, float or close one tab: `tab` (beside what is open), `beside` (a
/// pane of its own), `window` (floating over everything) or `close`.
#[tauri::command]
pub async fn show_tab(app: AppHandle, tab: String, show: Option<String>) -> AppResult<()> {
    let show = show.unwrap_or_else(|| "tab".into());
    if !matches!(show.as_str(), "tab" | "beside" | "window" | "close") {
        return Err(AppError::Invalid(format!("show must be tab, beside, window or close, not {show}")));
    }
    if !is_tab_id(&tab) && !is_overlay(&tab) {
        return Err(AppError::Invalid(format!("`{tab}` is not a tab. {TABS}")));
    }
    if let Some(problem) = overlay_problem(&tab) {
        return Err(AppError::Invalid(problem));
    }
    window_takes_it(&app)?;
    let _ = app.emit("show-tab", json!({ "tab": tab, "show": show }));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_change_with_no_window_to_take_it_is_refused_as_a_conflict() {
        assert!(super::refuse_unless(true).is_ok());
        let e = super::refuse_unless(false).unwrap_err();
        assert!(matches!(e, crate::error::AppError::Conflict(_)));
        assert!(e.to_string().starts_with("no window is open to apply this"));
    }

    /// GET /api/layout says which panels are folded behind their toggles.
    #[tokio::test]
    async fn the_layout_says_which_panels_are_folded() {
        let layout = serde_json::json!({ "focused": "g", "root": {} });
        super::report_layout(layout.clone(), Some(vec!["workspace".into()])).await.unwrap();
        let got = super::get_layout().await.unwrap();
        assert_eq!(got["layout"], layout);
        assert_eq!(got["folded"], serde_json::json!(["workspace"]));
        // An older window that reports no list reads as nothing folded.
        super::report_layout(layout, None).await.unwrap();
        assert_eq!(super::get_layout().await.unwrap()["folded"], serde_json::json!([]));
    }

    #[test]
    fn a_bare_id_is_not_a_tab() {
        for ok in ["chat:abc", "@settings", "@ws:files", "@ws:research", "study:set:1", "plan:abc", "/Users/a/b.md"] {
            assert!(super::is_tab_id(ok), "{ok}");
        }
        for bad in ["", "6be3e7ff-1984", "chat:", "notes.md", "@replay:abc", "@settings:colours", "@projects", "@ws:nope", "@x"] {
            assert!(!super::is_tab_id(bad), "{bad}");
        }
        for overlay in ["@replay:abc", "@projects", "@projects:p1", "@settings:zones"] {
            assert!(super::is_overlay(overlay), "{overlay}");
        }
    }

    #[test]
    fn an_overlay_needs_its_argument() {
        use super::overlay_problem as p;
        for ok in ["@replay:abc", "@settings", "@settings:zones", "@settings:savedRuns", "@projects", "@projects:p1", "@home"] {
            assert!(p(ok).is_none(), "{ok}");
        }
        assert!(p("@replay").unwrap().contains("@replay:<chat id>"));
        assert!(p("@replay:").is_some());
        let bad = p("@settings:colours").unwrap();
        assert!(bad.contains("`colours` is not a Settings page") && bad.contains("appearance"), "{bad}");
        assert!(p("@settings:").is_some());
    }

    /// The pages here are the window's: SettingsModal's TAB_IDS, in its order.
    #[test]
    fn the_settings_pages_are_the_windows() {
        let src = include_str!("../../../src/components/Settings/SettingsModal.tsx");
        let line = src.lines().find(|l| l.starts_with("const TAB_IDS")).expect("TAB_IDS in SettingsModal.tsx");
        let ids: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        assert_eq!(ids, super::SETTINGS_PAGES);
    }
}
