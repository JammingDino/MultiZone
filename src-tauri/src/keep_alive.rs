//! Keeps a phone's own backend alive while a chat is working (Android).
//!
//! With the screen off Android freezes a backgrounded app, which cut the model's stream. The backend knows when runs
//! start and end (`active_streams`), so it tells a small Kotlin plugin (`KeepAlivePlugin.kt`) how many are active: one
//! or more holds a foreground service and a wake lock, none lets go. The page cannot do this: its JavaScript is paused
//! with the screen off, so a run that ended then would never release them. Everywhere but Android this is nothing.
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::sync::RwLock;

#[cfg(target_os = "android")]
static HANDLE: std::sync::OnceLock<tauri::plugin::PluginHandle<tauri::Wry>> = std::sync::OnceLock::new();
#[cfg(target_os = "android")]
static LAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("keepalive")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                let _ = HANDLE.set(_api.register_android_plugin("com.multizone.desktop", "KeepAlivePlugin")?);
            }
            Ok(())
        })
        .build()
}

/// Tell the shell how many runs are active now (the size of `active_streams`). Only a change is sent.
pub async fn sync(_app: &tauri::AppHandle, streams: &RwLock<HashMap<String, Arc<AtomicBool>>>) {
    #[cfg(target_os = "android")]
    {
        use std::sync::atomic::Ordering;
        let n = streams.read().await.len();
        if LAST.swap(n, Ordering::SeqCst) == n {
            return;
        }
        if let Some(h) = HANDLE.get() {
            let h = h.clone();
            // The call waits for the shell's answer; keep it off the async workers.
            let _ = tauri::async_runtime::spawn_blocking(move || {
                if let Err(e) = h.run_mobile_plugin::<serde_json::Value>("set", serde_json::json!({ "count": n })) {
                    eprintln!("keep_alive: set({n}) failed: {e}"); // logcat: RustStdoutStderr
                }
            });
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = streams;
}
