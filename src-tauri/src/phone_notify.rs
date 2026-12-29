//! Notifications from a phone's own backend (0.24).
//!
//! The window's notifications (`src/lib/notify.ts`) are sent by the page, and a
//! backgrounded Android WebView is paused: a run that ends or asks for approval
//! with the app out of sight said nothing. So on a phone the backend says it
//! itself, as long as its process is alive, while the page reports whether it
//! is on screen (`set_app_visible`). Desktop builds compile this to nothing.
use std::sync::atomic::{AtomicBool, Ordering};

static VISIBLE: AtomicBool = AtomicBool::new(true);

#[tauri::command(root = "crate")]
pub fn set_app_visible(visible: bool) {
    VISIBLE.store(visible, Ordering::Relaxed);
}

/// The system id of a chat's notices (FNV-1a, 31 bits), the same as `chatNoteId` in
/// `src/lib/notify.ts`, so the page can remove what the backend posted.
pub fn chat_note_id(chat_id: &str) -> i32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in chat_id.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    (h & 0x7fff_ffff) as i32
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Needs the user: an approval or a question.
    Waiting,
    /// A run ended.
    Finished,
}

/// Whether a notice of this kind should be sent, from the stored settings blob.
/// Both kinds default on, as in the window.
#[cfg_attr(not(mobile), allow(dead_code))]
fn wanted(settings: Option<&str>, kind: Kind) -> (bool, bool) {
    let v: serde_json::Value = settings.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    let flag = |k: &str| v.get(k).and_then(|x| x.as_bool()).unwrap_or(true);
    let on = match kind {
        Kind::Waiting => flag("notifyWhenWaiting"),
        Kind::Finished => flag("notifyWhenFinished"),
    };
    (on, flag("notifyPreview"))
}

/// `chat_id`: the chat it is about, or the automation where a run has none yet: tapping it opens that (`openNoticed`).
pub async fn notify(app: &tauri::AppHandle, db: &sqlx::SqlitePool, chat_id: &str, kind: Kind, title: &str, body: &str) {
    #[cfg(mobile)]
    {
        use tauri_plugin_notification::NotificationExt;
        if VISIBLE.load(Ordering::Relaxed) {
            return;
        }
        let settings: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
        let (on, preview) = wanted(settings.as_deref(), kind);
        if !on {
            return;
        }
        // Nothing of what is in a locked chat; not known: as if it were locked.
        let preview = preview && crate::chat_lock::lock_root(db, chat_id).await.is_ok_and(|root| root.is_none());
        // A sub-agent's end is a step of someone else's turn.
        let sub: Option<String> = sqlx::query_scalar("SELECT initiated_by_zone_id FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .flatten();
        if sub.is_some() {
            return;
        }
        let title_text = if preview {
            let name: Option<String> = sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1")
                .bind(chat_id)
                .fetch_optional(db)
                .await
                .ok()
                .flatten();
            name.map_or_else(|| title.to_string(), |n| format!("{title} · {n}"))
        } else {
            title.to_string()
        };
        let mut n = app.notification().builder().id(chat_note_id(chat_id)).title(title_text);
        if preview && !body.is_empty() {
            n = n.body(body);
        }
        let _ = n.show();
    }
    #[cfg(not(mobile))]
    let _ = (app, db, chat_id, kind, title, body);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_has_one_stable_id_matching_the_page() {
        assert_eq!(chat_note_id("abc"), chat_note_id("abc"));
        assert_ne!(chat_note_id("abc"), chat_note_id("abd"));
        // Same vectors as scripts/notify.test.mjs.
        assert_eq!(chat_note_id("a"), 0x640c_292c);
        assert!(chat_note_id("x") >= 0);
    }

    #[test]
    fn both_kinds_default_on_and_follow_the_settings() {
        assert_eq!(wanted(None, Kind::Waiting), (true, true));
        let s = r#"{"notifyWhenFinished":false,"notifyPreview":false}"#;
        assert_eq!(wanted(Some(s), Kind::Finished), (false, false));
        assert_eq!(wanted(Some(s), Kind::Waiting), (true, false));
    }
}
