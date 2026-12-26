//! `GET /api/events` — the app's own event bus, as SSE (0.17.1).
//!
//! The frontend has exactly one seam: every backend call goes through
//! `src/lib/tauri.ts`, which is `invoke` for commands and `listen` for events.
//! 0.11.0 gave the first half a route for everything. The second half had
//! nothing — the only SSE on the surface was the one
//! `POST /api/chats/:id/messages` opens for its own turn, which streams *that*
//! turn and ends with it.
//!
//! That is enough to write a chat client and not enough to run the real app
//! remotely. A window that never hears `chats-changed` shows a stale sidebar
//! after a sub-agent spawns; one that never hears `settings-updated` overwrites
//! a preference changed elsewhere. Those are exactly the bugs the desktop does
//! not have *because* it listens.
//!
//! So: one long-lived stream carrying every event the window would have
//! received, named, with its payload. Two rules shape it.
//!
//! - **Bridge, don't reimplement.** Each event is forwarded from the same
//!   `app.listen` the window uses, so there is no second place that decides
//!   what an event means, and an emitter that gains a field gains it here too.
//! - **The list is explicit.** Tauri has no "every event" subscription and
//!   should not: `pdf-read-request` asks the *window* to do work and answers
//!   through a command, so forwarding it to a phone would hand the request to
//!   something that cannot serve it.

use axum::{
    extract::State,
    response::sse::{Event, KeepAlive, Sse},
};
use futures_util::StreamExt;
use serde_json::json;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Listener};
use tokio::sync::broadcast;

use super::ApiState;

/// The events a remote window needs to behave like a local one.
///
/// Deliberately a list rather than a wildcard. Everything here is a *fact about
/// the app* that a second window should know, plus the layout requests any
/// window can carry out; what is left out is anything that asks the window to
/// do something only the desktop window can do (read a PDF, open a path).
pub const FORWARDED: &[&str] = &[
    // The turn itself: tokens, tool calls, approval prompts.
    "stream",
    // The sidebar and the chat header.
    "chats-changed",
    "chat-title-updated",
    "chat-tags-updated",
    "chat-zone-updated",
    // A zone failed over to its fallback, or came back (0.22).
    "zone-fallback-changed",
    "chat-file-synced",
    "memory-updated",
    "knowledge-updated",
    // A study deck or quiz was made or answered (study mode).
    "study-changed",
    // The agent's browser in a chat opened, moved, was taken over or closed (docs/BROWSER.md).
    "browser-changed",
    // A board was made, renamed, drawn on or deleted (Workings phase 1).
    "boards-changed",
    "notebooks-changed",
    "reminders-changed",
    "reminder-fired",
    // A board was put into, or taken out of, Present mode over the API (Workings phase 6).
    "board-present",
    // Into a chat's card on a board, or back out, over the API (The Grid, step 2).
    "board-card",
    // A picture of a board is wanted; a browser tab or phone draws it as the window does and answers with a command.
    "board-snapshot-request",
    // A speed report is wanted: the window adds what it measured, and answers with a command.
    "speed-report-request",
    // A usage-limit wait began or ended, or a stopped turn can be continued.
    "turn-state-changed",
    // A folder or file was handed to a chat, or taken back (0.19.3).
    "chat-paths-changed",
    // Preferences changed by another window, a script, or a model.
    "settings-updated",
    // Any write that went through the API, by route — what the window reads to
    // decide what to re-fetch.
    "app-data-changed",
    // Who is in a shared chat and typing, or its guests changed (docs/LIVE_SHARING.md).
    "share-presence",
    // Where each person on a shared board is pointing, and what they have selected (phase 2).
    "board-cursor",
    // The host's agent answering a question asked from a joined board (phase 4).
    "host-ask",
    // An install link was opened: the fetched pack, to show its preview (docs/PACKS.md).
    "pack-link",
    "pack-link-error",
    // A device paired or was revoked.
    "devices-changed",
    // Files under a granted folder, MCP servers' status, scheduled runs.
    "files-changed",
    "mcp-status-changed",
    "schedules-changed",
    // A trigger changed or fired, or a run waits for an approval (docs/TRIGGERS.md).
    "triggers-changed",
    // A goal changed: its plan, a worker, a merge, a card (docs/GOALS.md). `notify` asks for a notice.
    "goals-changed",
    // Layout asked for over the API or by a model (0.21.0). A browser tab is
    // the app's only window when it opens in the browser, so agent control of
    // the layout has to reach it; a phone applies them to its one pane (0.22).
    "show-tab",
    "layout-set",
];

/// How many events a slow client may fall behind before it is told it has.
///
/// A streaming turn emits fast, so this is generous — but bounded, because the
/// alternative to dropping is holding every token of a long run in memory for a
/// phone that went into a tunnel. A lagging receiver is told, and the client
/// re-fetches rather than silently missing a chat.
const CHANNEL_CAPACITY: usize = 1024;

/// One forwarded event.
#[derive(Clone, Debug)]
pub struct BusEvent {
    pub name: &'static str,
    /// The payload as the emitter sent it, still JSON text.
    pub payload: String,
}

/// The broadcast side of the bridge, plus the Tauri listeners feeding it.
///
/// Held by the running server: dropping it unregisters every listener, so a
/// server that has been switched off is not still doing work on every token of
/// every turn.
pub struct EventBridge {
    tx: broadcast::Sender<BusEvent>,
    app: AppHandle,
    handlers: Vec<tauri::EventId>,
    /// When the last event was sent, to anyone or no one.
    last: Arc<Mutex<Instant>>,
}

impl EventBridge {
    pub fn start(app: AppHandle) -> Self {
        let (tx, _rx) = broadcast::channel(CHANNEL_CAPACITY);
        let mut handlers = Vec::with_capacity(FORWARDED.len());
        let last = Arc::new(Mutex::new(Instant::now()));

        for name in FORWARDED {
            let tx = tx.clone();
            let last = last.clone();
            let name = *name;
            handlers.push(app.listen(name, move |event| {
                *last.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
                // `send` fails only when nobody is subscribed, which is the
                // common case — no remote client is connected. Not an error.
                let _ = tx.send(BusEvent { name, payload: event.payload().to_string() });
            }));
        }

        EventBridge { tx, app, handlers, last }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<BusEvent> {
        self.tx.subscribe()
    }

    /// Milliseconds since the last event. Ask after [`Self::subscribe`]: whatever came before it is then counted here.
    fn quiet_ms(&self) -> u64 {
        self.last.lock().unwrap_or_else(|e| e.into_inner()).elapsed().as_millis() as u64
    }
}

impl Drop for EventBridge {
    fn drop(&mut self) {
        for id in self.handlers.drain(..) {
            self.app.unlisten(id);
        }
    }
}

/// Subscribe to everything the window hears.
///
/// The keep-alive is not optional here. This stream is silent whenever nobody
/// is using the app, which is most of the time, and a silent socket is what a
/// home router reaps after a few minutes — so a phone left on a chat screen
/// would go quiet with no error and no reconnect.
/// A comment line this often on the event stream, so a phone that hears nothing for three
/// (src/lib/remote/stall.ts) knows the connection is dead. About 3 bytes per client each time.
pub const KEEPALIVE_SECS: u64 = 5;

/// Event streams open now: browser tabs and phones, each a window that carries
/// out layout requests (`commands::layout`).
static CLIENTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn clients() -> usize {
    CLIENTS.load(std::sync::atomic::Ordering::Relaxed)
}
struct Client;
impl Client {
    fn join() -> Self {
        CLIENTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Client
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        CLIENTS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Whether `holder` is told of this event: one that says something of a chat under a lock is only for who opened it.
async fn told(gate: &mut crate::chat_lock::StreamGate, db: &sqlx::SqlitePool, holder: &crate::chat_lock::Holder, ev: &BusEvent) -> bool {
    !matches!(ev.name, "stream" | "chat-title-updated") || gate.allows(db, holder, &ev.payload).await
}

pub async fn events(State(st): State<ApiState>) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let mut rx = st.events.subscribe();
    let quiet_ms = st.events.quiet_ms();
    // Read now: the stream is polled after this handler has returned, outside
    // the request's scope.
    let holder = crate::chat_lock::current_holder();
    let db = st.db.clone();
    // A paired device's stream outlives the request that checked its token, so
    // revoking it would otherwise leave it hearing every turn until it dropped.
    let device = match &holder {
        crate::chat_lock::Holder::Device(id) => Some(id.clone()),
        _ => None,
    };

    let client = Client::join();
    let stream = async_stream::stream! {
        let _client = client; // counted while the stream lives
        // Named `ready` rather than left to the first real event: a client needs
        // to know the subscription is live before it starts fetching, or it
        // races its own initial load against the events it just missed. `quietMs` tells it whether there were any.
        yield Ok(Event::default().event("ready").data(json!({ "events": FORWARDED, "quietMs": quiet_ms }).to_string()));

        // A locked chat's turn goes only to the device that unlocked it (0.21).
        let mut gate = crate::chat_lock::StreamGate::default();
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if let Some(id) = &device {
                        if !crate::remote::devices::is_live(&db, id).await {
                            break;
                        }
                    }
                    if !told(&mut gate, &db, &holder, &ev).await {
                        continue;
                    }
                    yield Ok(Event::default().event(ev.name).data(ev.payload));
                }
                // The client fell behind. Say so, rather than resuming mid-gap
                // and letting it believe it saw everything.
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    yield Ok(Event::default()
                        .event("lagged")
                        .data(json!({ "missed": missed }).to_string()));
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    };

    Sse::new(stream.boxed()).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(KEEPALIVE_SECS)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window asks the *window* to read a PDF and answers through a
    /// command. Forwarding it to a phone would hand the job to something that
    /// cannot do it, and the desktop would wait for an answer that never comes.
    #[test]
    fn window_only_requests_are_not_forwarded() {
        assert!(!FORWARDED.contains(&"pdf-read-request"));
    }

    #[tokio::test]
    async fn what_a_locked_chat_says_goes_only_to_who_opened_it() {
        use crate::chat_lock::{tests_support::open_for, Holder, StreamGate};
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES ('ev-shut', 'S', 'app', 0, 0), ('ev-open', 'O', NULL, 0, 0)").execute(&db).await.unwrap();
        let (opened, other) = (Holder::Device("ev-opened".into()), Holder::Device("ev-other".into()));
        open_for(&opened, "ev-shut");
        let mut gate = StreamGate::default();
        for name in ["stream", "chat-title-updated"] {
            let ev = |chat: &str| BusEvent { name, payload: json!({ "chatId": chat, "title": "Words", "event": {} }).to_string() };
            assert!(told(&mut gate, &db, &opened, &ev("ev-shut")).await && told(&mut gate, &db, &other, &ev("ev-open")).await, "{name}");
            assert!(!told(&mut gate, &db, &other, &ev("ev-shut")).await, "{name}");
        }
    }

    #[test]
    fn the_forwarded_list_has_no_duplicates() {
        let mut sorted = FORWARDED.to_vec();
        sorted.sort_unstable();
        let before = sorted.len();
        sorted.dedup();
        assert_eq!(before, sorted.len(), "a duplicate would deliver an event twice");
    }

    /// The turn itself is the one that must never be left out — it is the whole
    /// reason a remote window is worth having.
    /// Everything an agent can do to the layout reaches a browser window too.
    #[test]
    fn layout_requests_are_forwarded() {
        assert!(FORWARDED.contains(&"show-tab") && FORWARDED.contains(&"layout-set"));
    }

    #[test]
    fn the_stream_event_is_forwarded() {
        assert!(FORWARDED.contains(&"stream"));
    }
}
