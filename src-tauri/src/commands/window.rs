//! The desktop window itself over the API: where it is, how big, which
//! display it is on, and whether it is maximised, full screen, minimised, on
//! top or focused — so an agent can arrange the window as well as what is in
//! it (`/api/layout`). Logical pixels throughout, the units the OS's display
//! settings use.
//!
//! Nothing here is remembered: the window opens where it always has, and a
//! change lasts until the user moves it or the app restarts.

use crate::error::{AppError, AppResult};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, WebviewWindow};
#[cfg(desktop)]
use tauri::{LogicalPosition, LogicalSize};

/// A rectangle in logical pixels: x, y, width, height.
type Rect = (f64, f64, f64, f64);

fn main_window(app: &AppHandle) -> AppResult<WebviewWindow> {
    app.get_webview_window("main")
        .ok_or_else(|| AppError::NotFound("the app window: MultiZone is running without one".into()))
}

fn os(e: tauri::Error) -> AppError {
    AppError::Other(format!("the window: {e}"))
}

fn monitors(w: &WebviewWindow) -> AppResult<Vec<(Option<String>, Rect, f64)>> {
    Ok(w.available_monitors()
        .map_err(os)?
        .iter()
        .map(|m| {
            let s = m.scale_factor();
            let p = m.position().to_logical::<f64>(s);
            let z = m.size().to_logical::<f64>(s);
            (m.name().cloned(), (p.x, p.y, z.width, z.height), s)
        })
        .collect())
}

fn rect(w: &WebviewWindow) -> AppResult<Rect> {
    let s = w.scale_factor().map_err(os)?;
    let p = w.outer_position().map_err(os)?.to_logical::<f64>(s);
    let z = w.outer_size().map_err(os)?.to_logical::<f64>(s);
    Ok((p.x, p.y, z.width, z.height))
}

fn state(w: &WebviewWindow) -> AppResult<Value> {
    let (x, y, width, height) = rect(w)?;
    let current = w.current_monitor().map_err(os)?.and_then(|m| m.name().cloned());
    let displays: Vec<Value> = monitors(w)?
        .into_iter()
        .map(|(name, (x, y, width, height), scale)| {
            json!({ "name": name, "x": x, "y": y, "width": width, "height": height, "scaleFactor": scale })
        })
        .collect();
    Ok(json!({
        "x": x, "y": y, "width": width, "height": height,
        "maximized": w.is_maximized().map_err(os)?,
        "fullscreen": w.is_fullscreen().map_err(os)?,
        "minimized": w.is_minimized().map_err(os)?,
        "alwaysOnTop": w.is_always_on_top().map_err(os)?,
        "focused": w.is_focused().map_err(os)?,
        "visible": w.is_visible().map_err(os)?,
        "monitor": current,
        "monitors": displays,
    }))
}

#[cfg(desktop)]
/// Whether the window's title bar would be on a display, so it can still be
/// grabbed: at least 100 by 20 of its top 40 pixels on one of them. With no
/// displays reported there is nothing to check against.
fn reachable((x, y, w, _): Rect, displays: &[Rect]) -> bool {
    displays.is_empty()
        || displays.iter().any(|&(mx, my, mw, mh)| {
            let across = (x + w).min(mx + mw) - x.max(mx);
            let down = (y + 40.0).min(my + mh) - y.max(my);
            across >= 100.0 && down >= 20.0
        })
}

#[cfg(desktop)]
/// Take the blur off a see-through window. Tauri 2.11's `clearEffects` does
/// this on Windows only, so on macOS a blur turned off, or a window made solid
/// again, kept its vibrancy view until restart (5 Dec).
#[tauri::command(root = "crate")]
pub async fn clear_window_effects(app: AppHandle) -> AppResult<()> {
    let window = main_window(&app)?;
    #[cfg(target_os = "macos")]
    {
        let w = window.clone();
        window.run_on_main_thread(move || {
            let _ = window_vibrancy::clear_vibrancy(&w);
        })
        .map_err(|e| AppError::Other(e.to_string()))?;
    }
    #[cfg(not(target_os = "macos"))]
    window.set_effects(None).map_err(|e| AppError::Other(e.to_string()))?;
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn get_window(app: AppHandle) -> AppResult<Value> {
    state(&main_window(&app)?)
}

#[cfg(desktop)]
/// Apply a patch: `x`/`y` and `width`/`height` (either of a pair keeps the
/// other as it is), and `maximized`, `fullscreen`, `minimized`, `alwaysOnTop`
/// as booleans; `focus: true` brings it up from the tray or the Dock and to
/// the front. Returns the window once it has settled (animations included, at
/// most about three seconds).
#[tauri::command(root = "crate")]
pub async fn set_window(app: AppHandle, patch: Value) -> AppResult<Value> {
    let Some(patch) = patch.as_object() else {
        return Err(AppError::Invalid("the body must be an object, e.g. {\"x\": 40, \"y\": 40}".into()));
    };
    const KEYS: [&str; 10] = ["x", "y", "width", "height", "maximized", "fullscreen", "minimized", "alwaysOnTop", "focus", "visible"];
    if let Some(k) = patch.keys().find(|k| !KEYS.contains(&k.as_str())) {
        return Err(AppError::Invalid(format!("unknown field `{k}`; the fields are {}", KEYS.join(", "))));
    }
    let num = |k: &str| -> AppResult<Option<f64>> {
        match patch.get(k) {
            None => Ok(None),
            Some(v) => match v.as_f64() {
                Some(n) if n.is_finite() && (matches!(k, "x" | "y") || n > 0.0) => Ok(Some(n)),
                _ => Err(AppError::Invalid(format!("`{k}` must be a number{}", if matches!(k, "x" | "y") { "" } else { " above 0" }))),
            },
        }
    };
    let flag = |k: &str| -> AppResult<Option<bool>> {
        match patch.get(k) {
            None => Ok(None),
            Some(v) => v.as_bool().map(Some).ok_or_else(|| AppError::Invalid(format!("`{k}` must be true or false"))),
        }
    };
    let (x, y, width, height) = (num("x")?, num("y")?, num("width")?, num("height")?);
    let w = main_window(&app)?;
    let moving = x.is_some() || y.is_some();
    let sizing = width.is_some() || height.is_some();

    let mut animated = false;
    if moving || sizing {
        let (cx, cy, cw, ch) = rect(&w)?;
        let target = (x.unwrap_or(cx), y.unwrap_or(cy), width.unwrap_or(cw), height.unwrap_or(ch));
        let displays: Vec<Rect> = monitors(&w)?.into_iter().map(|(_, r, _)| r).collect();
        if !reachable(target, &displays) {
            return Err(AppError::Invalid(format!(
                "that would put the window's title bar off every display, where nobody could move it back; \
                 the displays are {displays:?} (x, y, width, height)"
            )));
        }
        // A maximised or full-screen window ignores a new frame until it is a normal one again.
        if w.is_fullscreen().map_err(os)? {
            w.set_fullscreen(false).map_err(os)?;
            // macOS drops a new frame set while the window is still leaving
            // full screen, and puts back the one it had before.
            settle(&w, &[("fullscreen", false)], true).await?;
            animated = true;
        }
        if w.is_maximized().map_err(os)? {
            w.unmaximize().map_err(os)?;
        }
        if sizing {
            w.set_size(LogicalSize::new(target.2, target.3)).map_err(os)?;
        }
        if moving {
            w.set_position(LogicalPosition::new(target.0, target.1)).map_err(os)?;
        }
    }
    if let Some(on) = flag("alwaysOnTop")? {
        w.set_always_on_top(on).map_err(os)?;
    }
    if let Some(on) = flag("maximized")? {
        if on { w.maximize() } else { w.unmaximize() }.map_err(os)?;
    }
    if let Some(on) = flag("fullscreen")? {
        w.set_fullscreen(on).map_err(os)?;
    }
    if let Some(on) = flag("minimized")? {
        if on { w.minimize() } else { w.unminimize() }.map_err(os)?;
    }
    // The menu's Close Window and the tray's "Open app window", for a caller
    // with no menu or tray to reach: hidden goes to the tray, never quits.
    let visible = flag("visible")?;
    if flag("focus")? == Some(true) || visible == Some(true) {
        #[cfg(desktop)]
        crate::tray::show_main(&app);
    }
    if visible == Some(false) {
        #[cfg(desktop)]
        crate::tray::hide_main(&app);
    }
    // Minimising, maximising and full screen are animated (on macOS, over a
    // second); read straight away, the window still said what it was before,
    // and its frame was still on its way. Wait, up to two seconds, for the
    // flags asked for and a frame that has stopped moving.
    let asked: Vec<(&str, bool)> = ["maximized", "fullscreen", "minimized"]
        .into_iter()
        .filter_map(|k| patch.get(k).and_then(Value::as_bool).map(|on| (k, on)))
        .collect();
    settle(&w, &asked, animated || !asked.is_empty()).await
}

/// How long a frame must hold to count as arrived. Leaving full screen on
/// macOS reports a stand-in frame, unchanged, for about 450 ms first.
const QUIET_READS: usize = 15; // 50 ms apart: 700 ms

#[cfg(desktop)]
/// The window once it reads as `asked` and, when `animated`, its frame has
/// stopped moving; at most about three seconds, then as it is.
async fn settle(w: &WebviewWindow, asked: &[(&str, bool)], animated: bool) -> AppResult<Value> {
    let mut now = state(w)?;
    let mut frames = vec![frame(&now)];
    for _ in 0..60 {
        if settled(asked, &now) && (!animated || still(&frames, QUIET_READS)) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        now = state(w)?;
        frames.push(frame(&now));
    }
    Ok(now)
}

#[cfg(desktop)]
fn frame(state: &Value) -> [Option<f64>; 4] {
    ["x", "y", "width", "height"].map(|k| state.get(k).and_then(Value::as_f64))
}

#[cfg(desktop)]
/// The last `n` reads agree: the frame has stopped moving.
fn still(frames: &[[Option<f64>; 4]], n: usize) -> bool {
    frames.len() >= n && frames[frames.len() - n..].windows(2).all(|p| p[0] == p[1])
}

#[cfg(desktop)]
/// Whether the window reads as the patch asked for each of its flags.
fn settled(asked: &[(&str, bool)], state: &Value) -> bool {
    asked.iter().all(|(k, on)| state.get(*k).and_then(Value::as_bool) == Some(*on))
}

// A phone's window is the whole screen (docs/PHONE_STANDALONE.md).
#[cfg(mobile)]
#[tauri::command(root = "crate")]
pub async fn clear_window_effects(_app: AppHandle) -> AppResult<()> {
    Ok(())
}
#[cfg(mobile)]
#[tauri::command(root = "crate")]
pub async fn set_window(_app: AppHandle, _patch: Value) -> AppResult<Value> {
    Err(AppError::Invalid("a phone's window is the whole screen: it can't be moved, resized or hidden".into()))
}

#[cfg(test)]
mod tests {
    use super::{reachable, settled, still};

    #[test]
    fn a_frame_is_still_once_enough_reads_agree() {
        let at = |h: f64| [Some(320.0), Some(68.0), Some(1280.0), Some(h)];
        assert!(!still(&[at(800.0)], 3), "one read proves nothing");
        assert!(!still(&[at(828.0), at(812.0), at(800.0)], 3), "still moving");
        assert!(still(&[at(828.0), at(800.0), at(800.0), at(800.0)], 3));
        // Leaving full screen: a stand-in frame holds for ~450 ms (9 reads), then the real one.
        let mut leaving = vec![at(828.0); 9];
        assert!(!still(&leaving, super::QUIET_READS), "the stand-in does not hold long enough to pass");
        leaving.extend(vec![at(800.0); super::QUIET_READS]);
        assert!(still(&leaving, super::QUIET_READS));
    }

    #[test]
    fn the_answer_waits_for_the_flags_the_patch_asked_for() {
        let before = serde_json::json!({ "minimized": false, "maximized": false, "fullscreen": false });
        let after = serde_json::json!({ "minimized": true, "maximized": false, "fullscreen": false });
        assert!(!settled(&[("minimized", true)], &before));
        assert!(settled(&[("minimized", true)], &after));
        assert!(settled(&[], &before), "a move or a resize waits for nothing");
        assert!(!settled(&[("minimized", true), ("fullscreen", true)], &after));
    }

    #[test]
    fn a_window_is_only_moved_where_its_title_bar_can_be_grabbed() {
        let main = (0.0, 0.0, 1920.0, 1080.0);
        let right = (1920.0, 0.0, 2560.0, 1440.0);
        assert!(reachable((100.0, 100.0, 1280.0, 800.0), &[main]));
        assert!(reachable((1800.0, 50.0, 1280.0, 800.0), &[main]), "mostly off the side, bar still on");
        assert!(reachable((2500.0, 200.0, 1280.0, 800.0), &[main, right]), "on the second display");
        assert!(!reachable((2500.0, 200.0, 1280.0, 800.0), &[main]), "no second display");
        assert!(!reachable((1850.0, 0.0, 1280.0, 800.0), &[main]), "70 px of bar is too little");
        assert!(!reachable((0.0, -30.0, 1280.0, 800.0), &[main]), "the bar above the top edge");
        assert!(!reachable((0.0, 1070.0, 1280.0, 800.0), &[main]), "the bar below the bottom edge");
        assert!(reachable((5000.0, 5000.0, 10.0, 10.0), &[]), "no displays reported: nothing to check");
    }
}
