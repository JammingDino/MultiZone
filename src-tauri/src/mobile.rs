//! The phone app (0.17.2; standalone since 0.24).
//!
//! Until 0.24 this was a window and nothing behind it: a remote for the
//! computer at home. Now the phone runs the chat backend in-process — the same
//! database, providers and commands as the desktop — and the remote is a
//! switch ("Connect to my computer") rather than the only way the app works.
//! See docs/PHONE_STANDALONE.md for the decisions behind it.
//!
//! What a phone leaves out is decided in two places: modules and dependencies
//! that cannot build here (the tray, the quick window, BoringSSL, the
//! microphone capture) are `#[cfg(desktop)]` in lib.rs and Cargo.toml, and the
//! tools that need a computer are kept off at run time by
//! [`crate::tools::needs_computer`]. Schedules, the knowledge watcher and folder
//! mirroring are simply never started below. A hosted MCP server connects when
//! something uses it; one that starts a program is refused (`mcp::trust`).
//!
//! [`discover_desktops`] (0.17.4) stays: it is how the remote mode finds the
//! computer on the phone's network.

use serde::Serialize;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::mpsc;
use std::time::Duration;

/// A desktop found on the network.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundDesktop {
    /// `http://192.168.1.5:8765` — what the transport is handed verbatim.
    pub base_url: String,
    /// What the computer calls itself, from the same health check.
    pub machine: Option<String>,
    pub address: String,
    pub port: u16,
    /// The app's version, from its own health check, so a phone can say "that
    /// one is older than this app" instead of failing obscurely later.
    pub version: Option<String>,
    /// True when the desktop is armed and waiting for a device right now. The
    /// wizard puts that one first: it is almost certainly the machine the
    /// person is standing in front of.
    pub waiting: bool,
}

/// How long each probe waits. A machine on the same Wi-Fi answers in single
/// -digit milliseconds; anything slower than this is not the LAN.
const PROBE_TIMEOUT: Duration = Duration::from_millis(700);

/// How many probes run at once. A /24 is 254 addresses and a phone will not
/// thank us for 254 simultaneous sockets, so they go in a fixed-size wave.
const CONCURRENCY: usize = 48;

/// Find MultiZone desktops on this phone's network.
///
/// A sweep of the phone's own /24 (at home, on Wi-Fi before the rest: [`home_networks`](crate::remote::discovery::home_networks)), not mDNS. That deserves a defence, because
/// the desktop *does* advertise over mDNS and this ignores it:
///
/// - **Receiving multicast on Android requires a `MulticastLock`**, and without
///   one the OS filters the packets before any Rust sees them. That is fixable,
///   but it is Kotlin, and it only fixes the case below.
/// - **Consumer and guest Wi-Fi routinely block multicast between clients.**
///   mDNS is the mechanism most likely to be unavailable on exactly the network
///   somebody is trying to use — a hotel, an office guest VLAN, a mesh router
///   with client isolation half-enabled.
/// - A /24 sweep of an unauthenticated health check is *deterministic*. It
///   works wherever plain TCP works, which is the same condition the app itself
///   needs to run at all. If the sweep cannot find the desktop, the app could
///   not have talked to it either.
///
/// The desktop's advertisement is still worth having — a laptop, a script, or
/// any Bonjour browser can use it — this is simply not the client for it.
#[tauri::command(root = "crate")]
pub async fn discover_desktops(port: Option<u16>) -> Result<Vec<FoundDesktop>, String> {
    let port = port.unwrap_or(8765);
    let mine = if_addrs::get_if_addrs().unwrap_or_default().into_iter().filter_map(|i| match i.addr.ip() {
        IpAddr::V4(v4) => Some((i.name, v4)),
        IpAddr::V6(_) => None,
    });
    let networks = crate::remote::discovery::home_networks(mine);
    if networks.is_empty() {
        return Err("this phone isn't on a network. Join the same Wi-Fi as your computer".into());
    }

    // Blocking sockets on a thread pool rather than an async runtime: the mobile
    // build has no tokio, and adding one to make 254 short-lived requests would
    // be a large dependency for a small job.
    let mut found = tauri::async_runtime::spawn_blocking(move || networks.into_iter().map(|own| sweep(own, port)).find(|f| !f.is_empty()).unwrap_or_default())
        .await
        .map_err(|e| format!("discovery failed: {e}"))?;
    // A desktop that is waiting for a device is almost certainly the one the
    // user is standing in front of, so it goes first.
    found.sort_by(|a, b| b.waiting.cmp(&a.waiting).then(a.address.cmp(&b.address)));
    Ok(found)
}

/// Every desktop on the /24 this phone has the address `own` on.
fn sweep(own: Ipv4Addr, port: u16) -> Vec<FoundDesktop> {
    let octets = own.octets();
    let (tx, rx) = mpsc::channel::<FoundDesktop>();
    for chunk in (1u8..=254).collect::<Vec<_>>().chunks(CONCURRENCY) {
        let mut handles = Vec::with_capacity(chunk.len());
        for &last in chunk {
            if last == octets[3] {
                continue; // the phone itself
            }
            let ip = Ipv4Addr::new(octets[0], octets[1], octets[2], last);
            let tx = tx.clone();
            handles.push(std::thread::spawn(move || {
                if let Some(found) = probe(ip, port) {
                    let _ = tx.send(found);
                }
            }));
        }
        for h in handles {
            let _ = h.join();
        }
    }
    drop(tx); // so the channel closes and this drains rather than blocking
    rx.into_iter().collect()
}

/// Ask one address whether it is a MultiZone desktop.
///
/// `/api/health` is unauthenticated by design — a caller working out why nothing
/// answers must not have to authenticate to find out — which is exactly what
/// makes it usable as a discovery probe by a device that has never paired.
fn probe(ip: Ipv4Addr, port: u16) -> Option<FoundDesktop> {
    let addr = SocketAddr::new(IpAddr::V4(ip), port);
    let mut stream = TcpStream::connect_timeout(&addr, PROBE_TIMEOUT).ok()?;
    stream.set_read_timeout(Some(PROBE_TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(PROBE_TIMEOUT)).ok()?;

    write!(
        stream,
        "GET /api/health HTTP/1.1\r\nHost: {ip}:{port}\r\nConnection: close\r\nAccept: application/json\r\n\r\n"
    )
    .ok()?;

    // Bounded: this is an unknown host on the network, and a health check that
    // answers with a megabyte is not one of ours.
    let mut body = Vec::new();
    stream.take(16 * 1024).read_to_end(&mut body).ok()?;
    let text = String::from_utf8_lossy(&body);
    let json = text.split("\r\n\r\n").nth(1)?;
    let value: serde_json::Value = serde_json::from_str(json.trim()).ok()?;

    // The name check is what stops every other web server on the network being
    // offered as a computer to pair with.
    if value.get("name").and_then(|v| v.as_str()) != Some("MultiZone") {
        return None;
    }

    Some(FoundDesktop {
        base_url: format!("http://{ip}:{port}"),
        machine: value.get("machine").and_then(|v| v.as_str()).map(|m| m.trim_end_matches(".local")).filter(|m| !m.trim().is_empty()).map(crate::remote::devices::clean_name),
        address: ip.to_string(),
        port,
        version: value.get("version").and_then(|v| v.as_str()).map(str::to_string),
        waiting: value.get("pairingOpen").and_then(|v| v.as_bool()).unwrap_or(false),
    })
}

/// The plugins a shell needs.
///
/// `notification` earns its place: the moment a run stops and waits for an
/// approval is exactly the moment the phone is in a pocket, and 0.14.3 added
/// notifications on the desktop for the same reason. `dialog` and `fs` are
/// here because the frontend can reach for them and a missing plugin is a
/// runtime error rather than a graceful absence.
///
/// Deliberately absent: the updater (a phone updates through its store or a
/// sideloaded APK, not through GitHub Releases) and `process` (nothing here
/// relaunches itself).
pub fn run() {
    use crate::state::AppState;
    use tauri::Manager;
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("multizone=debug".parse().unwrap()),
        )
        .init();

    tracing::info!("MultiZone mobile {} starting", env!("CARGO_PKG_VERSION"));

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_notification::init())
        // Keeps the process alive while a chat works — see `keep_alive`.
        .plugin(crate::keep_alive::plugin())
        // Share to MultiZone and the launcher shortcuts — see `share_intake`.
        .plugin(crate::share_intake::plugin())
        // Printing, which is how a phone saves a PDF — see `preview::print_html`.
        .plugin(crate::preview::plugin())
        .register_uri_scheme_protocol(crate::preview::SCHEME, |_ctx, request| crate::preview::serve(request))
        .setup(|app| {
            let handle = app.handle().clone();
            tauri::async_runtime::block_on(async move {
                // A phone that cannot open its own store still works as a remote,
                // so a failure here is logged rather than fatal.
                match AppState::init(&handle).await {
                    Ok(state) => {
                        handle.manage(state);
                        let st = handle.state::<AppState>();
                        crate::chat_lock::sync_idle(&st.db).await;
                        crate::commands::boards::sync_limits(&st.db).await;
                        crate::take_up(&st.db).await;
                        let h = handle.clone();
                        // Deleted, and the app was closed by force before the time for Undo was over.
                        tauri::async_runtime::spawn(async move { crate::undelete::finish(&h, None).await });
                        crate::chat_lock::start_sealer(handle.clone());
                        crate::db::words::start(st.db.clone());
                        // The phone's own HTTP API, off unless switched on: how an
                        // agent sets this phone up, as on a computer.
                        crate::commands::api::start_if_enabled(&handle).await;
                        crate::sync::kick(&handle);
                        // Reminders synced from the computer notify on the phone too.
                        crate::reminders::start(handle.clone());
                    }
                    Err(e) => tracing::error!("phone backend failed to start, remote mode only: {e}"),
                }
            });
            Ok(())
        })
        .invoke_handler(crate::invoke_handler())
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                // The process ends right after this (tao's `run`). The page went with its activity, so nothing of it is waited for.
                crate::util::children::quitting();
                if let Some(st) = app.try_state::<AppState>() {
                    tauri::async_runtime::block_on(crate::checkpoints::settled(None));
                    tauri::async_runtime::block_on(crate::put_away(&st.db, crate::undelete::finish_quitting(app)));
                }
            }
        });
}
