//! What the Android app was opened for: a share from another app's share sheet, a launcher shortcut, or a tapped notice.
//!
//! `MainActivity` keeps the intent and a small Kotlin plugin (`ShareIntakePlugin.kt`) reads it out, copying the shared files'
//! bytes, when the page asks (`take_share_intake`): at start-up, and again when the page is told a new intent came in. The
//! page does the rest with its own entry points (`src/lib/shareIntake.ts`), so a paired phone uploads the files the way
//! it uploads any attachment. Everywhere but Android this is an empty answer.
use serde::{Deserialize, Serialize};

#[cfg(target_os = "android")]
static HANDLE: std::sync::OnceLock<tauri::plugin::PluginHandle<tauri::Wry>> = std::sync::OnceLock::new();

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SharedFile {
    pub name: String,
    pub mime: String,
    pub b64: String,
}

/// `action` is "chat", "board", "share" or "notice"; absent when nothing is waiting.
#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Launch {
    pub action: Option<String>,
    pub text: String,
    pub subject: String,
    pub files: Vec<SharedFile>,
    /// Shared files that could not be read or were too big.
    pub skipped: u32,
    /// The tapped notice's id (`phone_notify::chat_note_id` of its chat).
    pub note: i32,
}

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("shareintake")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                let _ = HANDLE.set(_api.register_android_plugin("com.multizone.desktop", "ShareIntakePlugin")?);
            }
            Ok(())
        })
        .build()
}

/// The pending share or shortcut, once. Called by the page itself (not through a paired computer): this is the phone's.
#[tauri::command(root = "crate")]
pub async fn take_share_intake() -> Result<Launch, String> {
    #[cfg(target_os = "android")]
    {
        let Some(h) = HANDLE.get().cloned() else { return Ok(Launch::default()) };
        let v = tauri::async_runtime::spawn_blocking(move || h.run_mobile_plugin::<serde_json::Value>("take", ()))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        serde_json::from_value(v).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    Ok(Launch::default())
}

/// A web page in the phone's own browser.
#[cfg(target_os = "android")]
pub async fn open_url(url: String) -> Result<(), String> {
    let h = HANDLE.get().cloned().ok_or("the app is still starting")?;
    tauri::async_runtime::spawn_blocking(move || h.run_mobile_plugin::<serde_json::Value>("openUrl", serde_json::json!({ "url": url })))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_waiting_is_empty() {
        let l: Launch = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(l, Launch::default());
        assert!(l.action.is_none());
    }

    #[test]
    fn a_share_with_a_file_reads_as_the_plugin_sends_it() {
        let l: Launch = serde_json::from_value(serde_json::json!({
            "action": "share", "text": "https://example.com", "subject": "A page",
            "files": [{ "name": "a.png", "mime": "image/png", "b64": "AAAA" }], "skipped": 1
        }))
        .unwrap();
        assert_eq!(l.action.as_deref(), Some("share"));
        assert_eq!(l.files, vec![SharedFile { name: "a.png".into(), mime: "image/png".into(), b64: "AAAA".into() }]);
        assert_eq!(l.skipped, 1);
    }
}
