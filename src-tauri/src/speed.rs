//! The speed report (docs/PERFORMANCE.md): launch timings kept as they happen, and, when someone asks, the machine, its
//! screens and what the window measured, as text to copy. It names no chat, file or folder, and is sent nowhere.

use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{LazyLock, Mutex as StdMutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{oneshot, Mutex};

use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// How many launches are kept.
const KEEP: usize = 5;
const ROW: &str = "speed_launches";
/// A window running the two-second scroll check on a slow computer still answers well inside this.
const TIMEOUT_SECS: u64 = 20;

static MARKS: LazyLock<StdMutex<Vec<(String, f64)>>> = LazyLock::new(|| StdMutex::new(Vec::new()));

/// A point of this launch, in wall-clock milliseconds (the page's `performance.timeOrigin` is on the same clock).
pub fn mark(name: &str) {
    if let Ok(mut m) = MARKS.lock() {
        m.push((name.to_string(), chrono::Utc::now().timestamp_micros() as f64 / 1000.0));
    }
}

/// The window's half of one launch (`at`: step → wall-clock ms), joined to the app's marks and kept as ms since the start.
#[tauri::command(root = "crate")]
pub async fn speed_launch(state: State<'_, AppState>, at: HashMap<String, f64>) -> AppResult<()> {
    let marks = MARKS.lock().map(|m| m.clone()).unwrap_or_default();
    save_launch(&state.db, &marks, at).await
}

/// What one of the app's processes has used since it started: processor time in ms, and the memory it holds for itself in MB.
#[derive(serde::Serialize)]
pub struct Use {
    kind: &'static str,
    cpu: f64,
    mb: f64,
}

/// The app's processes: itself, the page, the one that draws, and the rest of the webview's. The window asks now and then, and
/// adds up what each state cost (lib/speed.ts). Only Windows can say which webview processes are ours; elsewhere it is empty.
#[tauri::command(root = "crate")]
pub async fn app_usage(window: tauri::WebviewWindow) -> Vec<Use> {
    #[cfg(windows)]
    return windows_usage(window).await;
    #[cfg(not(windows))]
    {
        let _ = window;
        Vec::new()
    }
}

#[cfg(windows)]
async fn windows_usage(window: tauri::WebviewWindow) -> Vec<Use> {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2Environment8, COREWEBVIEW2_PROCESS_KIND, COREWEBVIEW2_PROCESS_KIND_GPU, COREWEBVIEW2_PROCESS_KIND_RENDERER};
    use windows_core::Interface;
    let (tx, rx) = oneshot::channel();
    let asked = window.with_webview(move |platform| {
        // SAFETY: plain COM calls on the environment wry created, on the thread that owns it, filling in locals of ours.
        let list = || unsafe {
            let all = platform.environment().cast::<ICoreWebView2Environment8>()?.GetProcessInfos()?;
            let (mut n, mut out) = (0, vec![("app", std::process::id())]);
            all.Count(&mut n)?;
            for i in 0..n {
                let (one, mut pid, mut kind) = (all.GetValueAtIndex(i)?, 0, COREWEBVIEW2_PROCESS_KIND::default());
                one.ProcessId(&mut pid)?;
                one.Kind(&mut kind)?;
                out.push((if kind == COREWEBVIEW2_PROCESS_KIND_RENDERER { "page" } else if kind == COREWEBVIEW2_PROCESS_KIND_GPU { "drawing" } else { "rest" }, pid as u32));
            }
            windows_core::Result::Ok(out)
        };
        let _ = tx.send(list().unwrap_or_default());
    });
    if asked.is_err() {
        return Vec::new();
    }
    rx.await.unwrap_or_default().into_iter().filter_map(|(kind, pid)| process_use(pid).map(|(cpu, mb)| Use { kind, cpu, mb })).collect()
}

#[cfg(windows)]
fn process_use(pid: u32) -> Option<(f64, f64)> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let ms = |t: FILETIME| ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 10_000.0;
    let (mut made, mut gone, mut kernel, mut user) = Default::default();
    let mut memory = PROCESS_MEMORY_COUNTERS::default();
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // SAFETY: the handle is ours and closed here; the calls only fill in the locals above, whose size is given.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let read = GetProcessTimes(p, &mut made, &mut gone, &mut kernel, &mut user).and_then(|()| GetProcessMemoryInfo(p, &mut memory, size));
        let _ = CloseHandle(p);
        read.ok()?;
    }
    Some((ms(kernel) + ms(user), memory.PagefileUsage as f64 / 1_048_576.0))
}

async fn save_launch(db: &SqlitePool, marks: &[(String, f64)], at: HashMap<String, f64>) -> AppResult<()> {
    let Some(start) = marks.first().map(|m| m.1) else { return Ok(()) };
    let mut steps: Vec<(String, f64)> = marks.iter().skip(1).cloned().chain(at).map(|(k, t)| (k.chars().take(40).collect(), (t - start).round())).collect();
    steps.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut all = launches(db).await;
    all.insert(0, json!({ "when": start as i64, "version": env!("CARGO_PKG_VERSION"), "steps": steps }));
    all.truncate(KEEP);
    sqlx::query("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(ROW)
        .bind(Value::Array(all).to_string())
        .execute(db)
        .await?;
    Ok(())
}

async fn launches(db: &SqlitePool) -> Vec<Value> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(ROW).fetch_optional(db).await.ok().flatten();
    raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn launch_lines(all: &[Value]) -> String {
    let mut out = String::from("Launches, newest first (ms since the app started)\n");
    if all.is_empty() {
        out.push_str("  none kept yet\n");
    }
    for l in all {
        let steps = l["steps"].as_array().into_iter().flatten().map(|s| format!("{} {}", s[0].as_str().unwrap_or("?"), s[1].as_f64().unwrap_or(0.0))).collect::<Vec<_>>();
        let _ = writeln!(out, "  {}: {}", l["version"].as_str().unwrap_or("?"), steps.join(", "));
    }
    out
}

static PENDING: LazyLock<Mutex<HashMap<String, oneshot::Sender<String>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The whole report. `check` also has the window scroll the open chat for two seconds to time its frames.
#[tauri::command(root = "crate")]
pub async fn speed_report(app: AppHandle, check: bool) -> AppResult<String> {
    let db = app.state::<AppState>().db.clone();
    let (machine, page) = tokio::join!(machine(), ask_window(&app, check));
    Ok(format!(
        "MultiZone {} speed report\n\nComputer\n{machine}{}\n{}\n{}",
        env!("CARGO_PKG_VERSION"),
        screens(&app),
        launch_lines(&launches(&db).await),
        page.unwrap_or_else(|e| format!("Window\n  {e}\n")),
    ))
}

async fn ask_window(app: &AppHandle, check: bool) -> Result<String, String> {
    crate::commands::layout::window_takes_it(app).map_err(|e| e.to_string())?;
    let id = uuid::Uuid::new_v4().to_string();
    let (tx, rx) = oneshot::channel();
    PENDING.lock().await.insert(id.clone(), tx);
    let asked = app.emit("speed-report-request", json!({ "id": id, "check": check }));
    let out = match asked {
        Ok(()) => tokio::time::timeout(Duration::from_secs(TIMEOUT_SECS), rx).await.ok().and_then(Result::ok),
        Err(_) => None,
    };
    PENDING.lock().await.remove(&id);
    out.ok_or_else(|| format!("no window on screen answered within {TIMEOUT_SECS}s"))
}

/// The window's answer.
#[tauri::command(root = "crate")]
pub async fn resolve_speed_report(id: String, text: String) -> AppResult<()> {
    if text.len() > 64 * 1024 {
        return Err(AppError::Invalid("text is at most 64 KB".into()));
    }
    if let Some(tx) = PENDING.lock().await.remove(&id) {
        let _ = tx.send(text);
    }
    Ok(())
}

#[cfg(desktop)]
fn screens(app: &AppHandle) -> String {
    let here = app.get_webview_window("main").and_then(|w| w.current_monitor().ok().flatten()).map(|m| *m.position());
    let all = app.available_monitors().unwrap_or_default();
    all.iter().fold(String::new(), |mut out, m| {
        let _ = writeln!(out, "  Screen: {}x{} at {}%{}", m.size().width, m.size().height, (m.scale_factor() * 100.0).round(), if here == Some(*m.position()) { " (MultiZone is on this one)" } else { "" });
        out
    })
}
#[cfg(mobile)]
fn screens(_: &AppHandle) -> String {
    String::new()
}

/// What the machine is, one fact a line. Asked of the system's own tools, only when a report is made. Paths in what they
/// answer are cut to the program's name.
async fn machine() -> String {
    #[cfg(windows)]
    let (program, args) = ("powershell.exe", vec!["-NoProfile", "-NonInteractive", "-Command", WINDOWS]);
    #[cfg(not(windows))]
    let (program, args) = ("sh", vec!["-c", if cfg!(target_os = "macos") { MAC } else { LINUX }]);
    let mut c = crate::util::program::command(program);
    c.args(args).stdin(std::process::Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let out = tokio::time::timeout(Duration::from_secs(TIMEOUT_SECS), c.output()).await;
    let text = out.ok().and_then(Result::ok).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let lines: String = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| format!("  {l}\n")).collect();
    format!("  System: {} {}\n{lines}{}", std::env::consts::OS, std::env::consts::ARCH, crate::graphics::report_line())
}

#[cfg(windows)]
const WINDOWS: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$o = Get-CimInstance Win32_OperatingSystem; "Windows: $($o.Caption), build $($o.BuildNumber)"
$c = Get-CimInstance Win32_Processor | Select-Object -First 1
"Processor: $("$($c.Name)".Trim()), $($c.NumberOfCores) cores, $($c.NumberOfLogicalProcessors) threads"
"Memory: $([math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB)) GB"
Get-CimInstance Win32_VideoController | ForEach-Object { "Graphics: $($_.Name), driver $($_.DriverVersion)" + $(if ($_.CurrentRefreshRate) { ", driving $($_.CurrentHorizontalResolution)x$($_.CurrentVerticalResolution) at $($_.CurrentRefreshRate) Hz" }) }
$n = (Get-Partition -DriveLetter $env:SystemDrive[0]).DiskNumber
$d = Get-PhysicalDisk | Where-Object { $_.DeviceId -eq $n } | Select-Object -First 1; "Disk: $($d.MediaType), $($d.BusType)"
$b = Get-CimInstance Win32_Battery | Select-Object -First 1
if ($b) { "Power: $(if ($b.BatteryStatus -eq 1) { 'on battery' } else { 'plugged in' }), $($b.EstimatedChargeRemaining)%" } else { 'Power: no battery' }
(Get-ItemProperty 'HKCU:\Software\Microsoft\DirectX\UserGpuPreferences').PSObject.Properties | Where-Object { $_.Name -match 'msedgewebview2|multizone' } | ForEach-Object { "Windows graphics setting for $(Split-Path $_.Name -Leaf): $($_.Value)" }
"#;

#[cfg(not(windows))]
const MAC: &str = r#"
echo "macOS: $(sw_vers -productVersion)"
echo "Processor: $(sysctl -n machdep.cpu.brand_string), $(sysctl -n hw.ncpu) cores"
echo "Memory: $(($(sysctl -n hw.memsize) / 1073741824)) GB"
system_profiler SPDisplaysDataType 2>/dev/null | grep -E 'Chipset Model|Resolution|UI Looks like'
diskutil info / 2>/dev/null | grep -E 'Solid State|Protocol'
pmset -g batt 2>/dev/null | head -1
"#;

#[cfg(not(windows))]
const LINUX: &str = r#"
echo "Processor: $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2), $(nproc) threads"
grep MemTotal /proc/meminfo
lspci 2>/dev/null | grep -iE 'vga|3d controller' | cut -d: -f3
for s in /sys/class/power_supply/*/status; do [ -r "$s" ] && echo "Power: $(cat "$s")"; done
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_last_launches_are_kept_as_time_since_the_start() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT)").execute(&db).await.unwrap();
        for i in 0..7 {
            let t = 1_000_000.0 + f64::from(i);
            let marks = [("start".to_string(), t), ("window shown".to_string(), t + 250.4)];
            save_launch(&db, &marks, HashMap::from([("ready".to_string(), t + 400.0), ("page".to_string(), t + 90.0)])).await.unwrap();
        }
        let all = launches(&db).await;
        assert_eq!(all.len(), KEEP);
        assert_eq!(all[0]["when"], 1_000_006);
        assert!(launch_lines(&all).contains(": page 90, window shown 250, ready 400\n"), "{}", launch_lines(&all));
    }

    #[tokio::test]
    async fn the_machine_half_names_no_one() {
        let text = machine().await;
        assert!(text.contains("System: "));
        for var in ["USER", "USERNAME", "HOME"] {
            if let Ok(v) = std::env::var(var) {
                assert!(v.len() < 4 || !text.contains(&v), "{var} is in the report: {text}");
            }
        }
    }
}
