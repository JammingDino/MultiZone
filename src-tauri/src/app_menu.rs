//! The macOS menu bar.
//!
//! Tauri's default menu has Close Window, Minimize, Zoom and Toggle Full Screen
//! press the window's title-bar buttons, and the main window has none
//! (`decorations: false`; its buttons are drawn by the page), so AppKit only
//! beeps: ⌘M and ⌃⌘F did nothing, nor did the four menu items. This is that
//! menu with those four calling the window directly, as the page's buttons do.
//! ⌘W stays the page's (it closes the tab in front), which hears it first.

use tauri::menu::{AboutMetadata, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Runtime};

const CLOSE: &str = "window-close";
const MINIMIZE: &str = "window-minimize";
const ZOOM: &str = "window-zoom";
const FULLSCREEN: &str = "window-fullscreen";

pub fn build<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let pkg = app.package_info();
    let about = AboutMetadata {
        name: Some(pkg.name.clone()),
        version: Some(pkg.version.to_string()),
        copyright: app.config().bundle.copyright.clone(),
        authors: app.config().bundle.publisher.clone().map(|p| vec![p]),
        ..Default::default()
    };
    let sep = || PredefinedMenuItem::separator(app);
    let item = |id: &str, text: &str, keys: &str| MenuItem::with_id(app, id, text, true, Some(keys));
    Menu::with_items(
        app,
        &[
            &Submenu::with_items(
                app,
                pkg.name.clone(),
                true,
                &[
                    &PredefinedMenuItem::about(app, None, Some(about))?,
                    &sep()?,
                    &PredefinedMenuItem::services(app, None)?,
                    &sep()?,
                    &PredefinedMenuItem::hide(app, None)?,
                    &PredefinedMenuItem::hide_others(app, None)?,
                    &sep()?,
                    &PredefinedMenuItem::quit(app, None)?,
                ],
            )?,
            &Submenu::with_items(app, "File", true, &[&item(CLOSE, "Close Window", "CmdOrCtrl+W")?])?,
            &Submenu::with_items(
                app,
                "Edit",
                true,
                &[
                    &PredefinedMenuItem::undo(app, None)?,
                    &PredefinedMenuItem::redo(app, None)?,
                    &sep()?,
                    &PredefinedMenuItem::cut(app, None)?,
                    &PredefinedMenuItem::copy(app, None)?,
                    &PredefinedMenuItem::paste(app, None)?,
                    &PredefinedMenuItem::select_all(app, None)?,
                ],
            )?,
            &Submenu::with_items(app, "View", true, &[&item(FULLSCREEN, "Toggle Full Screen", "Ctrl+Super+F")?])?,
            &Submenu::with_items(
                app,
                "Window",
                true,
                &[
                    &item(MINIMIZE, "Minimize", "CmdOrCtrl+M")?,
                    &MenuItem::with_id(app, ZOOM, "Zoom", true, None::<&str>)?,
                    &sep()?,
                    &MenuItem::with_id(app, CLOSE, "Close Window", true, None::<&str>)?,
                ],
            )?,
            &Submenu::with_items(app, "Help", true, &[])?,
        ],
    )
}

/// Acts on the window in front: the main one or the quick one.
pub fn on_event<R: Runtime>(app: &AppHandle<R>, e: MenuEvent) {
    use tauri::Manager;
    let Some(w) = app.webview_windows().into_values().find(|w| w.is_focused().unwrap_or(false)) else { return };
    let _ = match e.id().as_ref() {
        // A close the window hears as one: the main window goes to the tray.
        CLOSE => w.close(),
        MINIMIZE => w.minimize(),
        ZOOM if w.is_maximized().unwrap_or(false) => w.unmaximize(),
        ZOOM => w.maximize(),
        FULLSCREEN => w.set_fullscreen(!w.is_fullscreen().unwrap_or(false)),
        _ => Ok(()),
    };
}
