//! The main window's size and place across restarts (`restoreWindow`, on).
//!
//! tauri-plugin-window-state keeps them, in a file per profile so test
//! instances don't share one, and saves on quit and when the window goes to
//! the tray. The restore is ours, once the settings can be read: only with the
//! setting on, never full screen or minimized, and centred when the saved place
//! is on no screen now (a monitor unplugged). Floating panes are part of the
//! layout, which comes back already.

use serde::Deserialize;
use std::collections::HashMap;
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalRect, PhysicalSize};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

const MAIN: &str = "main";

fn flags() -> StateFlags {
    StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED
}

fn file_name(profile: Option<&str>) -> String {
    profile.map_or(".window-state.json".into(), |p| format!(".window-state-{p}.json"))
}

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_window_state::Builder::new()
        .with_state_flags(flags())
        .with_filename(file_name(crate::util::profile().as_deref()))
        .with_filter(|label| label == MAIN)
        .skip_initial_state(MAIN)
        .build()
}

/// The main window as the plugin last wrote it, in physical pixels.
#[derive(Deserialize)]
struct Saved {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    #[serde(default)]
    maximized: bool,
}

fn saved(app: &AppHandle) -> Option<Saved> {
    let path = app.path().app_config_dir().ok()?.join(app.filename());
    let mut all: HashMap<String, Saved> = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    all.remove(MAIN)
}

/// A window the size of a whole screen was saved in full screen: the plugin
/// records the size while in it, so quitting from there would bring it back.
fn full_screen_sized(size: PhysicalSize<u32>, screen: PhysicalSize<u32>) -> bool {
    size.width >= screen.width && size.height >= screen.height
}

/// Whether any corner of the window is on the screen.
fn on_screen(pos: PhysicalPosition<i32>, size: PhysicalSize<u32>, area: &PhysicalRect<i32, u32>) -> bool {
    let (l, t) = (area.position.x, area.position.y);
    let (r, b) = (l + area.size.width as i32, t + area.size.height as i32);
    let (w, h) = (size.width as i32, size.height as i32);
    [(pos.x, pos.y), (pos.x + w, pos.y), (pos.x, pos.y + h), (pos.x + w, pos.y + h)]
        .into_iter()
        .any(|(x, y)| x >= l && x < r && y >= t && y < b)
}

fn centred(size: PhysicalSize<u32>, area: &PhysicalRect<i32, u32>) -> PhysicalPosition<i32> {
    PhysicalPosition::new(
        area.position.x + (area.size.width as i32 - size.width as i32) / 2,
        area.position.y + (area.size.height as i32 - size.height as i32) / 2,
    )
}

/// Put the main window back where it was, before it is shown. Read from the
/// file rather than the plugin's own restore, which leaves a window whose
/// place is on no screen wherever it happens to be and brings back a size
/// saved in full screen.
pub fn restore(app: &AppHandle, on: bool) {
    let (true, Some(w), Some(s)) = (on, app.get_webview_window(MAIN), saved(app)) else { return };
    let Ok(screens) = w.available_monitors() else { return };
    let size = PhysicalSize::new(s.width, s.height);
    // Saved in full screen, or nothing worth restoring: the default size, centred.
    if s.width == 0 || s.height == 0 || screens.iter().any(|m| full_screen_sized(size, *m.size())) {
        return;
    }
    let pos = PhysicalPosition::new(s.x, s.y);
    let place = if screens.iter().any(|m| on_screen(pos, size, m.work_area())) {
        pos
    } else {
        // A monitor gone since: the middle of the main screen.
        match w.primary_monitor() {
            Ok(Some(m)) => centred(size, m.work_area()),
            _ => return,
        }
    };
    let _ = w.set_size(size);
    let _ = w.set_position(place);
    if s.maximized {
        let _ = w.maximize();
    }
}

/// Write the place down now, as quitting does (the tray is often the last a
/// window sees before a shutdown).
pub fn save(app: &AppHandle) {
    let _ = app.save_window_state(flags());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_profile_keeps_its_own_file() {
        assert_eq!(file_name(None), ".window-state.json");
        assert_eq!(file_name(Some("w3")), ".window-state-w3.json");
    }

    #[test]
    fn only_a_screen_sized_window_counts_as_full_screen() {
        let screen = PhysicalSize::new(1920, 1080);
        assert!(full_screen_sized(PhysicalSize::new(1920, 1080), screen));
        assert!(!full_screen_sized(PhysicalSize::new(1920, 1050), screen));
        assert!(!full_screen_sized(PhysicalSize::new(1280, 800), screen));
    }

    #[test]
    fn a_place_on_no_screen_is_noticed_and_centred() {
        let area = PhysicalRect { position: PhysicalPosition::new(0, 25), size: PhysicalSize::new(1920, 1000) };
        let size = PhysicalSize::new(1000, 700);
        assert!(on_screen(PhysicalPosition::new(150, 120), size, &area));
        // Only its right edge on screen still counts: it can be dragged back.
        assert!(on_screen(PhysicalPosition::new(-900, 120), size, &area));
        // A second monitor's place, unplugged.
        assert!(!on_screen(PhysicalPosition::new(3000, 2000), size, &area));
        assert_eq!(centred(size, &area), PhysicalPosition::new(460, 175));
    }
}
