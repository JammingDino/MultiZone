//! The quick assistant (0.22.2).
//!
//! A system-wide shortcut (⌘⇧Space / Ctrl+Shift+Space unless changed; not ⌥Space, which types a non-breaking space on macOS and is the window menu on Windows) opens a small
//! window of its own on the base zone: a composer and the answer, nothing else.
//! The shortcut lives in the backend, so it works while the main window is
//! hidden in the tray. What is asked there is an ordinary chat with no zone (so
//! it runs on the base zone), tagged **Quick** — the tag is the marker the
//! sidebar shows and filters by, and "Open in main window" continues it there.
//!
//! Settings: `quickAssistant` (on unless false) and `quickShortcut` in
//! `app_settings`, re-applied by [`sync`] on every settings write.

use crate::commands::now_ts;
use crate::db::models::Chat;
use crate::error::AppResult;
use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;
use std::sync::Mutex;
use tauri::AppHandle;
#[cfg(desktop)]
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
#[cfg(desktop)]
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

/// The window's label; the page reads it to draw the quick view, not the app.
pub const LABEL: &str = "quick";
pub const DEFAULT_SHORTCUT: &str = "CmdOrCtrl+Shift+Space";
/// The tag a quick chat carries. A tag the user already made called "Quick" is
/// used rather than a second one.
pub const TAG_ID: &str = "quick";
pub const TAG_NAME: &str = "Quick";
const TAG_COLOR: &str = "#f59e0b";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickSettings {
    pub enabled: bool,
    pub shortcut: String,
}

/// The two settings out of `app_settings`, with their defaults: on, CmdOrCtrl+Shift+Space.
pub fn settings_from(app_settings: &Value) -> QuickSettings {
    QuickSettings {
        enabled: app_settings.get("quickAssistant").and_then(Value::as_bool).unwrap_or(true),
        shortcut: app_settings
            .get("quickShortcut")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_SHORTCUT)
            .to_string(),
    }
}

async fn read_settings(db: &SqlitePool) -> QuickSettings {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    settings_from(&raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null))
}

/// What `GET /api/quick` answers: the settings, whether the shortcut is
/// actually held (another app may own it), and whether the window is up.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickStatus {
    pub enabled: bool,
    pub shortcut: String,
    pub registered: bool,
    pub error: Option<String>,
    pub visible: bool,
}

/// (registered shortcut, why it isn't) as of the last [`sync`].
static REGISTRATION: Mutex<(Option<String>, Option<String>)> = Mutex::new((None, None));

pub async fn status(app: &AppHandle, db: &SqlitePool) -> QuickStatus {
    let s = read_settings(db).await;
    let (registered, error) = REGISTRATION.lock().map(|r| r.clone()).unwrap_or_default();
    QuickStatus {
        enabled: s.enabled,
        registered: registered.as_deref() == Some(s.shortcut.as_str()),
        shortcut: s.shortcut,
        error,
        visible: is_visible(app),
    }
}

/// The plugin, with the handler every registered shortcut fires: there is only
/// ever the one, so it toggles the window.
#[cfg(desktop)]
pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                toggle(app);
            }
        })
        .build()
}

/// Register (or drop) the shortcut to match the settings. Called at startup and
/// after every `app_settings` write; a failure is kept for the status, never fatal.
/// A shortcut string as the plugin reads it, or why it can't be one.
#[cfg(desktop)]
pub fn parse_shortcut(keys: &str) -> Result<Shortcut, String> {
    keys.parse::<Shortcut>().map_err(|e| {
        // The parser's message ends by asking the user to report it upstream; drop that part.
        let e = e.to_string();
        let why = e.split(", if you feel").next().unwrap_or(&e);
        format!("\"{keys}\" is not a shortcut this app can use: {why}")
    })
}

#[cfg(desktop)]
pub async fn sync(app: &AppHandle, db: &SqlitePool) {
    let s = read_settings(db).await;
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let outcome = if !s.enabled {
        hide(app);
        (None, None)
    } else {
        match parse_shortcut(&s.shortcut) {
            Err(why) => (None, Some(why)),
            Ok(sc) => match gs.register(sc) {
                Ok(()) => (Some(s.shortcut.clone()), None),
                Err(e) => (
                    None,
                    Some(format!("{} could not be registered — another app may already use it ({e})", s.shortcut)),
                ),
            },
        }
    };
    if let Some(why) = &outcome.1 {
        tracing::warn!("quick assistant: {why}");
    }
    if let Ok(mut r) = REGISTRATION.lock() {
        *r = outcome;
    }
}

#[cfg(desktop)]
fn is_visible(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

/// Show the window, creating it the first time, and give it focus.
#[cfg(desktop)]
pub fn show(app: &AppHandle) -> tauri::Result<()> {
    let w = match app.get_webview_window(LABEL) {
        Some(w) => w,
        None => {
            let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
                .title("MultiZone Quick")
                .inner_size(640.0, 440.0)
                .min_inner_size(420.0, 220.0)
                .decorations(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .center()
                .visible(false)
                .build()?;
            crate::reveal::veil(&w);
            crate::reveal::hold_browser_keys(&w);
            w
        }
    };
    w.show()?;
    let _ = w.unminimize();
    w.set_focus()?;
    // The page puts the caret back in the composer.
    let _ = w.emit_to(LABEL, "quick-shown", ());
    Ok(())
}

#[cfg(desktop)]
pub fn hide(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.hide();
    }
}

/// The shortcut: up and focused → away; otherwise → up.
#[cfg(desktop)]
pub fn toggle(app: &AppHandle) {
    let focused = app
        .get_webview_window(LABEL)
        .is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
    if focused {
        hide(app);
    } else if let Err(e) = show(app) {
        tracing::warn!("quick window failed to open: {e}");
    }
}

// A phone has no global shortcut and no second window (docs/PHONE_STANDALONE.md).
#[cfg(mobile)]
pub fn parse_shortcut(_keys: &str) -> Result<(), String> {
    Ok(())
}
#[cfg(mobile)]
pub async fn sync(_app: &AppHandle, _db: &SqlitePool) {}
#[cfg(mobile)]
fn is_visible(_app: &AppHandle) -> bool {
    false
}
#[cfg(mobile)]
pub fn show(_app: &AppHandle) -> tauri::Result<()> {
    Err(tauri::Error::WindowNotFound)
}
#[cfg(mobile)]
pub fn hide(_app: &AppHandle) {}
#[cfg(mobile)]
pub fn toggle(_app: &AppHandle) {}

// ── The Quick marker ────────────────────────────────────────────────────────

/// The Quick tag's id, creating the tag if there is none.
async fn tag_id(db: &SqlitePool) -> AppResult<String> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT id FROM tags WHERE id = ?1 OR lower(name) = lower(?2) ORDER BY id = ?1 DESC LIMIT 1",
    )
    .bind(TAG_ID)
    .bind(TAG_NAME)
    .fetch_optional(db)
    .await?;
    if let Some(id) = found {
        return Ok(id);
    }
    let now = now_ts();
    sqlx::query(
        "INSERT OR IGNORE INTO tags (id, name, color, context_snippet, created_at, updated_at)
         VALUES (?1, ?2, ?3, NULL, ?4, ?4)",
    )
    .bind(TAG_ID)
    .bind(TAG_NAME)
    .bind(TAG_COLOR)
    .bind(now)
    .execute(db)
    .await?;
    Ok(TAG_ID.to_string())
}

/// Mark a chat Quick. Idempotent.
pub async fn mark(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    let tag = tag_id(db).await?;
    sqlx::query("INSERT OR IGNORE INTO chat_tags (chat_id, tag_id, context_enabled) VALUES (?1, ?2, 0)")
        .bind(chat_id)
        .bind(&tag)
        .execute(db)
        .await?;
    Ok(())
}

/// The chat the quick window types into: the newest Quick chat nobody has
/// written in yet, else a new one — so opening and dismissing the window
/// leaves at most one empty chat behind, not one per press.
pub async fn chat(db: &SqlitePool) -> AppResult<Chat> {
    let tag = tag_id(db).await?;
    let empty: Option<String> = sqlx::query_scalar(
        "SELECT c.id FROM chats c JOIN chat_tags t ON t.chat_id = c.id AND t.tag_id = ?1
          WHERE c.deleting_at IS NULL AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = c.id)
          ORDER BY c.created_at DESC LIMIT 1",
    )
    .bind(&tag)
    .fetch_optional(db)
    .await?;
    if let Some(id) = empty {
        let chat = sqlx::query_as::<_, Chat>(&format!(
            "SELECT {} FROM chats WHERE id = ?1",
            crate::commands::chats::CHAT_COLS
        ))
        .bind(&id)
        .fetch_one(db)
        .await?;
        return Ok(chat);
    }
    // No zone: a zone-less chat runs on the base zone.
    let chat = crate::commands::chats::insert_chat(db, None, None).await?;
    mark(db, &chat.id).await?;
    Ok(chat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    #[test]
    fn the_settings_default_to_on_and_alt_space() {
        assert_eq!(settings_from(&Value::Null), QuickSettings { enabled: true, shortcut: "CmdOrCtrl+Shift+Space".into() });
        assert_eq!(settings_from(&json!({ "quickShortcut": "  " })).shortcut, "CmdOrCtrl+Shift+Space");
        assert_eq!(
            settings_from(&json!({ "quickAssistant": false, "quickShortcut": "CmdOrCtrl+Shift+K" })),
            QuickSettings { enabled: false, shortcut: "CmdOrCtrl+Shift+K".into() }
        );
        // The default parses as a shortcut the plugin accepts.
        assert!(DEFAULT_SHORTCUT.parse::<Shortcut>().is_ok());
        assert!("Alt+Nope".parse::<Shortcut>().is_err());
        // What the Settings recorder writes (`acceleratorOf` in keyboard.ts) parses too.
        for acc in ["Shift+Cmd+K", "Super+K", "Ctrl+1", "Ctrl+Alt+Slash", "Alt+F5", "Cmd+ArrowUp"] {
            assert!(acc.parse::<Shortcut>().is_ok(), "{acc}");
        }
    }

    async fn tags_of(db: &SqlitePool, chat: &str) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT t.name FROM chat_tags ct JOIN tags t ON t.id = ct.tag_id WHERE ct.chat_id = ?1",
        )
        .bind(chat)
        .fetch_all(db)
        .await
        .unwrap()
    }

    /// A quick chat is a normal zone-less chat tagged Quick; an empty one is
    /// reused, one with a message is not.
    #[tokio::test]
    async fn a_quick_chat_is_tagged_and_an_empty_one_is_reused() {
        let db = pool().await;
        let a = chat(&db).await.unwrap();
        assert_eq!(a.zone_id, None, "no zone, so it runs on the base zone");
        assert_eq!(tags_of(&db, &a.id).await, vec!["Quick"]);
        assert_eq!(chat(&db).await.unwrap().id, a.id, "an empty quick chat is reused");

        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m1', ?1, 'user', '[]', 1)")
            .bind(&a.id)
            .execute(&db)
            .await
            .unwrap();
        let b = chat(&db).await.unwrap();
        assert_ne!(b.id, a.id, "one with a message is kept, and a new one started");
        mark(&db, &b.id).await.unwrap();
        assert_eq!(tags_of(&db, &b.id).await, vec!["Quick"], "marking twice is one tag");
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tags").fetch_one(&db).await.unwrap();
        assert_eq!(n, 1);
    }

    /// A "quick" tag the user made themselves is the one used.
    #[tokio::test]
    async fn an_existing_quick_tag_is_used_rather_than_a_second() {
        let db = pool().await;
        sqlx::query("INSERT INTO tags (id, name, color, created_at, updated_at) VALUES ('mine', 'quick', NULL, 1, 1)")
            .execute(&db)
            .await
            .unwrap();
        let c = chat(&db).await.unwrap();
        assert_eq!(tags_of(&db, &c.id).await, vec!["quick"]);
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tags").fetch_one(&db).await.unwrap();
        assert_eq!(n, 1);
    }
}
