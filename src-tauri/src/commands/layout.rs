//! The main column's layout over the API (0.21.0), so a zone can see what is
//! open and rearrange it through `app_read` / `app_control`.
//!
//! The layout belongs to the window — it lives in the frontend's store and is
//! drawn by Trellis — so the backend only keeps the copy the window last
//! reported, and a change is a request the window carries out (and validates)
//! rather than a write here.

use crate::error::{AppError, AppResult};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex};
use tauri::{AppHandle, Emitter, Manager};

/// Each window's last report (layout, folded panels), by window label:
/// `main`, and the extra windows (`w-…`, docs/MULTI_WINDOW.md).
type Layouts = BTreeMap<String, (Value, Vec<String>)>;
static LAYOUTS: Mutex<Layouts> = Mutex::new(BTreeMap::new());

/// A panic under the lock leaves the reports as they were: each is one insert or remove.
fn layouts() -> std::sync::MutexGuard<'static, Layouts> {
    LAYOUTS.lock().unwrap_or_else(|p| p.into_inner())
}

pub const MAIN: &str = "main";
/// Extra windows' labels start with this; the capability lists `w-*`.
pub const PREFIX: &str = "w-";

fn label_of(window: Option<String>) -> String {
    window.map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).unwrap_or_else(|| MAIN.into())
}

/// Every tab in a layout: the strings in its groups' `tabs` lists.
fn tabs_of(v: &Value) -> Vec<String> {
    match v {
        Value::Object(m) => m
            .iter()
            .flat_map(|(k, v)| match (k.as_str(), v) {
                ("tabs", Value::Array(a)) => a.iter().filter_map(|t| t.as_str().map(String::from)).collect(),
                _ => tabs_of(v),
            })
            .collect(),
        Value::Array(a) => a.iter().flat_map(tabs_of).collect(),
        _ => vec![],
    }
}

/// The window whose last report holds `tab`.
fn holder(tab: &str) -> Option<String> {
    layouts().iter().find(|(_, (l, _))| tabs_of(l).iter().any(|t| t == tab)).map(|(k, _)| k.clone())
}

/// A layout of one pane holding `tabs`, the first in front.
fn one_pane(label: &str, tabs: &[String]) -> Value {
    let g = format!("g-{label}");
    json!({ "root": { "kind": "group", "id": g, "tabs": tabs, "active": tabs[0] }, "focused": g })
}

fn emit_show(app: &AppHandle, tab: &str, show: &str, window: &str) {
    let _ = app.emit("show-tab", json!({ "tab": tab, "show": show, "window": window }));
}

/// What the ids a tab starts with name, for whoever reads the layout without the source.
const TAB_KINDS: [(&str, &str); 5] = [
    ("chat:", "`chat:<chat id>`"),
    ("study:", "`study:set:<set id>`, `study:review:<project id>`"),
    ("plan:", "`plan:<chat id>` (a chat's plan in a tab)"),
    ("board:", "`board:<board id>` (a drawing board, GET /api/boards)"),
    ("goal:", "`goal:<goal id>` (a goal, GET /api/goals; `goal:all` is the list)"),
];

/// The `@` tabs and the workspace sections, as the window's tabLayout.ts lists
/// them (AT_TABS, WS_SECTIONS); scripts/tab-layout.test.mjs reads these lines.
const AT_TABS: [&str; 4] = ["home", "sidebar", "settings", "everything"];
const WS_SECTIONS: [&str; 9] = ["chat", "plan", "study", "terminals", "files", "context", "research", "review", "browser"];

/// What an `@` tab is, where its name doesn't say it.
fn at_tab_words(tab: &str) -> &'static str {
    match tab {
        "home" => " (the new-chat screen)",
        "sidebar" => " (the chat list)",
        "settings" => " (Settings as a tab; one at most, and while it is open, opening Settings goes to it)",
        "everything" => " (Everything: search, ask and decisions across chats, boards, memories and files, GET /api/brain)",
        _ => "",
    }
}

/// Settings' pages, as `@settings:<page>` names them (SettingsModal's TAB_IDS).
const SETTINGS_PAGES: [&str; 22] = [
    "connections", "providers", "zones", "appearance", "chat", "boards", "notifications", "agents", "approvals", "automations", "savedRuns",
    "voice", "speech", "skills", "mcp", "secrets", "knowledge", "memory", "remote", "api", "usage", "data",
];

/// Every tab id there is, made from the lists `is_tab_id` and `overlay_problem` check by.
static TABS: LazyLock<String> = LazyLock::new(|| {
    let kinds = TAB_KINDS.map(|(_, words)| words).join(", ");
    let at = AT_TABS.map(|t| format!("`@{t}`{}", at_tab_words(t))).join(", ");
    format!(
        "A tab is {kinds}, {at}, `@ws:<{}>` (a workspace section), or a file's absolute path. Four ids are overlays, \
         not tabs, opened by any `show` but close: `@replay:<chat id>` (a chat's \
         session replay), `@find:<chat id>` or `@find:<chat id>:<words>` (find in a chat: the bar \
         over that chat, on those words, the first match drawn and centred), `@projects` or `@projects:<project id>` (the projects \
         panel), and `@settings:<page>` (Settings on {}). `root` is a tree of \
         groups (a tab strip: `tabs`, `active`) and splits (`dir` row|col, `sizes` \
         summing to 1); `floating` holds windows over it, `rect` in fractions of the \
         column. `focused` is a group id.",
        WS_SECTIONS.join("|"),
        SETTINGS_PAGES.join(", ")
    )
});

/// The window reports its layout after each change, and which panels are
/// folded behind their toggles (at phone width the sidebar and the workspace
/// are drawers, so a docked one is out of sight unless its drawer is out).
#[tauri::command(root = "crate")]
pub async fn report_layout(
    app: AppHandle,
    layout: Value,
    folded: Option<Vec<String>>,
    window: Option<String>,
) -> AppResult<()> {
    let label = label_of(window);
    let extra = label != MAIN;
    // A window closed a moment ago may still report: it is not brought back.
    if extra && !layouts().contains_key(&label) {
        return Ok(());
    }
    layouts().insert(label, (layout, folded.unwrap_or_default()));
    if extra {
        windows::save(&app);
    }
    Ok(())
}

/// One window's layout (`main` unless `window` names another), and every
/// window with its tabs (and its bounds, for an extra window that is open).
#[tauri::command(root = "crate")]
pub async fn get_layout(app: AppHandle, window: Option<String>) -> AppResult<Value> {
    let label = label_of(window);
    let all = layouts().clone();
    if label != MAIN && !all.contains_key(&label) {
        return Err(AppError::NotFound(format!("window `{label}`: GET /api/layout lists the windows")));
    }
    let (layout, folded) = all.get(&label).cloned().unwrap_or((Value::Null, vec![]));
    let mut list: Vec<Value> = all
        .iter()
        .map(|(k, (l, _))| json!({ "window": k, "tabs": tabs_of(l), "bounds": windows::bounds(&app, k) }))
        .collect();
    if !all.contains_key(MAIN) {
        list.insert(0, json!({ "window": MAIN, "tabs": [], "bounds": null }));
    }
    Ok(json!({ "window": label, "layout": layout, "folded": folded, "windows": list, "tabs": *TABS }))
}

/// The window something asked of `tab` is for: the one holding it, else main. `show`: brought to the front there, as
/// POST /api/layout/show does (the native window is not raised).
pub(crate) async fn front(app: &AppHandle, tab: &str, show: bool) -> AppResult<String> {
    let label = holder(tab).unwrap_or_else(|| MAIN.into());
    if show {
        show_tab(app.clone(), tab.into(), Some("tab".into()), Some(label.clone())).await?;
    } else {
        target_takes_it(app, &label)?;
    }
    Ok(label)
}

/// A change for an extra window needs that window; one for `main` goes through `window_takes_it`.
fn target_takes_it(app: &AppHandle, label: &str) -> AppResult<()> {
    if label == MAIN {
        return window_takes_it(app);
    }
    if !layouts().contains_key(label) {
        return Err(AppError::NotFound(format!("window `{label}`: GET /api/layout lists the windows")));
    }
    Ok(())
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
#[tauri::command(root = "crate")]
pub async fn set_layout(app: AppHandle, layout: Value, window: Option<String>) -> AppResult<()> {
    if !layout.is_object() {
        return Err(AppError::Invalid("layout must be an object, as GET /api/layout returns it".into()));
    }
    let label = label_of(window);
    target_takes_it(&app, &label)?;
    let _ = app.emit("layout-set", json!({ "layout": layout, "window": label }));
    Ok(())
}

/// A tab id as the window names them; anything else would open as a file that
/// does not exist (a bare chat id did, 0.22).
fn is_tab_id(tab: &str) -> bool {
    let t = tab.trim();
    if let Some(at) = t.strip_prefix('@') {
        // The window's `isTabId`: overlays (`@replay:…`, `@projects`, `@settings:<page>`) are not tabs.
        return AT_TABS.contains(&at) || at.strip_prefix("ws:").is_some_and(|s| WS_SECTIONS.contains(&s));
    }
    // `/…` as the window takes it: on Windows `Path::is_absolute` wants a drive.
    TAB_KINDS.iter().any(|(p, _)| t.starts_with(p) && t.len() > p.len())
        || t.starts_with('/')
        || std::path::Path::new(t).is_absolute()
}

/// `@replay:<chat id>`, `@projects[:<id>]`, `@settings:<page>`: opened by `show`, never laid out.
fn is_overlay(tab: &str) -> bool {
    let t = tab.trim();
    t.starts_with("@replay") || t.starts_with("@find") || t.starts_with("@projects") || t.starts_with("@settings:")
}

/// What is wrong with an overlay id that needs an argument: `@replay` without
/// its chat, or `@settings:` on a page that doesn't exist.
fn overlay_problem(tab: &str) -> Option<String> {
    let t = tab.trim();
    let (kind, arg) = t.split_once(':').map_or((t, None), |(k, a)| (k, Some(a.trim())));
    match (kind, arg) {
        ("@replay", None | Some("")) => Some("`@replay` needs the chat: `@replay:<chat id>`".into()),
        ("@find", None | Some("")) => Some("`@find` needs the chat: `@find:<chat id>` or `@find:<chat id>:<words>`".into()),
        ("@settings", Some("schedules")) => None, // its name before it became part of Automations
        ("@settings", Some(page)) if !SETTINGS_PAGES.contains(&page) => Some(format!(
            "`{page}` is not a Settings page: `@settings:<page>` takes one of {}, or `@settings` alone for the Settings tab",
            SETTINGS_PAGES.join(", ")
        )),
        _ => None,
    }
}

/// Open, float or close one tab: `tab` (beside what is open), `beside` (a
/// pane of its own), `window` (floating over everything), `maximize` (open, its pane filling the
/// window), `restore` (that pane back to its own size) or `close`. `reopen` names no tab: it brings back the one closed last.
#[tauri::command(root = "crate")]
pub async fn show_tab(app: AppHandle, tab: String, show: Option<String>, window: Option<String>) -> AppResult<()> {
    let show = show.unwrap_or_else(|| "tab".into());
    if show == "reopen" {
        let label = label_of(window);
        target_takes_it(&app, &label)?;
        emit_show(&app, "", &show, &label);
        return Ok(());
    }
    if !matches!(show.as_str(), "tab" | "beside" | "window" | "close" | "maximize" | "restore") {
        return Err(AppError::Invalid(format!("show must be tab, beside, window, maximize, restore, reopen or close, not {show}")));
    }
    if !is_tab_id(&tab) && !is_overlay(&tab) {
        return Err(AppError::Invalid(format!("`{tab}` is not a tab. {}", *TABS)));
    }
    if let Some(problem) = overlay_problem(&tab) {
        return Err(AppError::Invalid(problem));
    }
    let label = label_of(window);
    target_takes_it(&app, &label)?;
    emit_show(&app, &tab, &show, &label);
    Ok(())
}

fn check_tabs(tabs: &[String]) -> AppResult<()> {
    if tabs.is_empty() {
        return Err(AppError::Invalid("tabs: name at least one tab to put in the window".into()));
    }
    match tabs.iter().find(|t| !is_tab_id(t)) {
        Some(bad) => Err(AppError::Invalid(format!("`{bad}` is not a tab. {}", *TABS))),
        None => Ok(()),
    }
}

/// Open a new native window holding `tabs` in one pane, taking each out of
/// the window that holds it. Answers the new window's label.
#[tauri::command(root = "crate")]
pub async fn open_window(app: AppHandle, tabs: Vec<String>) -> AppResult<String> {
    check_tabs(&tabs)?;
    let label = format!("{PREFIX}{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    for t in &tabs {
        if let Some(h) = holder(t) {
            emit_show(&app, t, "leave", &h);
        }
    }
    layouts().insert(label.clone(), (one_pane(&label, &tabs), vec![]));
    if let Err(e) = windows::create(&app, &label, None) {
        layouts().remove(&label);
        return Err(e);
    }
    windows::save(&app);
    Ok(label)
}

/// Move a tab to another window: `main`, an extra window's label, or `new`
/// (a window of its own). Answers the window it is in now.
#[tauri::command(root = "crate")]
pub async fn move_tab(app: AppHandle, tab: String, window: String) -> AppResult<String> {
    check_tabs(std::slice::from_ref(&tab))?;
    if window == "new" {
        return open_window(app, vec![tab]).await;
    }
    let to = label_of(Some(window));
    target_takes_it(&app, &to)?;
    match holder(&tab) {
        Some(h) if h == to => return Ok(to),
        Some(h) => emit_show(&app, &tab, "leave", &h),
        None => {}
    }
    emit_show(&app, &tab, "tab", &to);
    Ok(to)
}

/// Close an extra window; its tabs go back to the main window.
#[tauri::command(root = "crate")]
pub async fn close_window(app: AppHandle, window: String) -> AppResult<()> {
    let label = label_of(Some(window));
    if label == MAIN {
        return Err(AppError::Invalid("the main window is not closed this way: PATCH /api/window, or quit".into()));
    }
    target_takes_it(&app, &label)?;
    windows::return_tabs(&app, &label);
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.destroy();
    }
    Ok(())
}

/// The extra windows as native windows: made, remembered with their bounds
/// in `windows.json`, brought back at launch. Desktop only; the phone has one.
pub mod windows {
    use super::*;

    fn file(app: &AppHandle) -> Option<std::path::PathBuf> {
        crate::util::data_dir(app).ok().map(|d| d.join("windows.json"))
    }

    /// Logical x, y, width, height of an open window.
    pub fn bounds(app: &AppHandle, label: &str) -> Value {
        let Some(w) = app.get_webview_window(label) else { return Value::Null };
        let s = w.scale_factor().unwrap_or(1.0);
        match (w.outer_position(), w.inner_size()) {
            (Ok(p), Ok(z)) => {
                let (p, z) = (p.to_logical::<f64>(s), z.to_logical::<f64>(s));
                json!({ "x": p.x, "y": p.y, "width": z.width, "height": z.height })
            }
            _ => Value::Null,
        }
    }

    /// Write the extra windows: label, bounds, layout.
    pub fn save(app: &AppHandle) {
        let Some(path) = file(app) else { return };
        let all = layouts().clone();
        let list: Vec<Value> = all
            .iter()
            .filter(|(k, _)| k.as_str() != MAIN)
            .map(|(k, (l, _))| json!({ "window": k, "bounds": bounds(app, k), "layout": l }))
            .collect();
        let _ = crate::util::atomic::write(&path, &serde_json::to_vec_pretty(&list).unwrap_or_default());
    }

    static QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    pub fn quitting() {
        QUITTING.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// The window is going: forget it and give its tabs to the main window.
    /// Not while quitting: then the windows are kept for the next launch.
    pub fn return_tabs(app: &AppHandle, label: &str) {
        if QUITTING.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let Some((layout, _)) = layouts().remove(label) else { return };
        save(app);
        for t in tabs_of(&layout).into_iter().filter(|t| t != "@home") {
            emit_show(app, &t, "tab", MAIN);
        }
    }

    #[cfg(desktop)]
    pub fn create(app: &AppHandle, label: &str, bounds: Option<&Value>) -> AppResult<()> {
        use tauri::{WebviewUrl, WebviewWindowBuilder};
        let n = |k: &str| bounds.and_then(|b| b[k].as_f64());
        let mut b = WebviewWindowBuilder::new(app, label, WebviewUrl::App(format!("index.html?window={label}").into()))
            .title("MultiZone")
            .inner_size(n("width").unwrap_or(900.0), n("height").unwrap_or(640.0))
            .min_inner_size(480.0, 360.0)
            .decorations(false)
            .transparent(true)
            .visible(false)
            .enable_clipboard_access()
            .disable_drag_drop_handler();
        if let (Some(x), Some(y)) = (n("x"), n("y")) {
            b = b.position(x, y);
        }
        let w = b.build().map_err(|e| AppError::Other(format!("the new window: {e}")))?;
        crate::reveal::veil(&w);
        crate::reveal::hold_browser_keys(&w);
        let _ = w.show();
        let _ = w.set_focus();
        Ok(())
    }

    #[cfg(not(desktop))]
    pub fn create(_: &AppHandle, _: &str, _: Option<&Value>) -> AppResult<()> {
        Err(AppError::Invalid("more windows are a desktop feature; the phone has one".into()))
    }

    /// Bring back the windows open at the last quit, where they were.
    pub fn restore(app: &AppHandle) {
        let Some(saved) = file(app).and_then(|p| std::fs::read(p).ok()) else { return };
        let list: Vec<Value> = serde_json::from_slice(&saved).unwrap_or_default();
        for w in list {
            let Some(label) = w["window"].as_str().filter(|l| l.starts_with(PREFIX)) else { continue };
            layouts().insert(label.into(), (w["layout"].clone(), vec![]));
            if create(app, label, Some(&w["bounds"])).is_err() {
                layouts().remove(label);
            }
        }
    }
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
        super::layouts().insert("main".into(), (layout.clone(), vec!["workspace".into()]));
        let (got, folded) = super::layouts()["main"].clone();
        assert_eq!(got, layout);
        assert_eq!(folded, vec!["workspace".to_string()]);
    }

    #[test]
    fn a_layouts_tabs_and_the_window_holding_one() {
        let l = serde_json::json!({ "focused": "g1", "root": { "kind": "split", "children": [
            { "kind": "group", "id": "g1", "tabs": ["chat:a", "@home"] },
            { "kind": "group", "id": "g2", "tabs": ["/x.md"] } ] },
            "floating": [{ "group": { "kind": "group", "id": "g3", "tabs": ["chat:b"] } }] });
        // Keys in name order: the floating windows before the tiles.
        assert_eq!(super::tabs_of(&l), ["chat:b", "chat:a", "@home", "/x.md"]);
        super::layouts().insert("w-test1".into(), (l, vec![]));
        assert_eq!(super::holder("chat:b").as_deref(), Some("w-test1"));
        assert_eq!(super::holder("chat:nowhere"), None);
        let one = super::one_pane("w-x", &["chat:c".into(), "/y".into()]);
        assert_eq!(super::tabs_of(&one), ["chat:c", "/y"]);
        assert_eq!(one["root"]["active"], "chat:c");
        assert!(super::check_tabs(&[]).is_err());
        assert!(super::check_tabs(&["nope".into()]).is_err());
        assert_eq!(super::label_of(Some(" ".into())), "main");
    }

    #[test]
    fn a_bare_id_is_not_a_tab() {
        for ok in ["chat:abc", "@settings", "@ws:files", "@ws:research", "study:set:1", "plan:abc", "/Users/a/b.md"] {
            assert!(super::is_tab_id(ok), "{ok}");
        }
        for bad in ["", "6be3e7ff-1984", "chat:", "notes.md", "@replay:abc", "@settings:colours", "@projects", "@ws:nope", "@x"] {
            assert!(!super::is_tab_id(bad), "{bad}");
        }
        for overlay in ["@replay:abc", "@find:abc", "@find:abc:some words", "@projects", "@projects:p1", "@settings:zones"] {
            assert!(super::is_overlay(overlay), "{overlay}");
        }
    }

    #[test]
    fn an_overlay_needs_its_argument() {
        use super::overlay_problem as p;
        for ok in ["@replay:abc", "@settings", "@settings:zones", "@settings:schedules", "@settings:savedRuns", "@projects", "@projects:p1", "@home"] {
            assert!(p(ok).is_none(), "{ok}");
        }
        assert!(p("@replay").unwrap().contains("@replay:<chat id>"));
        assert!(p("@replay:").is_some());
        assert!(p("@find:abc:words").is_none());
        assert!(p("@find").unwrap().contains("@find:<chat id>"));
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

    /// GET /api/layout's words come from the lists the check reads, so neither knows a tab the other doesn't.
    #[test]
    fn the_words_name_every_tab_the_check_accepts() {
        let words = super::TABS.as_str();
        for (kind, how) in super::TAB_KINDS {
            assert!(how.starts_with(&format!("`{kind}")) && words.contains(how), "{kind}");
        }
        for t in super::AT_TABS {
            assert!(super::is_tab_id(&format!("@{t}")) && words.contains(&format!("`@{t}`")), "{t}");
        }
        assert!(words.contains("goal:<goal id>") && words.contains("|browser>") && words.contains("connections, providers") && words.contains("boards, notifications") && words.contains("usage, data)"), "{words}");
    }

    #[test]
    fn a_panic_under_the_lock_does_not_lose_the_layouts() {
        let _ = std::thread::spawn(|| {
            let _held = super::layouts();
            panic!("on purpose");
        })
        .join();
        super::layouts().insert("w-after".into(), (super::one_pane("w-after", &["chat:z".into()]), vec![]));
        assert_eq!(super::holder("chat:z").as_deref(), Some("w-after"));
    }
}
