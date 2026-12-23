//! Which graphics chip draws the app (R27, docs/designs/r27-gpu-optional.md, option A).
//!
//! Windows only: the web engine takes a Chromium switch at start, so the choice is
//! read before anything else opens. The database is not open yet, so the choice is
//! mirrored to small files next to it (`graphics.txt`) whenever the setting changes.
//! The switch goes in WebView2's own environment variable instead of moving the window
//! out of tauri.conf.json, which keeps Tauri's default arguments as they are.
//! A start that never reached its window leaves `graphics-trying` behind; the next
//! start then goes the default way and says why (`graphics-failed.txt`).

#![cfg_attr(not(windows), allow(dead_code, unused_imports))]
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    BuiltIn,
    Card,
    Battery,
    /// No graphics chip at all (`--disable-gpu`): only as a rescue start from the taskbar.
    Off,
}

pub fn parse(s: &str) -> Option<Mode> {
    Some(match s.trim() {
        "auto" => Mode::Auto,
        "builtIn" => Mode::BuiltIn,
        "card" => Mode::Card,
        "battery" => Mode::Battery,
        "off" => Mode::Off,
        _ => return None,
    })
}

/// `--graphics=builtIn` on the command line (the taskbar entries); wins over the setting for that start only.
pub fn from_args(args: &[String]) -> Option<Mode> {
    args.iter().find_map(|a| a.strip_prefix("--graphics=")).and_then(parse)
}

/// The Chromium switch for a mode; none means "as Windows decides".
pub fn browser_arg(mode: Mode, on_battery: bool) -> Option<&'static str> {
    match mode {
        Mode::Auto => None,
        Mode::BuiltIn => Some("--force_low_power_gpu"),
        Mode::Card => Some("--force_high_performance_gpu"),
        Mode::Battery => Some(if on_battery { "--force_low_power_gpu" } else { "--force_high_performance_gpu" }),
        Mode::Off => Some("--disable-gpu"),
    }
}

const CHOICE: &str = "graphics.txt";
const TRYING: &str = "graphics-trying";
const FAILED: &str = "graphics-failed.txt";

/// What the last start decided, for the settings page: the switch used, or why it was not.
static STARTED: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn read_choice(dir: &Path) -> Mode {
    std::fs::read_to_string(dir.join(CHOICE)).ok().and_then(|s| parse(&s)).filter(|m| *m != Mode::Off).unwrap_or(Mode::Auto)
}

/// Decide the switch for this start from the mirror files, and keep the files in step.
/// `flag` is the taskbar entry's choice. Returns the switch to use, if any.
pub fn decide(dir: &Path, flag: Option<Mode>, on_battery: bool) -> Option<&'static str> {
    let stale = dir.join(TRYING).exists();
    let _ = std::fs::remove_file(dir.join(TRYING));
    let chosen = read_choice(dir);
    if stale && flag.is_none() && chosen != Mode::Auto {
        // The last try never showed a window: start the default way, and say so.
        let _ = std::fs::write(dir.join(CHOICE), "auto");
        let _ = std::fs::write(
            dir.join(FAILED),
            "The last start with your graphics choice never opened the window, so MultiZone started the usual way and turned the choice back to \"Let Windows choose\".",
        );
        return None;
    }
    let arg = browser_arg(flag.unwrap_or(chosen), on_battery);
    if arg.is_some() {
        let _ = std::fs::write(dir.join(TRYING), "");
    }
    arg
}

/// Before the window exists: set WebView2's extra switch. Does nothing off Windows.
pub fn apply_at_start() {
    #[cfg(windows)]
    {
        let Some(dir) = early_dir() else { return };
        let _ = std::fs::create_dir_all(&dir);
        let args: Vec<String> = std::env::args().collect();
        let arg = decide(&dir, from_args(&args), on_battery());
        let _ = STARTED.set(arg.unwrap_or("default").to_string());
        if let Some(a) = arg {
            let var = "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS";
            let joined = match std::env::var(var) {
                Ok(old) if !old.trim().is_empty() => format!("{old} {a}"),
                _ => a.to_string(),
            };
            // Single-threaded this early in `run`, before any other thread starts.
            std::env::set_var(var, joined);
        }
    }
}

#[cfg(windows)]
fn early_dir() -> Option<PathBuf> {
    let mut d = PathBuf::from(std::env::var_os("APPDATA")?).join("com.multizone.desktop");
    if let Some(p) = crate::util::profile() {
        d = d.join("profiles").join(p);
    }
    Some(d)
}

#[cfg(windows)]
fn on_battery() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    // ACLineStatus 0 = on battery; 255 = unknown, which counts as plugged in.
    unsafe { GetSystemPowerStatus(&mut s).is_ok() && s.ACLineStatus == 0 }
}

/// One line for the speed report.
pub fn report_line() -> String {
    format!("  Graphics switch at start: {}\n", STARTED.get().map_or("none (not Windows)", String::as_str))
}

/// The window is up: this start worked. If it was the fallback, put the setting back to Auto.
pub async fn started_ok(db: &sqlx::SqlitePool, dir: &Path) {
    let _ = std::fs::remove_file(dir.join(TRYING));
    if dir.join(FAILED).exists() {
        let _ = sqlx::query("UPDATE settings SET value = json_set(value, '$.graphics', 'auto') WHERE key = 'app_settings'")
            .execute(db)
            .await;
    }
}

/// A second launch writes the marker in `apply_at_start` and then hands over to the running app, which never gets to
/// clear it: the running app does that here, or the next real start would count as a failed one and reset the choice.
pub fn handed_over(dir: &Path) {
    let _ = std::fs::remove_file(dir.join(TRYING));
}

/// After a settings write: copy the choice to the mirror file. A new choice clears an old failure note.
pub async fn mirror(db: &sqlx::SqlitePool, dir: &Path) {
    let now = crate::limit_resume::app_setting(db, "graphics").await;
    let now = now.as_str().and_then(parse).filter(|m| *m != Mode::Off).unwrap_or(Mode::Auto);
    if now != read_choice(dir) {
        let _ = std::fs::remove_file(dir.join(FAILED));
        let word = match now { Mode::BuiltIn => "builtIn", Mode::Card => "card", Mode::Battery => "battery", _ => "auto" };
        let _ = std::fs::write(dir.join(CHOICE), word);
    }
}

/// For the settings page: can this computer take the choice, how did this start go, and the chips Windows lists.
#[tauri::command(root = "crate")]
pub async fn graphics_status(state: tauri::State<'_, crate::state::AppState>) -> Result<serde_json::Value, String> {
    Ok(status(&state.app_data_dir).await)
}

pub async fn status(dir: &Path) -> serde_json::Value {
    serde_json::json!({
        "supported": cfg!(windows),
        "startedWith": STARTED.get().cloned().unwrap_or_else(|| "default".into()),
        "failure": std::fs::read_to_string(dir.join(FAILED)).ok(),
        "chips": chips().await,
    })
}

async fn chips() -> Vec<String> {
    #[cfg(windows)]
    {
        let mut c = crate::util::program::command("powershell.exe");
        c.args(["-NoProfile", "-NonInteractive", "-Command", "(Get-CimInstance Win32_VideoController).Name"])
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let out = tokio::time::timeout(std::time::Duration::from_secs(10), c.output()).await;
        let text = out.ok().and_then(Result::ok).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        return text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
    }
    #[cfg(not(windows))]
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: &[&str]) -> Vec<String> { a.iter().map(|x| x.to_string()).collect() }

    #[test]
    fn each_mode_gives_its_switch() {
        assert_eq!(browser_arg(Mode::Auto, true), None);
        assert_eq!(browser_arg(Mode::BuiltIn, false), Some("--force_low_power_gpu"));
        assert_eq!(browser_arg(Mode::Card, true), Some("--force_high_performance_gpu"));
        assert_eq!(browser_arg(Mode::Battery, true), Some("--force_low_power_gpu"));
        assert_eq!(browser_arg(Mode::Battery, false), Some("--force_high_performance_gpu"));
        assert_eq!(browser_arg(Mode::Off, false), Some("--disable-gpu"));
    }

    #[test]
    fn the_command_line_names_a_mode_and_nothing_else_does() {
        assert_eq!(from_args(&s(&["mz.exe", "--graphics=builtIn"])), Some(Mode::BuiltIn));
        assert_eq!(from_args(&s(&["mz.exe", "--graphics=off"])), Some(Mode::Off));
        assert_eq!(from_args(&s(&["mz.exe", "--graphics=nonsense"])), None);
        assert_eq!(from_args(&s(&["mz.exe", "C:\\work"])), None);
    }

    #[test]
    fn a_start_that_never_opened_falls_back_once_and_says_why() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(CHOICE), "card").unwrap();
        // First start: the choice is used and a marker left.
        assert_eq!(decide(d.path(), None, false), Some("--force_high_performance_gpu"));
        assert!(d.path().join(TRYING).exists());
        // The window never came up (marker still there): default, choice reset, reason kept.
        assert_eq!(decide(d.path(), None, false), None);
        assert_eq!(read_choice(d.path()), Mode::Auto);
        assert!(d.path().join(FAILED).exists());
        assert!(!d.path().join(TRYING).exists());
    }

    #[test]
    fn a_launch_handed_to_the_running_app_is_not_a_failed_start() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(CHOICE), "card").unwrap();
        assert_eq!(decide(d.path(), None, false), Some("--force_high_performance_gpu")); // the second launch
        handed_over(d.path()); // the running app is told
        assert_eq!(decide(d.path(), None, false), Some("--force_high_performance_gpu"), "choice kept");
        assert!(!d.path().join(FAILED).exists());
    }

    #[test]
    fn a_taskbar_start_is_tried_even_after_a_failure_and_leaves_the_setting() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(TRYING), "").unwrap();
        assert_eq!(decide(d.path(), Some(Mode::Off), false), Some("--disable-gpu"));
        assert_eq!(read_choice(d.path()), Mode::Auto);
    }
}
