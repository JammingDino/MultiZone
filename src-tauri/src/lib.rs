//! The crate has two shapes.
//!
//! On the desktop it is the whole app: the database, the agentic loop, MCP, the
//! knowledge index, the file tools, the HTTP API. On a phone (0.24) it is the
//! chat part of the same backend, in-process — see [`mobile`] and
//! docs/PHONE_STANDALONE.md. The modules still marked `#[cfg(desktop)]` below
//! are the honest statement of what a phone cannot carry.

// The phone never starts the desktop's background jobs (schedules, MCP, the
// knowledge watcher, the tray), so their entry points are unused there.
#![cfg_attr(mobile, allow(dead_code))]

#[cfg(mobile)]
mod mobile;
#[cfg(test)]
mod test_sqlite;

mod api;
mod pins;
mod install_link;
mod approvals;
mod questions;
mod help;
mod keep_alive;
mod share_intake;
mod phone_notify;
mod win_toast;
mod graphics;
#[cfg(windows)]
mod jumplist;
mod audio;
mod checkpoints;
mod checks;
mod turn_changes;
mod db;
mod claude_import;
mod diffs;
#[cfg(desktop)]
mod dropbridge;
mod grants;
#[cfg(desktop)]
mod launch;
mod instructions;
mod knowledge;
mod brain;
mod brain_mail;
mod brain_people;
mod brain_snippet;
mod llm;
// Fallback zones coming back on their own (0.22).
mod fallback;
mod local_stt;
mod mcp;
mod ocr;
mod plans;
mod project_setup;
// Meeting notebook (docs/NOTEBOOK.md): recordings, transcripts with speakers, write-ups and reminders.
mod diarise;
mod notebook;
mod reminders;
mod preview;
mod remote;
mod repomap;
mod runs;
mod schedule;
mod triggers;
mod google;
mod own_data;
mod secret_store;
mod secrets;
mod goal_estimate;
mod goal_templates;
mod goal_wait;
mod goal_week;
mod goals;
mod grid;
mod handover;
mod limit_resume;
mod provider_queue;
mod sync;
mod wake;
mod usage_history;
mod usage_review;
mod zone_snapshot;
mod search;
mod calc;
mod chat_lock;
mod study;
// Deep research with one agent (0.22.x): a search budget and a cited answer.
mod research;
mod research_team;
mod review;
// The optional reviewer (0.24): a read-only check of each response that changed files.
mod reviewer;
// Sub-agents only when asked (0.24): a zone toggle and an app default.
mod agent_gate;
// Compete mode (0.23.3): candidates fix one issue in copies; tests pick.
mod compete;
mod board_snapshot;
mod speed;
mod pdf_bridge;
mod skillpacks;
mod tools;
mod util;
mod commands;
mod ipc;
mod state;
mod theme;
mod error;
mod events;
mod stt_api;
mod transcode;
#[cfg(desktop)]
mod background;
#[cfg(desktop)]
mod tray;
#[cfg(target_os = "macos")]
mod app_menu;
mod archive;
mod quick;
#[cfg(desktop)]
mod window_bounds;
#[cfg(desktop)]
mod reveal;
#[cfg(desktop)]
mod updating;
// Starter zones that 0.23.1's browser-mode setup made twice (5 Dec).
mod starter_dedupe;
mod tts_api;
#[cfg(desktop)]
mod startup_failure;
mod undelete;
mod unsaved;
#[cfg(desktop)]
mod updater_access;
mod updater_token;
#[cfg(desktop)]
mod screen_lock;
mod sandbox;
mod secret_places;
mod key_guard;
mod browser;
#[cfg(desktop)]
mod perf;

#[cfg(desktop)]
use state::AppState;
#[cfg(desktop)]
use tauri::Manager;
#[cfg(desktop)]
use tracing_subscriber::EnvFilter;

/// The threads everything async runs on. A chat turn polls its whole chain in one go (send, turn, tool, web request); with
/// an agent's browser at the end that came to 2.1 MB in a debug build, over tokio's 2 MB, and the app went down with it.
/// Address space only: a thread takes up what it has touched.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().enable_all().thread_stack_size(8 << 20).build().expect("the async runtime starts")
}

/// First thing in both `run`s: Tauri makes a runtime of its own at the first use of one.
fn use_runtime() {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    tauri::async_runtime::set(RUNTIME.get_or_init(runtime).handle().clone());
}

#[test]
fn a_deep_turn_fits_its_thread() {
    // Measured, not counted: a debug build keeps several copies of a frame.
    #[inline(never)]
    fn deep(top: usize) -> usize {
        let frame = [1u8; 4096];
        let used = top.saturating_sub(std::hint::black_box(&frame).as_ptr() as usize);
        if used > 6 << 20 { used } else { deep(top).max(frame[0] as usize) }
    }
    let rt = runtime();
    let used = rt.block_on(rt.spawn(async { let top = 0u8; deep(std::hint::black_box(&top) as *const u8 as usize) })).unwrap();
    assert!(used > 6 << 20);
}

/// The mobile entry point. Android and iOS call this instead of `main`.
#[cfg(mobile)]
#[tauri::mobile_entry_point]
pub fn run() {
    use_runtime();
    mobile::run();
}

/// Keep only the end of a log that has grown past 5 MB: nothing else ever empties it. In place, as a second launch gets
/// here while the first copy still writes to it.
#[cfg(any(test, all(desktop, not(debug_assertions))))]
fn trim_log(path: &std::path::Path) {
    use std::io::{Read, Seek, SeekFrom};
    const MOST: u64 = 5 << 20;
    const KEEP: i64 = 1 << 20;
    let mut end = Vec::new();
    let read = std::fs::File::open(path).and_then(|mut f| {
        if f.metadata()?.len() <= MOST {
            return Ok(0);
        }
        f.seek(SeekFrom::End(-KEEP))?;
        f.read_to_end(&mut end)
    });
    if read.is_ok_and(|n| n > 0) {
        let line = end.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1);
        let _ = std::fs::write(path, &end[line..]);
    }
}

#[cfg(test)]
#[test]
fn a_log_is_cut_to_its_end_once_it_is_big() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("multizone.log");
    trim_log(&log);
    assert!(!log.exists());
    std::fs::write(&log, "a line\n").unwrap();
    trim_log(&log);
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "a line\n");
    std::fs::write(&log, format!("{}last\n", "an older line\n".repeat(400_000))).unwrap();
    trim_log(&log);
    let left = std::fs::read_to_string(&log).unwrap();
    assert!(left.len() <= 1 << 20 && left.starts_with("an older line\n") && left.ends_with("line\nlast\n"));
}

#[cfg(all(desktop, not(debug_assertions)))]
fn install_panic_hook(path: std::path::PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        let entry = format!(
            "[{}] {info}\n{backtrace}\n",
            chrono::Local::now().to_rfc3339()
        );
        // Best-effort: the dedicated crash file is easy to point users at, and
        // the same message goes to the rolling log for context.
        let _ = std::fs::write(&path, &entry);
        tracing::error!("panic: {info}");
    }));
}

/// The updater plugin. It sends no credentials: the repository is public. A
/// retry with the built-in token, if GitHub says "not visible", is made per
/// request (see `updater_access`).
#[cfg_attr(mobile, allow(dead_code))]
#[cfg(desktop)]
fn build_updater_plugin<R: tauri::Runtime>(
) -> tauri::plugin::TauriPlugin<R, tauri_plugin_updater::Config> {
    tauri_plugin_updater::Builder::new().build()
}

/// The desktop entry point, called by `main`.
#[cfg(desktop)]
pub fn run() {
    util::children::mark();
    use_runtime();
    // From here on the app counts as up: a file or a call that comes while it is still starting is not one it missed.
    triggers::started();
    let filter =
        || EnvFilter::from_default_env().add_directive("multizone=debug".parse().unwrap());

    // Release builds use `windows_subsystem = "windows"` (see main.rs), which
    // detaches the process from any parent console — so running the installed
    // app from a terminal prints nothing and panics are invisible. Route logs
    // and crashes to files in the temp dir instead, so a failed launch on
    // another machine is diagnosable: look for `multizone.log` and
    // `multizone_crash.txt` in %TEMP%.
    // Only release builds log to a file; this keeps cargo from calling the crate unused in debug ones.
    #[cfg(debug_assertions)]
    use tracing_appender as _;
    #[cfg(not(debug_assertions))]
    let _log_guard = {
        let log_dir = std::env::temp_dir();
        install_panic_hook(log_dir.join("multizone_crash.txt"));
        trim_log(&log_dir.join("multizone.log"));
        let appender = tracing_appender::rolling::never(&log_dir, "multizone.log");
        // The default queue is 128,000 lines, allocated up front: 4 MB resident for a log that writes a few lines a minute.
        let (writer, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default().buffered_lines_limit(2048).finish(appender);
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(writer)
            .with_env_filter(filter())
            .init();
        // Held for the lifetime of run() so buffered logs flush on exit.
        guard
    };

    // Debug builds keep console logging for the dev loop.
    #[cfg(debug_assertions)]
    tracing_subscriber::fmt().with_env_filter(filter()).init();

    // Before any window: the web engine reads its graphics switch now (Windows; R27).
    graphics::apply_at_start();
    #[cfg(windows)]
    jumplist::install();
    perf::mark("main");
    tracing::info!("MultiZone {} starting", env!("CARGO_PKG_VERSION"));
    // A path on the command line (0.19.3) is parked for the window to pull once
    // it is listening — see `launch`. Read before the single-instance plugin
    // can hand this launch to a running copy, which then reads it itself.
    launch::capture_cold_start();

    // A test profile (MULTIZONE_PROFILE) runs beside the normal app on its own
    // data, so it must not hand itself over to whichever copy started first.
    let builder = tauri::Builder::default();
    let builder = if util::profile().is_some() {
        builder
    } else {
        // First, so a second launch is handed over before it initialises
        // anything of its own.
        builder
            .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
                // A failed start has hidden its window on purpose (see
                // `startup_failure`); showing it would show a UI with no state.
                if app.try_state::<AppState>().is_none() {
                    return;
                }
                // This launch wrote the graphics "trying" marker before handing over; it is not a start.
                graphics::handed_over(&app.state::<AppState>().app_data_dir);
                // Double-clicking the app again means "show me MultiZone", which
                // in browser mode is a tab rather than the window.
                if remote::local::browser_mode() {
                    remote::local::open_in_browser(app);
                } else {
                    tray::show_main(app);
                }
                // `multizone <path>` while already running opens a chat on it.
                launch::on_second_instance(app, &args, &cwd);
                // Windows and Linux hand a `multizone://install?url=…` link over as an argument.
                if let Some(link) = install_link::from_args(&args) {
                    install_link::handle(app, link);
                }
            }))
    };
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        // Auto-update from GitHub Releases (1.0). `process` is what lets the app
        // relaunch itself once an update is installed.
        .plugin(build_updater_plugin())
        .plugin(tauri_plugin_process::init())
        // OS notifications (0.14.3), for the two moments a run stops and waits
        // for a person: a tool approval and an `ask_user`. Both block the turn
        // indefinitely — the approval until its five-minute timeout auto-denies
        // and the sub-agent stalls with no visible cause — and both are most
        // likely to happen while the user is in another window, since the whole
        // point of a long agentic run is not watching it.
        .plugin(tauri_plugin_notification::init())
        // The quick assistant's system-wide shortcut (0.22.2) — see `quick`.
        .plugin(quick::plugin())
        // The main window's size and place across restarts — see `window_bounds`.
        .plugin(window_bounds::plugin())
        .plugin(perf::plugin())
        // A phone keeps its process alive while a chat is working — see `keep_alive`.
        .plugin(keep_alive::plugin())
        .plugin(share_intake::plugin())
        // Local files by URL, for the workspace viewer's HTML preview (0.17.9)
        // — see `preview`.
        .register_uri_scheme_protocol(preview::SCHEME, |_ctx, request| preview::serve(request))
        .setup(|app| {
            perf::mark("setup");
            let handle = app.handle().clone();
            {
                let h = handle.clone();
                tauri::Manager::resources_table(app).add(AtEnd(std::sync::Arc::new(move || {
                    // An ordinary quit has done it all, and its main thread waits here: asking a window would wait for ever.
                    if CLOSED.load(std::sync::atomic::Ordering::SeqCst) {
                        return;
                    }
                    commands::layout::windows::quitting();
                    window_bounds::save(&h);
                    close_up(&h);
                })));
            }
            // Paths for dropped files and folders (0.19.3), without giving up
            // the webview's own HTML5 drag-and-drop — see `dropbridge`.
            dropbridge::init(&handle);
            if let Some(w) = handle.get_webview_window("main") {
                reveal::hold_browser_keys(&w);
            }
            remote::joined::set_app(&handle);
            // Frames that fill themselves (The Grid, step 6) catch up when chats change.
            { let h = handle.clone(); tauri::Listener::listen(app, "chats-changed", move |_| grid::poke(&h)); }
            // ⌘M, ⌃⌘F and the Window menu, for a window with no title bar.
            #[cfg(target_os = "macos")]
            {
                app.set_menu(app_menu::build(&handle)?)?;
                app.on_menu_event(app_menu::on_event);
            }
            // The OS screen locking relocks chats unlocked at this machine.
            screen_lock::init(&handle);
            // Children the last run left behind when it crashed rather than quit.
            if let Ok(dir) = util::data_dir(&handle) {
                let _ = std::fs::create_dir_all(&dir);
                util::children::init(&dir);
                // A public link (Tailscale Funnel) the last run left on when it died.
                remote::funnel::clean_up_after_crash(&dir);
                // And the web app's tailnet address (`tailscale serve`), likewise.
                remote::tailnet::clean_up_after_crash(&dir);
            }
            tauri::async_runtime::block_on(async move {
                // `setup()` runs after the window exists, so panicking here shows
                // the user a window that opens and instantly closes, with the
                // reason buried in %TEMP%. Surface it instead — this is how the
                // cross-machine `VersionMismatch` crash stayed invisible for so
                // long. Reported before the process exits, not swallowed, and
                // with a way out — see `startup_failure`. Nothing below runs.
                let state = match updating::told(&handle, AppState::init(&handle)).await {
                    Ok(state) => state,
                    Err(e) => return startup_failure::handle(&handle, e),
                };
                handle.manage(state);
                perf::mark("state");
                tray::sync(&handle.state::<AppState>().db).await;
                quick::sync(&handle, &handle.state::<AppState>().db).await;
                chat_lock::sync_idle(&handle.state::<AppState>().db).await;
                commands::boards::sync_limits(&handle.state::<AppState>().db).await;
                take_up(&handle.state::<AppState>().db).await;
                {
                    let st = handle.state::<AppState>();
                    commands::skills::warn_duplicate_names(&st.db).await;
                    match starter_dedupe::run(&st.db, &st.app_data_dir.join("zone_library")).await {
                        Ok(log) => log.iter().for_each(|l| tracing::info!("{l}")),
                        Err(e) => tracing::warn!("starter zone cleanup: {e}"),
                    }
                    for id in compete::run::delete_orphaned_chats(&st.db).await {
                        commands::chats::after_delete(&st.db, &id).await;
                        tracing::info!("removed compete chat {id}: its lead chat was deleted");
                    }
                    compete::run::end_cut_off(&st.db).await;
                    let (db, copies) = (st.db.clone(), st.app_data_dir.join("compete"));
                    if !db::damaged::kept(&st.app_data_dir) {
                        tauri::async_runtime::spawn(async move { compete::run::sweep_orphans(&db, &copies).await });
                    }
                }
                let browser = remote::local::read_mode(&handle.state::<AppState>().db).await;
                let tray_ok = match tray::init(&handle) {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::warn!("no tray icon, so closing the window quits: {e}");
                        false
                    }
                };
                // The window is created hidden (tauri.conf.json) so that browser
                // mode (0.21) never flashes it. Without a tray icon there would be
                // no way back to the window, so then it shows regardless.
                let window = !(browser && tray_ok);
                if window {
                    tray::veil_main(&handle);
                }
                let restore = limit_resume::app_setting(&handle.state::<AppState>().db, "restoreWindow").await;
                window_bounds::restore(&handle, restore.as_bool().unwrap_or(true));
                // The extra windows open at the last quit, where they were (desktop).
                commands::layout::windows::restore(&handle);
                if window {
                    // Open, but seen only once its page has drawn (`reveal`, which marks "shown").
                    tray::raise_main(&handle);
                } else {
                    remote::local::open_in_browser(&handle);
                }
                perf::mark("opened");
                graphics::started_ok(&handle.state::<AppState>().db, &handle.state::<AppState>().app_data_dir).await;
                // Nothing below is needed to draw the window, and the page cannot load while this thread is busy (its
                // own files are served from here), so the rest starts alongside it.
                tauri::async_runtime::spawn(async move {
                    // Triggers (docs/TRIGGERS.md): folder watches, the clock (schedules too) and the mail pollers. Started
                    // after the state is managed, since a firing needs the database and the engine.
                    triggers::start(handle.clone());
                    // The goal engine runs on the computer; a phone only shows goals it was synced.
                    #[cfg(desktop)]
                    goals::start(handle.clone());
                    // Continues chats that stopped at a usage limit, at its reset (0.23.0).
                    limit_resume::start(handle.clone());
                    // Reminders from notebook to-dos (and the API), and audio left by deleted boards.
                    reminders::start(handle.clone());
                    notebook::sweep(&handle);
                    // Deleted, and the app was closed by force before the time for Undo was over.
                    tauri::async_runtime::spawn({ let h = handle.clone(); async move { undelete::finish(&h, None).await } });
                    // Encrypts locked chats nobody has open (0.21), first of all
                    // any a crash left decrypted.
                    chat_lock::start_sealer(handle.clone());
                    // Temporary files of an app that ended without removing them.
                    std::thread::spawn({
                        let pages = handle.path().app_cache_dir().map(|d| d.join("print"));
                        move || {
                            let left = util::temp_file::sweep(&std::env::temp_dir(), false) + pages.map_or(0, |d| util::temp_file::sweep(&d, true));
                            if left > 0 {
                                tracing::info!("{left} temporary files left by a crash removed");
                            }
                        }
                    });
                    db::words::start(handle.state::<AppState>().db.clone());
                    // A SIGTERM (logout, `kill`, a service manager) ends the process
                    // without Tauri's Exit event, leaving terminals running; quit the
                    // normal way instead so they are stopped.
                    #[cfg(unix)]
                    {
                        let h = handle.clone();
                        tauri::async_runtime::spawn(async move {
                            use tokio::signal::unix::{signal, SignalKind};
                            if let Ok(mut term) = signal(SignalKind::terminate()) {
                                term.recv().await;
                                h.exit(0);
                            }
                        });
                    }
                    // Launch the HTTP API server if the user has enabled it.
                    commands::api::start_if_enabled(&handle).await;
                    // A phone on its own with a paired computer catches up (phase B).
                    sync::kick(&handle);
                    // Bring every enabled MCP server up (0.14.0). Returns as soon as
                    // the servers are read from the database — each connection runs
                    // in its own task, so npx starting three stdio servers is not in
                    // front of the first window paint.
                    commands::mcp::start_enabled(&handle).await;
                    // Start the knowledge directory watcher (live auto re-index).
                    {
                        let st = handle.state::<AppState>();
                        knowledge::watcher::init(st.db.clone(), st.http.clone(), handle.clone());
                        // The second brain's index, fed by the change log. A phone asks the computer's.
                        #[cfg(desktop)]
                        brain::start(st.db.clone(), st.http.clone());
                        // Markdown two-way sync watcher (0.7.2): pulls external `.md`
                        // edits in the mirror folder back into the DB.
                        commands::mirror::init(st.db.clone(), handle.clone());
                        // Bring the checkpoint store back under its retention
                        // limits (0.10.0). Detached: a store with thousands of
                        // blobs is a few hundred milliseconds of file deletion,
                        // which the first window paint should not wait for.
                        let db = st.db.clone();
                        tauri::async_runtime::spawn(async move {
                            match checkpoints::prune_to_settings(&db).await {
                                Ok(out) if out.removed_checkpoints > 0 => tracing::info!(
                                    "checkpoint retention: dropped {} checkpoint(s), freed {} bytes",
                                    out.removed_checkpoints,
                                    out.freed_bytes
                                ),
                                Ok(_) => {}
                                Err(e) => tracing::warn!("checkpoint prune failed: {e}"),
                            }
                        });
                    }
                    knowledge::watcher::resync().await;
                    tauri::async_runtime::spawn(knowledge::watcher::catch_up());
                    commands::mirror::resync().await;
                });
            });
            perf::mark("setup done");
            Ok(())
        })
        // A window left hidden at launch (browser mode) is told so once its
        // page is up; at setup the webview is not there yet to be told.
        .on_page_load(|webview, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished)
                && webview.label() == "main"
                && !webview.window().is_visible().unwrap_or(true)
            {
                background::set_hidden(webview.app_handle(), true);
            }
        })
        .on_window_event(|window, event| {
            // The quick window is only ever put away, never closed: the
            // shortcut brings the same one back.
            if window.label() == quick::LABEL {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
                return;
            }
            // An extra window (docs/MULTI_WINDOW.md): closed by the user, its tabs go back
            // to the main window; moved or resized, its bounds are saved.
            if window.label().starts_with(commands::layout::PREFIX) {
                match event {
                    tauri::WindowEvent::CloseRequested { .. } => commands::layout::windows::return_tabs(window.app_handle(), window.label()),
                    tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => commands::layout::windows::save(window.app_handle()),
                    _ => {}
                }
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if tray::hide_on_close() {
                    api.prevent_close();
                    tray::hide_main(window.app_handle());
                } else {
                    // The page goes with its window: what it is about to save goes first (`ExitRequested`).
                    if unsaved::quit_waits() {
                        api.prevent_close();
                    }
                    // The quick window, hidden rather than closed, would otherwise
                    // keep a windowless app running once the main one is gone.
                    window.app_handle().exit(0);
                }
            }
            background::on_window_event(window, event);
        })
        .invoke_handler(invoke_handler())
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, event| {
            // macOS hands a clicked `multizone://install?url=…` link over here.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &event {
                if _app.try_state::<AppState>().is_some() {
                    for u in urls {
                        if install_link::parse(u.as_str()).is_some() {
                            install_link::handle(_app, u.to_string());
                        }
                    }
                }
            }
            // macOS: clicking the Dock icon brings the window back from the
            // tray, the way the menu-bar icon and a second launch do.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                if _app.try_state::<AppState>().is_some() {
                    if remote::local::browser_mode() {
                        remote::local::open_in_browser(_app);
                    } else {
                        tray::show_main(_app);
                    }
                }
            }
            // Terminals outlive the turn that started them by design, so nothing
            // else takes them down. On Windows a child is not killed with its
            // parent either, which would leave a dev server holding its port with
            // no window left to stop it from.
            // Quitting keeps the extra windows for the next launch, rather than closing them one by one.
            if let tauri::RunEvent::ExitRequested { code, api, .. } = &event {
                commands::layout::windows::quitting();
                // Here, as past this point only a Mac still serves the page. A restart can't be put off here: `app_restart` waits.
                if *code != Some(tauri::RESTART_EXIT_CODE) && unsaved::quit_waits() {
                    api.prevent_exit();
                    let (app, code) = (_app.clone(), code.unwrap_or(0));
                    tauri::async_runtime::spawn(async move {
                        unsaved::settled().await;
                        app.exit(code);
                    });
                }
            }
            if let tauri::RunEvent::Exit = event {
                serving_the_page(|| close_up(_app));
            }
        });
}

/// Does what quitting has left to do. On a Mac an answer to the page waits for the main thread, so a quit that kept that thread
/// for itself while the page was still loading left every worker waiting for it, and the app never ended: there it goes on
/// serving the page meanwhile.
#[cfg(target_os = "macos")]
fn serving_the_page(work: impl FnOnce() + Send) {
    use std::ffi::c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: u8) -> i32;
    }
    std::thread::scope(|s| {
        let work = s.spawn(work);
        while !work.is_finished() {
            // SAFETY: on the main thread, where the app's `run` calls this; the mode is CoreFoundation's own.
            unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.005, 0) };
        }
    });
}
#[cfg(not(target_os = "macos"))]
fn serving_the_page(work: impl FnOnce()) {
    work()
}

#[cfg(desktop)]
static CLOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What quitting does last, once.
#[cfg(desktop)]
fn close_up(app: &tauri::AppHandle) {
    if CLOSED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    // ⌘Q and the Dock's Quit come straight here.
    tauri::async_runtime::block_on(unsaved::settled());
    util::children::quitting();
    // A file that is being changed is changed whole, and how it was left noted.
    tauri::async_runtime::block_on(checkpoints::settled(None));
    tauri::async_runtime::block_on(tools::terminal::shutdown_all());
    // The agent's browsers go too, and their throwaway profiles with them.
    tauri::async_runtime::block_on(browser::close_all());
    // A chat left unlocked must not stay decrypted on disk after quitting.
    if let Some(st) = app.try_state::<AppState>() {
        tauri::async_runtime::block_on(put_away(&st.db, undelete::finish_quitting(app)));
    }
    local_stt::shutdown();
    util::children::stop_all();
    // A public link must not outlive the app.
    remote::funnel::off_on_exit();
    // Nor the web app's tailnet address: only the serve config the app added.
    remote::tailnet::off_on_exit();
}

/// At start, on the computer and on a phone: what the last close cut off. An answer as far as it was saved, a plan that still
/// read as running, and messages that waited for their turn.
async fn take_up(db: &sqlx::SqlitePool) {
    if let Err(e) = commands::messages::partial::recover(db).await {
        tracing::warn!("answers cut off by the last close were not kept: {e}");
    }
    if let Err(e) = plans::settle_after_restart(db).await {
        tracing::warn!("plans cut off by the last close still read as running: {e}");
    }
    commands::pending::restore(db).await;
}

/// What quitting has left to do in the database, on the computer and on a phone, once turns add nothing more
/// (`util::children::quitting`). `deleting`: what waited for its Undo. Nobody else can write afterwards.
async fn put_away(db: &sqlx::SqlitePool, deleting: impl std::future::Future<Output = ()>) {
    use std::time::{Duration, Instant};
    commands::messages::partial::save_now(db).await;
    if let Err(e) = commands::messages::partial::recover(db).await {
        tracing::warn!("an answer cut off by quitting is kept for the next start: {e}");
    }
    deleting.await;
    let db = db::only_ours(db, Duration::from_secs(2)).await;
    chat_lock::seal_on_exit(&db).await;
    // In a very large library the rest is done after the next start.
    let _ = db::words::clear(&db, commands::now_ts() + db::words::SOON, Some(Instant::now() + Duration::from_secs(2))).await;
    // Last, so that a copy of multizone.db alone holds everything. Cut short it is harmless: the next start goes on from the log.
    let _ = tokio::time::timeout(Duration::from_secs(2), db::empty_log(&db)).await;
}

#[cfg(test)]
mod close_tests {
    use crate::chat_lock::{tests_support, unlock_as, Holder};
    use crate::commands::messages::partial::{keep, Answer, Said};

    /// Quitting closes every unlock there is and takes every answer being written, so this has a process of its own.
    #[tokio::test]
    async fn a_close_loses_no_words_and_leaves_none_readable() {
        let out = crate::util::program::quiet(std::env::current_exe().unwrap()).args(["--exact", "close_tests::alone", "--ignored"]).output().await.unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&out.stderr));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "run by the test above"]
    async fn alone() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'x', 0, 0)").execute(&db).await.unwrap();
        tests_support::lock_and_seal(&db, "c", "pw").await;
        assert!(unlock_as(&db, &Holder::Window, "c", "pw").await.unwrap());
        let said = Said::default();
        let answer = Answer { message_id: "a".into(), chat_id: "c".into(), turn_id: "t".into(), zone_id: None, active_zone_id: None };
        let _keeper = keep(&db, answer, said.clone());
        said.lock().unwrap().0.push_str("the last wordsteel");
        let writer = tokio::spawn({
            let db = db.clone();
            async move {
                for n in 0.. {
                    let step = sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'c', 'assistant', '[{\"type\":\"text\",\"text\":\"wordsteel\"}]', 0)");
                    if step.bind(format!("s{n}")).execute(&db).await.is_err() {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                }
            }
        });
        super::put_away(&db, async {}).await;
        writer.await.unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        let readable: i64 = sqlx::query_scalar("SELECT (SELECT COUNT(*) FROM messages WHERE content LIKE '%wordsteel%') + (SELECT COUNT(*) FROM partial_answers)").fetch_one(&db).await.unwrap();
        assert_eq!(readable, 0);
        assert!(unlock_as(&db, &Holder::Window, "c", "pw").await.unwrap());
        let words: String = sqlx::query_scalar("SELECT content FROM messages WHERE id = 'a'").fetch_one(&db).await.unwrap();
        assert!(words.contains("the last wordsteel"));

        // Ended by force instead: the next start takes up what was saved.
        sqlx::query("INSERT INTO partial_answers (message_id, chat_id, turn_id, content, reasoning, at) VALUES ('b', 'c', 't2', 'as far as it came', '', 1)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO pending_messages (id, chat_id, text, hidden, mode, asks_first, seq, state) VALUES ('p', 'c', 'and then', '[]', 'next', 0, 1, 'queued')").execute(&db).await.unwrap();
        super::take_up(&db).await;
        let words: String = sqlx::query_scalar("SELECT content FROM messages WHERE id = 'b'").fetch_one(&db).await.unwrap();
        assert!(words.contains("as far as it came"));
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT state FROM pending_messages").fetch_one(&db).await.unwrap(), "held");
    }
}

/// Runs its closure when tauri clears its resources. On Windows the updater ends the app without `RunEvent::Exit`,
/// and that clearing is the one thing it does first. On a thread of its own: it clears from inside the async runtime.
#[cfg(desktop)]
struct AtEnd<F: Fn() + Send + Sync + 'static>(std::sync::Arc<F>);
#[cfg(desktop)]
impl<F: Fn() + Send + Sync + 'static> tauri::Resource for AtEnd<F> {}
#[cfg(desktop)]
impl<F: Fn() + Send + Sync + 'static> Drop for AtEnd<F> {
    fn drop(&mut self) {
        let (end, (done, wait)) = (self.0.clone(), std::sync::mpsc::channel());
        std::thread::spawn(move || {
            end();
            let _ = done.send(());
        });
        // A step that hangs must not hold up the update for ever.
        let _ = wait.recv_timeout(std::time::Duration::from_secs(20));
    }
}

#[cfg(all(test, desktop))]
mod at_end_tests {
    #[tokio::test]
    async fn closing_steps_can_wait_on_async_work_when_the_updater_clears_from_inside_the_runtime() {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        drop(super::AtEnd(std::sync::Arc::new(move || {
            tauri::async_runtime::block_on(tokio::task::yield_now());
            tx.lock().unwrap().send(()).unwrap();
        })));
        rx.try_recv().expect("done before the drop returned");
    }
}

/// Every command the window can invoke, on the computer and on the phone (the
/// phone's own backend, docs/PHONE_STANDALONE.md). The few that need a desktop
/// window are `#[cfg(desktop)]`; the rest answer on a phone as on a computer.
fn invoke_handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    let handler: fn(ipc::Invoke) -> bool = tauri::generate_handler![
        #[cfg(mobile)]
        mobile::discover_desktops,
        #[cfg(desktop)]
        updater_access::updater_retry_authorization,
        sync::sync_now,
        wake::wake_computer,
        sync::sync_give_back,
        sync::sync_status,
        commands::providers::list_providers,
        commands::providers::upsert_provider,
        commands::providers::delete_provider,
        commands::providers::fetch_models,
        commands::zones::list_zones,
        commands::zones::keep_zone,
        commands::zones::upsert_zone,
        commands::zones::delete_zone,
        commands::zones::list_zone_fallbacks,
        commands::zones::probe_zone,
        commands::zones::return_zone,
        commands::zones::thinking_profile,
        commands::chats::list_chats,
        archive::set_chat_archived,
        undelete::restore_chat,
        undelete::restore_project,
        commands::chats::home_chats,
        commands::search::search_messages,
        commands::brain::brain_search,
        commands::brain::brain_ask,
        commands::brain::brain_status,
        commands::brain::brain_refresh,
        commands::brain::brain_facts,
        commands::brain::brain_delete_fact,
        commands::brain::brain_set_optout,
        commands::brain::brain_mail_sources,
        commands::brain::brain_mail_set_source,
        commands::brain::brain_mail_get,
        commands::brain::brain_entities,
        commands::brain::brain_entity,
        commands::brain::brain_entity_update,
        commands::brain::brain_entity_merge,
        commands::runs::list_saved_runs,
        commands::runs::upsert_saved_run,
        commands::runs::delete_saved_run,
        commands::runs::render_saved_run,
        commands::schedules::list_scheduled_runs,
        commands::schedules::upsert_scheduled_run,
        commands::schedules::delete_scheduled_run,
        commands::schedules::run_scheduled_now,
        commands::triggers::list_triggers,
        commands::triggers::upsert_trigger,
        commands::triggers::delete_trigger,
        commands::triggers::set_trigger_enabled,
        commands::triggers::fire_trigger,
        commands::triggers::list_trigger_runs,
        commands::triggers::answer_trigger_approval,
        commands::triggers::retry_trigger_run,
        commands::triggers::stop_trigger_run,
        commands::triggers::google_status,
        commands::triggers::google_connect,
        commands::triggers::google_disconnect,
        commands::connections::find_local_services,
        commands::connections::check_connection,
        commands::secrets::list_secrets,
        commands::secrets::add_secret,
        commands::secrets::update_secret,
        commands::secrets::delete_secret,
        commands::secrets::keychain_status,
        commands::secrets::ask_keychain,
        commands::projects::setup_new_project,
        commands::projects::draw_project_icon,
        commands::projects::list_generated_icons,
        commands::projects::delete_generated_icon,
        commands::projects::add_project_sources,
        commands::projects::add_project_url,
        commands::study::study_overview,
        commands::study::list_study_tools,
        commands::study::get_study_set,
        commands::study::study_probe,
        commands::study::due_study_cards,
        commands::study::review_study_card,
        commands::study::answer_study_question,
        commands::study::delete_study_set,
        commands::study::update_study_cheatsheet,
        commands::study::get_study_scratchpad,
        commands::study::write_study_scratchpad,
        commands::mcp::list_mcp_resources,
        commands::mcp::read_mcp_resource,
        commands::mcp::list_mcp_prompts,
        commands::mcp::get_mcp_prompt,
        commands::chats::create_chat,
        commands::chats::rename_chat,
        pins::set_chat_pinned,
        pins::set_board_pinned,
        commands::chats::set_chat_zone,
        commands::chats::set_chat_smart,
        commands::messages::set_chat_spend_limit,
        commands::plans::set_chat_plan_mode,
        commands::plans::set_chat_plan_entry,
        commands::plans::list_plans,
        commands::plans::pending_plan,
        commands::plans::get_plan,
        commands::plans::approve_plan,
        commands::plans::reject_plan,
        commands::plans::discard_plan,
        commands::plans::continue_plan,
        commands::plans::update_plan_steps,
        commands::plans::skip_plan_step,
        commands::plans::request_plan_stop,
        commands::plans::plan_tree,
        commands::plans::list_session_events,
        commands::chats::set_chat_project,
        commands::chats::set_chat_project_context,
        commands::chats::get_chat_tags,
        commands::chats::get_all_chat_tags,
        commands::chats::add_chat_tag,
        commands::chats::remove_chat_tag,
        commands::chats::set_chat_tag_context,
        commands::chats::get_chat_zones,
        commands::chats::add_perspective_zone,
        commands::chats::set_chat_models,
        commands::chats::remove_perspective_zone,
        commands::chats::set_chat_perspective_mode,
        commands::chats::get_chat_subagents,
        commands::chats::set_chat_subagents,
        commands::chats::get_subchat_tree,
        commands::chats::delete_chat,
        commands::chats::branch_chat,
        commands::chats::delete_messages_from,
        commands::chats::delete_participant_messages,
        commands::chats::get_messages,
        chat_lock::chat_lock_status,
        chat_lock::lock_chat,
        chat_lock::unlock_chat,
        chat_lock::chat_lock_activity,
        chat_lock::relock_chat,
        chat_lock::remove_chat_lock,
        chat_lock::set_app_lock_password,
        commands::chats::generate_title,
        commands::chats::compact_chat,
        commands::chats::set_chat_rolling_context,
        commands::chats::list_context_pins,
        commands::chats::delete_context_pin,
        commands::diagram::fix_diagram,
        commands::projects::list_projects,
        commands::projects::upsert_project,
        commands::projects::delete_project,
        commands::projects::list_tags,
        commands::projects::upsert_tag,
        commands::projects::delete_tag,
        commands::knowledge::set_project_kb_config,
        commands::knowledge::index_project_knowledge,
        commands::knowledge::get_knowledge_status,
        commands::knowledge::list_knowledge_documents,
        commands::knowledge::remove_knowledge_document,
        commands::knowledge::clear_project_knowledge,
        commands::knowledge::set_chat_knowledge,
        commands::knowledge::set_project_kb_default,
        commands::knowledge::get_global_kb,
        commands::knowledge::set_global_kb_config,
        commands::knowledge::index_global_knowledge,
        commands::knowledge::list_global_kb_documents,
        commands::knowledge::clear_global_knowledge,
        commands::skills::list_skills,
        commands::skills::list_skill_packs,
        commands::skills::list_skill_commands,
        commands::skills::invoke_skill,
        commands::skills::skill_packs_root,
        commands::skills::upsert_skill,
        commands::skills::set_skill_enabled,
        commands::skills::delete_skill,
        commands::mcp::list_mcp_servers,
        commands::mcp::upsert_mcp_server,
        commands::mcp::delete_mcp_server,
        commands::mcp::connect_mcp_server,
        commands::mcp::approve_mcp_server,
        commands::mcp::approve_mcp_servers,
        commands::mcp::revoke_mcp_server,
        commands::mcp::keep_mcp_tools,
        commands::mcp::disconnect_mcp_server,
        commands::mcp::set_mcp_tool_danger,
        commands::connectors::list_connectors,
        commands::connectors::install_connector,
        commands::connectors::import_connectors,
        commands::connectors::delete_connector,
        commands::connectors::diagnose_mcp_server,
        commands::memory::list_memories,
        commands::memory::count_memories,
        commands::memory::upsert_memory,
        commands::memory::delete_memory,
        commands::memory::pin_memory,
        commands::memory::move_memory,
        commands::memory::recall_memories,
        commands::library::list_library_entries,
        commands::library::upsert_library_entry,
        commands::library::fetch_zone_link,
        commands::library::delete_library_entry,
        commands::files::read_output_file,
        preview::allow_preview,
        preview::print_html,
        commands::files::open_path,
        commands::files::reveal_path,
        commands::messages::list_tool_functions,
        commands::messages::list_tool_presets,
        commands::messages::first_request,
        commands::layout::report_layout,
        commands::layout::get_layout,
        commands::layout::set_layout,
        commands::layout::show_tab,
        commands::layout::open_window,
        commands::layout::move_tab,
        commands::layout::close_window,
        commands::quick::quick_status,
        commands::quick::quick_window,
        commands::window::get_window,
        commands::window::clear_window_effects,
        commands::window::set_window,
        commands::quick::quick_chat,
        commands::quick::quick_open_in_main,
        commands::research::start_research,
        commands::research::list_research,
        commands::research::stop_research,
        commands::compete::start_compete,
        commands::compete::list_compete,
        commands::compete::get_compete,
        commands::compete::compete_diff,
        commands::compete::stop_compete,
        commands::compete::pick_compete,
        commands::reviews::list_reviews,
        commands::reviews::get_review,
        commands::reviews::dismiss_review,
        commands::share::get_chat_share,
        commands::share::start_chat_share,
        commands::share::update_chat_share,
        commands::share::end_chat_share,
        commands::share::remove_chat_guest,
        commands::share::chat_share_presence,
        commands::share::get_board_share,
        commands::share::start_board_share,
        commands::share::end_board_share,
        commands::share::set_chat_guest_access,
        commands::share::board_share_cursor,
        commands::share::join_board,
        commands::share::ask_host_agent,
        commands::share::get_host_agent,
        commands::goals::list_goals,
        commands::goals::get_goal,
        commands::goals::estimate_goal,
        commands::goals::list_goal_templates,
        commands::goals::create_goal_template,
        commands::goals::update_goal_template,
        commands::goals::delete_goal_template,
        commands::goals::save_goal_template,
        commands::goals::goals_summary,
        commands::goals::goal_summary,
        commands::goals::create_goal,
        commands::goals::pause_goal,
        commands::goals::goal_changes,
        commands::goals::apply_goal_changes,
        commands::goals::resume_goal,
        commands::goals::cancel_goal,
        commands::goals::delete_goal,
        commands::goals::check_in_goal,
        commands::goals::set_goal_items,
        commands::goals::answer_goal_card,
        commands::goals::retry_goal_item,
        commands::goals::goal_merge_preview,
        commands::goals::merge_goal,
        commands::boards::list_boards,
        commands::boards::get_board,
        commands::boards::create_board,
        commands::boards::update_board,
        commands::boards::update_board_json,
        commands::boards::add_board_card,
        commands::boards::add_board_goal,
        commands::boards::add_board_auto,
        commands::boards::fill_board_frame,
        commands::boards::make_the_grid,
        commands::boards::get_chat_tail,
        commands::boards::get_chat_handover,
        commands::boards::mark_chat_handover_sent,
        commands::boards::take_off_chat_handover,
        commands::boards::connect_board_arrow,
        commands::boards::delete_board,
        commands::boards::add_flowchart,
        commands::boards::calc_text,
        commands::boards::layout_board_tree,
        commands::boards::import_dpo_board,
        commands::boards::add_pdf_pages,
        commands::boards::list_board_versions,
        commands::boards::save_board_version,
        commands::boards::restore_board_version,
        commands::boards::copy_board_version,
        commands::boards::copy_joined_board,
        commands::boards::get_board_audio,
        commands::boards::get_board_picture,
        commands::boards::put_board_picture,
        notebook::list_notebooks,
        notebook::get_notebook,
        notebook::create_notebook,
        notebook::update_notebook,
        notebook::place_notebook_card,
        notebook::lay_out_notebook,
        notebook::delete_notebook,
        notebook::set_notebook_audio,
        notebook::get_notebook_audio,
        notebook::delete_notebook_audio,
        notebook::process_notebook,
        notebook::start_notebook_recording,
        notebook::stop_notebook_recording,
        notebook::notebook_recording_level,
        notebook::add_notebook_entry,
        notebook::update_notebook_entry,
        notebook::delete_notebook_entry,
        notebook::get_notebook_photo,
        notebook::list_reminders,
        notebook::create_reminder,
        notebook::update_reminder,
        notebook::schedule_reminder,
        notebook::run_reminder_automation,
        notebook::delete_reminder,
        commands::boards::set_board_audio,
        commands::boards::delete_board_audio,
        commands::tool_usage::get_tool_usage,
        commands::tool_usage::reset_tool_usage,
        commands::checkpoints::list_checkpoints,
        commands::checkpoints::list_turn_changes,
        commands::checkpoints::turn_change_diff,
        commands::checkpoints::restore_checkpoint,
        commands::checkpoints::checkpoints_since_message,
        commands::checkpoints::restore_to_message,
        commands::checkpoints::rewind_to_message,
        commands::checkpoints::rewind_forward,
        commands::checkpoints::rewind_status,
        commands::review::list_staged_edits,
        commands::review::chats_with_staged_edits,
        commands::review::apply_staged_edit,
        commands::review::discard_staged_edit,
        commands::review::apply_all_staged_edits,
        commands::review::discard_all_staged_edits,
        commands::checkpoints::checkpoint_usage,
        commands::checkpoints::prune_checkpoints,
        commands::usage::session_context_usage,
        commands::usage::lifetime_token_usage,
        usage_history::usage_by_project,
        commands::messages::send_message,
        commands::messages::regenerate_response,
        commands::messages::chat_turn_state,
        commands::messages::list_interrupted_runs,
        commands::messages::resume_run,
        limit_resume::get_limit_resume,
        limit_resume::list_limit_resumes,
        limit_resume::cancel_limit_resume,
        limit_resume::run_limit_resume_now,
        limit_resume::plan_usage,
        help::help_topics,
        usage_history::usage_history,
        usage_history::usage_trends,
        usage_history::usage_nudge_dismiss,
        usage_review::usage_review,
        zone_snapshot::get_zone_snapshot,
        zone_snapshot::refresh_zone_snapshot,
        commands::messages::regenerate_participant,
        commands::messages::cancel_stream,
        commands::pending::queue_chat_message,
        commands::pending::list_pending_messages,
        commands::pending::send_pending_message,
        commands::pending::discard_pending_message,
        commands::terminals::list_terminals,
        commands::terminals::read_terminal,
        commands::terminals::write_terminal,
        commands::terminals::stop_terminal,
        commands::browser::browser_view,
        commands::browser::browser_steps,
        commands::browser::browser_shot,
        commands::browser::browser_take_over,
        commands::browser::browser_window,
        commands::browser::browser_input,
        commands::browser::browser_close,
        commands::browser::browser_profiles,
        commands::browser::browser_wipe_profile,
        commands::terminals::start_terminal,
        commands::workspace::chat_working_dir,
        commands::workspace::grant_chat_path,
        commands::workspace::revoke_chat_path,
        commands::workspace::list_chat_paths,
        commands::workspace::stat_path,
        commands::workspace::path_context,
        #[cfg(desktop)]
        launch::take_pending_launch,
        claude_import::scan_claude_code,
        commands::workspace::list_dir,
        commands::workspace::recent_folders,
        commands::workspace::watch_dir,
        commands::workspace::read_workspace_file,
        commands::workspace::write_workspace_file,
        commands::workspace::create_workspace_file,
        commands::messages::respond_tool_approval,
        pdf_bridge::resolve_pdf_read,
        board_snapshot::resolve_board_snapshot,
        unsaved::changes_waiting,
        speed::speed_launch,
        speed::app_usage,
        speed::speed_report,
        graphics::graphics_status,
        speed::resolve_speed_report,
        #[cfg(desktop)]
        reveal::window_drawn,
        #[cfg(desktop)]
        dropbridge::drop_paths,
        commands::messages::update_message,
        commands::settings::get_setting,
        commands::settings::set_setting,
        commands::settings::patch_setting,
        commands::settings_bundle::export_settings,
        commands::settings_bundle::plan_settings_import,
        commands::settings_bundle::import_settings,
        commands::library_source::get_library_source,
        commands::library_source::set_library_source,
        commands::library_source::library_packs,
        commands::library_source::library_preview,
        commands::library_source::library_install,
        commands::library_source::library_update_preview,
        commands::library_source::library_update,
        commands::packs::export_pack,
        commands::packs::preview_pack,
        commands::packs::open_install_link,
        commands::packs::install_pack,
        commands::settings::get_db_stats,
        commands::settings::vacuum_database,
        commands::settings::count_old_results,
        commands::settings::delete_old_results,
        commands::settings::reset_database,
        commands::mirror::mirror_all_chats,
        commands::mirror::old_mirror_copies,
        commands::mirror::kept_edits,
        commands::mirror::delete_old_mirror_copies,
        commands::mirror::import_chat_from_markdown,
        commands::chat_import::import_chats,
        commands::chat_import::import_chats_upload,
        commands::attachments::upload_attachment,
        commands::attachments::save_pdf_attachment,
        commands::attachments::write_export_file,
        commands::attachments::write_export_bytes,
        commands::attachments::get_attachment_images,
        commands::api::apply_api_settings,
        commands::api::generate_api_token,
        commands::api::api_bind_state,
        commands::remote::remote_status,
        commands::remote::list_network_interfaces,
        commands::remote::list_paired_devices,
        commands::remote::revoke_paired_device,
        commands::remote::forget_paired_device,
        commands::remote::rename_paired_device,
        commands::remote::pairing_status,
        commands::remote::open_pairing,
        commands::remote::arm_pairing,
        commands::remote::close_pairing,
        commands::remote::browser_login_url,
        commands::messages::pending_approvals,
        commands::messages::app_call_words,
        commands::messages::pending_questions,
        commands::messages::answer_question,
        phone_notify::set_app_visible,
        win_toast::toast_show,
        win_toast::toast_clear,
        share_intake::take_share_intake,
        commands::voice::list_voice_input_devices,
        commands::voice::start_dictation,
        commands::voice::stop_dictation,
        commands::voice::retry_dictation,
        commands::voice::cancel_dictation,
        commands::voice::dictation_level,
        commands::voice::dictation_partial,
        commands::voice::synthesize_speech,
        commands::voice::summarize_for_speech,
        commands::voice::list_tts_voices,
        commands::voice::list_cloned_voices,
        commands::voice::create_cloned_voice,
        commands::voice::delete_cloned_voice,
        commands::voice::set_cloned_voice_text,
        commands::voice::transcribe_audio_file,
        commands::voice::transcribe_audio_upload,
        commands::voice::local_stt_status,
        commands::voice::install_local_stt,
        commands::voice::cancel_local_stt_install,
        commands::voice::remove_local_stt_model,
        commands::voice::remove_local_stt_gpu_engine,
    ];
    move |invoke| handler(invoke.into())
}
