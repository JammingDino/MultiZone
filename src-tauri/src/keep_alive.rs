//! Keeps a phone's own backend alive while a chat is working (Android).
//!
//! With the screen off Android freezes a backgrounded app, which cut the model's stream. The backend knows when runs
//! start and end (`active_streams`), so it tells a small Kotlin plugin (`KeepAlivePlugin.kt`) how many are active: one
//! or more holds a foreground service and a wake lock, none lets go. The page cannot do this: its JavaScript is paused
//! with the screen off, so a run that ended then would never release them. Everywhere but Android this is nothing.
//!
//! Android 15 allows this kind of service 6 hours a day in the background. When they run out the service stops
//! itself, says so in a notification, and tells [`pause_all`] here to stop every run so that it can be resumed.
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::sync::RwLock;

#[cfg(target_os = "android")]
static HANDLE: std::sync::OnceLock<tauri::plugin::PluginHandle<tauri::Wry>> = std::sync::OnceLock::new();
/// The count the shell should hold (`want`) and the count it was last told (`applied`), with the calls into the shell
/// serialised. Each change used to start its own blocking call, and two of them (1, then 0) could run in the other
/// order, leaving the service and wake lock held with nothing running, or let go with a run in flight.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
struct Latest {
    state: std::sync::Mutex<(usize, usize)>,
    apply: std::sync::Mutex<()>,
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
impl Latest {
    const fn new() -> Self {
        Self { state: std::sync::Mutex::new((0, usize::MAX)), apply: std::sync::Mutex::new(()) }
    }

    /// Note the newest count; true when it differs from what the shell was told.
    fn want(&self, n: usize) -> bool {
        let mut s = self.state.lock().unwrap();
        s.0 = n;
        s.0 != s.1
    }

    /// Tell the shell the newest count, one call at a time, until it has the latest. A failed call leaves it
    /// "not applied", so the next change (or flush) tries again.
    fn flush(&self, mut tell: impl FnMut(usize) -> bool) {
        let _one_at_a_time = self.apply.lock().unwrap();
        loop {
            let n = {
                let s = self.state.lock().unwrap();
                if s.0 == s.1 {
                    return;
                }
                s.0
            };
            if !tell(n) {
                return;
            }
            self.state.lock().unwrap().1 = n;
        }
    }
}

#[cfg(target_os = "android")]
static LATEST: Latest = Latest::new();

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("keepalive")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                let h = _api.register_android_plugin("com.multizone.desktop", "KeepAlivePlugin")?;
                // Straight from the service to here: the page may be asleep.
                let app = _app.clone();
                let out_of_time = tauri::ipc::Channel::<serde_json::Value>::new(move |_| {
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move { pause_all(app).await });
                    Ok(())
                });
                if let Err(e) = h.run_mobile_plugin::<serde_json::Value>("watch", serde_json::json!({ "channel": out_of_time })) {
                    eprintln!("keep_alive: watch failed: {e}");
                }
                let _ = HANDLE.set(h);
            }
            Ok(())
        })
        .build()
}

/// Stop every run, the way Stop does (what is written is saved), but marked so it offers Resume.
#[cfg(target_os = "android")]
async fn pause_all(app: tauri::AppHandle) {
    use tauri::Manager;
    let Some(state) = app.try_state::<crate::state::AppState>() else { return };
    crate::goals::hold_for_android(&app).await;
    stop_all(&app, true).await;
}

/// Stop every run on this phone; `paused` marks each so it offers Resume.
#[cfg(target_os = "android")]
pub(crate) async fn stop_all(app: &tauri::AppHandle, paused: bool) {
    use tauri::Manager;
    let Some(state) = app.try_state::<crate::state::AppState>() else { return };
    let ids: Vec<String> = state.active_streams.read().await.keys().cloned().collect();
    for id in ids {
        if paused {
            crate::commands::messages::resume::mark_paused(&state.db, &id).await;
        }
        crate::commands::messages::cancel_chat(app, &state.active_streams, &state.tool_approvals, &id).await;
    }
}

/// Tell the shell how many runs are active now (the size of `active_streams`). Only a change is sent.
pub async fn sync(app: &tauri::AppHandle, streams: &RwLock<HashMap<String, Arc<AtomicBool>>>) {
    // Every turn's start and end passes here: "running now" frames follow them (The Grid, step 6).
    crate::grid::poke(app);
    #[cfg(target_os = "android")]
    {
        let n = streams.read().await.len();
        if !LATEST.want(n) {
            return;
        }
        if let Some(h) = HANDLE.get() {
            let h = h.clone();
            // The call waits for the shell's answer; keep it off the async workers.
            let _ = tauri::async_runtime::spawn_blocking(move || {
                LATEST.flush(|n| match h.run_mobile_plugin::<serde_json::Value>("set", serde_json::json!({ "count": n })) {
                    Ok(_) => true,
                    Err(e) => {
                        eprintln!("keep_alive: set({n}) failed: {e}"); // logcat: RustStdoutStderr
                        false
                    }
                });
            });
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = streams;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn the_shell_ends_up_with_the_newest_count_whatever_order_the_calls_run_in() {
        let l = Arc::new(Latest::new());
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        assert!(l.want(1));
        assert!(l.want(0), "0 differs from what the shell was told (nothing yet)");
        // two flushes racing, the slow one first: the newest count still wins and is told last
        let handles: Vec<_> = (0..2)
            .map(|i| {
                let (l, told) = (l.clone(), told.clone());
                std::thread::spawn(move || {
                    l.flush(|n| {
                        std::thread::sleep(std::time::Duration::from_millis(if i == 0 { 30 } else { 1 }));
                        told.lock().unwrap().push(n);
                        true
                    })
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(*told.lock().unwrap().last().unwrap(), 0);
        assert!(!l.want(0), "nothing more to tell");
    }

    #[test]
    fn a_failed_call_is_tried_again_by_the_next_flush() {
        let l = Latest::new();
        l.want(2);
        l.flush(|_| false);
        let mut got = vec![];
        l.flush(|n| { got.push(n); true });
        assert_eq!(got, [2]);
    }
}
