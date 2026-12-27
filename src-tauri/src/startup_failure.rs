//! What the user is offered when the app cannot start (0.21).
//!
//! The one failure with an obvious fix is a database written by a newer build,
//! and the fix is installing a newer build — so the dialog does that itself
//! instead of sending the user to find an installer. Any other failure gets a
//! "Check for updates" too: it is the same few lines, and a fixed release is a
//! plausible way out of a startup bug.
//!
//! A damaged database is the exception: no release repairs one, so that dialog says where the file and its copy are, and can move it
//! aside for a fresh start.
//!
//! Runs on its own thread after `setup()` returns, so the event loop is alive:
//! the dialogs and the updater's network calls then behave as they do anywhere
//! else, instead of nesting inside a blocked `setup()`.

use crate::db::damaged;
use crate::error::AppError;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_updater::UpdaterExt;

const RELEASES_URL: &str = "https://github.com/JammingDino/MultiZone2/releases";

pub fn handle(app: &AppHandle, err: AppError) {
    tracing::error!("failed to init app state: {err}");
    // The main window's frontend has no state to talk to; keep it out of sight
    // while the dialogs decide what happens next.
    crate::updating::over(app);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    if let (true, Ok(folder)) = (damaged::is_damage(&err), crate::util::data_dir(app)) {
        let app = app.clone();
        std::thread::spawn(move || run_damaged(&app, &folder));
        return;
    }
    let newer_data = matches!(err, AppError::DatabaseFromNewerBuild { .. });
    let back = crate::util::data_dir(app).ok().and_then(|d| crate::db::upgrade_copy::how_to_go_back(&d, false));
    let err = no_room(&err.to_string()).unwrap_or(err.to_string());
    let text = format!(
        "MultiZone couldn't start.\n\n{err}\n\n{}Details were written to:\n{}",
        back.map(|b| b + "\n\n").unwrap_or_default(),
        std::env::temp_dir().join("multizone.log").display()
    );
    let app = app.clone();
    std::thread::spawn(move || run(&app, newer_data, text));
}

fn damaged_text(folder: &std::path::Path) -> String {
    let copy = crate::db::upgrade_copy::how_to_go_back(folder, true).map(|c| c + "\n\n").unwrap_or_default();
    format!(
        "MultiZone can't open the file that holds your chats and settings: the file is damaged.\n\nNothing was deleted. The file is here:\n{}\n\n{copy}Details were written to:\n{}",
        folder.join("multizone.db").display(),
        std::env::temp_dir().join("multizone.log").display()
    )
}

fn fresh_text(to: &std::path::Path) -> String {
    format!(
        "Move the damaged file aside and start fresh?\n\nMultiZone then opens empty, without your chats, projects, zones and providers. Nothing is deleted: the damaged file stays in the same folder, in case it can be repaired. Its new name is:\n{}",
        to.file_name().unwrap_or_default().to_string_lossy()
    )
}

fn run_damaged(app: &AppHandle, folder: &std::path::Path) -> ! {
    let ask = |text: String, yes: &str| {
        app.dialog()
            .message(text)
            .kind(MessageDialogKind::Error)
            .title("MultiZone couldn't start")
            .buttons(MessageDialogButtons::OkCancelCustom(yes.into(), "Quit".into()))
            .blocking_show()
    };
    let to = damaged::free_name(folder);
    if !ask(damaged_text(folder), "Start fresh…") || !ask(fresh_text(&to), "Move it and start fresh") {
        std::process::exit(1);
    }
    if let Err(e) = damaged::move_aside(folder, &to) {
        tracing::error!("the damaged database could not be moved: {e}");
        say(app, MessageDialogKind::Error, &format!("The damaged file couldn't be moved, so nothing was changed.\n\n{e}"));
        std::process::exit(1);
    }
    tracing::warn!("the damaged database was moved to {}", to.display());
    app.restart()
}

fn run(app: &AppHandle, newer_data: bool, text: String) -> ! {
    let unavailable = cannot_update(cfg!(debug_assertions));

    let offer = match (unavailable, newer_data) {
        (Some(why), true) => {
            say(app, MessageDialogKind::Error, &format!("{text}\n\n{why}"));
            std::process::exit(1);
        }
        (Some(_), false) => {
            say(app, MessageDialogKind::Error, &text);
            std::process::exit(1);
        }
        (None, true) => "Update now",
        (None, false) => "Check for updates",
    };
    let go = app
        .dialog()
        .message(&text)
        .kind(MessageDialogKind::Error)
        .title("MultiZone couldn't start")
        .buttons(MessageDialogButtons::OkCancelCustom(offer.into(), "Quit".into()))
        .blocking_show();
    if !go {
        std::process::exit(1);
    }

    let running = env!("CARGO_PKG_VERSION");
    let checked = tauri::async_runtime::block_on(async {
        let first = app.updater().map_err(|e| e.to_string())?.check().await;
        let Err(first) = first else { return first.map_err(|e| e.to_string()) };
        // No credentials first; the token only if GitHub says "not visible".
        let endpoint = app.config().plugins.0.get("updater").and_then(|c| c["endpoints"][0].as_str().map(String::from));
        let auth = match endpoint {
            Some(url) => crate::updater_access::retry_authorization(&url).await,
            None => None,
        };
        match auth {
            Some(auth) => app.updater_builder().header("Authorization", auth).and_then(|b| b.build()).map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string()),
            None => Err(first.to_string()),
        }
    });
    let update = match checked {
        Ok(Some(update)) => update,
        Ok(None) if newer_data => {
            // The plugin only offers strictly newer versions, so "none" means no
            // release yet knows this data — a dev build wrote it.
            let open = app
                .dialog()
                .message(format!(
                    "No published release is newer than {running}, so the data on this \
                     machine was most likely written by a development build that is ahead \
                     of every release.\n\nRun that build again, or wait for the next \
                     release. Your data has not been changed."
                ))
                .kind(MessageDialogKind::Warning)
                .title("MultiZone — no newer release")
                .buttons(MessageDialogButtons::OkCancelCustom(
                    "Open releases page".into(),
                    "Quit".into(),
                ))
                .blocking_show();
            if open {
                let _ = opener::open_browser(RELEASES_URL);
            }
            std::process::exit(1);
        }
        Ok(None) => {
            say(
                app,
                MessageDialogKind::Info,
                &format!("{running} is the latest release, so updating will not fix this."),
            );
            std::process::exit(1);
        }
        Err(e) => {
            tracing::error!("startup update check failed: {e}");
            say(app, MessageDialogKind::Error, &format!("Couldn't check for updates.\n\n{}", explain(&e)));
            std::process::exit(1);
        }
    };

    // Native dialogs cannot show progress, so this one only says the download
    // has started; it is non-blocking and the process exits under it once the
    // installer (which shows its own progress) takes over.
    app.dialog()
        .message(format!(
            "Downloading MultiZone {}…\n\nThe installer opens when the download \
             finishes, and MultiZone restarts after it. You can close this message.",
            update.version
        ))
        .title("MultiZone — updating")
        .show(|_| {});
    let installed = tauri::async_runtime::block_on(async {
        let mut update = update;
        let first = update.download_and_install(|_, _| {}, || {}).await;
        let Err(_) = first else { return first };
        match crate::updater_access::retry_authorization(update.download_url.as_str()).await {
            Some(auth) => match reqwest::header::HeaderValue::from_str(&auth) {
                Ok(v) => {
                    update.headers.insert(reqwest::header::AUTHORIZATION, v);
                    update.download_and_install(|_, _| {}, || {}).await
                }
                Err(_) => first,
            },
            None => first,
        }
    });
    match installed {
        // Windows never gets here: the plugin runs the installer and exits.
        Ok(()) => app.restart(),
        Err(e) => {
            tracing::error!("startup update failed: {e}");
            say(
                app,
                MessageDialogKind::Error,
                &format!(
                    "Couldn't install the update.\n\n{}\n\nYour data has not been changed.",
                    explain(&e.to_string())
                ),
            );
            std::process::exit(1);
        }
    }
}

fn say(app: &AppHandle, kind: MessageDialogKind, text: &str) {
    app.dialog()
        .message(text)
        .kind(kind)
        .title("MultiZone couldn't start")
        .blocking_show();
}

/// SQLite's "disk is full" with what to do about it. Each step of an upgrade is done whole or not at all.
fn no_room(raw: &str) -> Option<String> {
    raw.contains("disk is full").then(|| "There is no room left on the disk. Make some room, then open MultiZone again. Your data has not been lost.".into())
}

/// Why this build cannot update itself, or `None` when it can.
///
/// A dev build's updater would replace the installed app, not the dev binary.
fn cannot_update(debug: bool) -> Option<&'static str> {
    if debug {
        Some("Updating from here is only available in installed builds.")
    } else {
        None
    }
}

/// The updater's error in words that name a cause — the subset of
/// `useUpdater.ts`'s `explain` that applies before any UI exists.
fn explain(raw: &str) -> String {
    let lower = raw.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
    if has(&["401", "403", "unauthorized", "forbidden", "bad credentials"]) {
        "MultiZone isn't authorised to fetch updates. Its access token has most likely \
         expired or been revoked — a new build with a fresh token is needed."
            .into()
    } else if has(&["valid release json", "404", "not found"]) {
        "No update manifest or installer was found on GitHub.".into()
    } else if has(&["signature", "verif"]) {
        "The update's signature didn't match, so it was not installed.".into()
    } else if has(&["dns", "connect", "timed out", "timeout", "unreachable", "network"]) {
        "Couldn't reach GitHub. Check your connection and try again.".into()
    } else {
        raw.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_installed_builds_can_update() {
        assert!(cannot_update(true).unwrap().contains("installed builds"));
        assert_eq!(cannot_update(false), None);
    }

    #[test]
    fn a_damaged_database_is_told_in_plain_words() {
        let dir = tempfile::tempdir().unwrap();
        let text = damaged_text(dir.path());
        assert!(text.contains("is damaged") && text.contains("Nothing was deleted") && text.contains(&dir.path().join("multizone.db").display().to_string()), "{text}");
        assert!(!text.contains("malformed") && !text.contains("copy"), "{text}");
        std::fs::write(dir.path().join("multizone.db-before-upgrade"), "a copy").unwrap();
        let text = damaged_text(dir.path());
        assert!(text.contains("multizone.db-before-upgrade") && text.contains("open MultiZone again"), "{text}");
        assert!(fresh_text(&damaged::free_name(dir.path())).contains("multizone.db-damaged-20"));
    }

    #[test]
    fn a_full_disk_says_what_to_do() {
        assert!(no_room("migration error: while executing migrations: error returned from database: (code: 13) database or disk is full").unwrap().contains("Make some room"));
        assert!(no_room("migration error: something else").is_none());
    }

    #[test]
    fn updater_errors_name_a_cause() {
        assert!(explain("status 401 Bad credentials").contains("authorised"));
        assert!(explain("Could not fetch a valid release JSON from the remote").contains("manifest"));
        assert!(explain("signature verification failed").contains("signature"));
        assert!(explain("error sending request: dns error").contains("reach GitHub"));
        assert_eq!(explain("disk full"), "disk full");
    }
}
