//! Embedded HTTP API server. Exposes the same capabilities as the GUI
//! (list/create chats, pick zones/projects, send messages and stream the
//! response, manage perspective zones) over a local REST + SSE interface so an
//! external CLI or script can drive the app.
//!
//! Bound to `127.0.0.1` only and gated behind a bearer token. Started/stopped
//! from the Settings UI via the `apply_api_settings` command.

use crate::commands::messages::{
    run_regenerate_entry, run_send_entry, sent_before, EngineCtx, InputPart, StreamSink, TurnOverride,
};
use crate::commands::{new_id, now_ts};
use crate::db::models::{Chat, ChatZone, Message, Project, Tag, Zone};
use crate::error::AppError;

use axum::{
    extract::{Path, Query, State},
    handler::Handler,
    http::{header::AUTHORIZATION, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tauri::{AppHandle, Emitter};
use tokio::sync::{oneshot, RwLock};
use tokio_stream::wrappers::UnboundedReceiverStream;

pub mod credentials;
pub mod events;
pub mod routes;

const MSG_COLS: &str =
    "id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, edited, created_at, consult_id, agents_asked, author, author_id, author_icon, recalled_memories";

/// Cheap-to-clone state shared by every request handler.
#[derive(Clone)]
pub(crate) struct ApiState {
    pub(crate) db: SqlitePool,
    pub(crate) http: reqwest::Client,
    pub(crate) active_streams: Arc<RwLock<HashMap<String, Arc<AtomicBool>>>>,
    pub(crate) tool_approvals: crate::commands::messages::ApprovalGate,
    pub(crate) app: AppHandle,
    pub(crate) token: String,
    /// The Tauri→SSE event bridge (0.17.1). Shared, because every subscriber to
    /// `GET /api/events` reads the same broadcast — and because the listeners
    /// feeding it are unregistered when the last handle drops.
    pub(crate) events: Arc<events::EventBridge>,
    /// Set on the loopback listener that serves the UI to a browser (0.21),
    /// and only there: it is what accepts browser sessions, mounts the routes
    /// only that tab may use, and pins the Host header — see `remote::local`.
    pub(crate) local_port: Option<u16>,
}

pub(crate) type ActiveStreams = Arc<RwLock<HashMap<String, Arc<AtomicBool>>>>;

// A guest's read routes take only what they read, so tests can run the routes themselves.
impl axum::extract::FromRef<ApiState> for SqlitePool {
    fn from_ref(st: &ApiState) -> Self { st.db.clone() }
}
impl axum::extract::FromRef<ApiState> for ActiveStreams {
    fn from_ref(st: &ApiState) -> Self { st.active_streams.clone() }
}

impl ApiState {
    pub(crate) fn engine(&self) -> EngineCtx {
        EngineCtx {
            db: self.db.clone(),
            http: self.http.clone(),
            active_streams: self.active_streams.clone(),
            tool_approvals: self.tool_approvals.clone(),
        }
    }
}

/// Handle to a running server; dropping or calling `stop` shuts it down.
pub struct ApiHandle {
    #[allow(dead_code)]
    pub port: u16,
    shutdown: Option<oneshot::Sender<()>>,
}

impl ApiHandle {
    pub fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

/// Bind `address:port` and spawn the server. Returns once the socket is bound
/// so the caller learns of bind errors (e.g. port in use) synchronously.
///
/// `address` became a parameter in 0.17.0. It is a concrete interface and never
/// `0.0.0.0`: "put the app on the network" is a decision about *which* network,
/// and a wildcard bind answers that question in the widest possible way on
/// behalf of somebody who was not asked. [`commands::api::resolve_bind_address`]
/// is where the choice is made and where it refuses.
pub async fn start(
    app: AppHandle,
    db: SqlitePool,
    http: reqwest::Client,
    active_streams: Arc<RwLock<HashMap<String, Arc<AtomicBool>>>>,
    tool_approvals: crate::commands::messages::ApprovalGate,
    address: std::net::Ipv4Addr,
    port: u16,
    token: String,
) -> crate::error::AppResult<ApiHandle> {
    let events = Arc::new(events::EventBridge::start(app.clone()));
    let state = ApiState { db, http, active_streams, tool_approvals, app, token, events, local_port: None };
    let router = build_router(state);

    let addr = SocketAddr::from((address, port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let handle = serve(listener, router, true);

    if address.is_loopback() {
        tracing::info!("API server listening on http://{addr}");
    } else {
        tracing::warn!("API server listening on http://{addr} — reachable from the local network");
    }
    Ok(handle)
}

/// The browser-mode listener (0.21): always loopback, the preferred port if it
/// is free and whatever the OS hands out if not — a port some other program
/// already holds must not stop the app from opening. Its static token is a
/// fresh random one nobody is told, so the only way in is a browser session.
pub(crate) async fn start_local(
    app: AppHandle,
    db: SqlitePool,
    http: reqwest::Client,
    active_streams: Arc<RwLock<HashMap<String, Arc<AtomicBool>>>>,
    tool_approvals: crate::commands::messages::ApprovalGate,
    preferred: u16,
) -> crate::error::AppResult<ApiHandle> {
    let listener = match tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, preferred)).await {
        Ok(l) => l,
        Err(e) => {
            tracing::info!("browser mode: port {preferred} is taken ({e}), using another");
            tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?
        }
    };
    let port = listener.local_addr()?.port();
    let events = Arc::new(events::EventBridge::start(app.clone()));
    let state = ApiState {
        db, http, active_streams, tool_approvals, app, token: new_id(), events, local_port: Some(port),
    };
    tracing::info!("browser UI listening on http://127.0.0.1:{port}");
    Ok(serve(listener, build_router(state), true))
}

/// `ends_streams`: an open event stream ends when the server stops. The server itself waits for it, and it has no end of its own.
fn serve(listener: tokio::net::TcpListener, mut router: Router, ends_streams: bool) -> ApiHandle {
    use futures_util::FutureExt;
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let stopped = shutdown_rx.map(|_| ()).shared();
    if ends_streams {
        let stopped = stopped.clone();
        router = router.layer(middleware::map_response(move |res: Response| {
            let stopped = stopped.clone();
            async move {
                if !res.headers().get(axum::http::header::CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream")) {
                    return res;
                }
                let (parts, body) = res.into_parts();
                Response::from_parts(parts, axum::body::Body::from_stream(body.into_data_stream().take_until(stopped)))
            }
        }));
    }
    tokio::spawn(async move {
        // `into_make_service_with_connect_info` rather than the plain service:
        // the auth layer records which address a device was last seen from, and
        // the pairing attempt log is worth very little without one.
        let server = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(stopped);
        if let Err(e) = server.await {
            tracing::error!("api server error: {e}");
        }
    });
    ApiHandle { port, shutdown: Some(shutdown_tx) }
}

/// Call the API from inside the process, without a socket.
///
/// This is how the `app_control` tool reaches the app (0.11.0). It could have
/// called the Tauri commands directly, or spoken HTTP to `127.0.0.1` — the
/// first would have grown a third copy of the surface to keep in step with the
/// route table, and the second would have made a model's ability to change a
/// setting depend on whether the user had switched on a *remote* access server
/// and on a port being free. Serving the request through the same [`Router`]
/// means the tool cannot do anything the API cannot, and cannot fall behind it.
///
/// Auth is satisfied with a token minted for this one call: the bearer token
/// exists to keep strangers off the socket, and there is no socket here.
pub(crate) async fn call_in_process(app: AppHandle, ctx: &EngineCtx, agent: &FromAgent, method: &str, path_and_query: &str, body: Option<serde_json::Value>) -> crate::error::AppResult<(u16, String)> {
    in_process(app, ctx, agent, method, path_and_query, body, false).await
}

/// On a request that only asks whether the route would refuse it: the route's own checks run (`h::dry_run`), its handler never does.
#[derive(Clone, Copy)]
pub(crate) struct DryRun;

/// [`call_in_process`], writing nothing: what the route would answer a refusal with, or 304 when its checks let it through.
pub(crate) async fn ask_in_process(app: AppHandle, ctx: &EngineCtx, agent: &FromAgent, method: &str, path_and_query: &str, body: Option<serde_json::Value>) -> crate::error::AppResult<(u16, String)> {
    in_process(app, ctx, agent, method, path_and_query, body, true).await
}

async fn in_process(
    app: AppHandle,
    ctx: &EngineCtx,
    agent: &FromAgent,
    method: &str,
    path_and_query: &str,
    body: Option<serde_json::Value>,
    dry: bool,
) -> crate::error::AppResult<(u16, String)> {
    use tower::ServiceExt;

    let token = new_id();
    let state = ApiState {
        db: ctx.db.clone(),
        http: ctx.http.clone(),
        active_streams: ctx.active_streams.clone(),
        tool_approvals: ctx.tool_approvals.clone(),
        // A bridge for one request that will never subscribe to it. Cheap, and
        // it drops with the state — the alternative was making the field
        // optional and every use of it ask a question with one real answer.
        events: Arc::new(events::EventBridge::start(app.clone())),
        app,
        token: token.clone(),
        local_port: None,
    };

    let method = axum::http::Method::from_bytes(method.to_uppercase().as_bytes())
        .map_err(|_| AppError::Invalid(format!("'{method}' is not an HTTP method")))?;
    let mut request = axum::http::Request::builder()
        .method(method)
        .uri(path_and_query)
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            body.unwrap_or(serde_json::Value::Object(Default::default())).to_string(),
        ))
        .map_err(|e| AppError::Invalid(format!("could not build the request: {e}")))?;
    // Nothing on a socket can put this here, so a route can tell a model
    // from the user's own script holding the same kind of token.
    request.extensions_mut().insert(agent.clone());
    if dry {
        request.extensions_mut().insert(DryRun);
    }

    let response = crate::chat_lock::as_agent(build_router(state).oneshot(request))
        .await
        .map_err(|e| AppError::Other(format!("api call failed: {e}")))?;
    let status = response.status().as_u16();

    // Bounded, because a tool result is context the model pays for: a caller
    // that asks for every message in every chat gets told to narrow it rather
    // than filling the window with the answer.
    const MAX_BODY: usize = 96 * 1024;
    let bytes = axum::body::to_bytes(response.into_body(), MAX_BODY)
        .await
        .map_err(|_| {
            AppError::Invalid(format!(
                "the response is larger than {MAX_BODY} bytes, so none of it was returned. \
                 Ask for a narrower slice: one item by id (/api/chats/<id>) instead of the whole \
                 collection, ?limit=N where the route takes one (/api/chats/<id>/events?limit=50), \
                 or a search route to filter (/api/search?q=...). app_read \"/api/routes\" lists \
                 every path this build serves and what each one accepts."
            ))
        })?;
    Ok((status, credentials::hide(&ctx.db, String::from_utf8_lossy(&bytes).into_owned()).await?))
}

/// Set on a request [`call_in_process`] makes for `app_control` — a model, not
/// a person. The token alone cannot say: the user's own scripts use the static
/// token too, and may do what a model may not (lengthen the chat-lock idle
/// time, see `chat_lock::agent_may_set_idle`). It holds the chat the model is in.
#[derive(Clone, Debug)]
pub(crate) struct FromAgent {
    pub chat: String,
    /// The zone it answers as there; none: the chat's own.
    pub zone: Option<String>,
}

/// What a guest's board save may weigh (the shared board's own limit is fixed: 8 MB).
pub(crate) const BOARD_BODY: usize = 32 << 20;

/// A message carries its pictures and pages inside it; axum's own 2 MB refused two photos. The window checks the same size
/// first (`MOST_SENT` in transport.ts).
const MESSAGE_BODY: usize = 256 << 20;

/// A board's request body may weigh what a board may (Settings → Boards) and room for the rest; 0 there is no limit.
/// Its pictures don't count towards the board's limit, but a client that sends them inline sends them here.
/// shortcut: a fixed 256 MB for inline pictures; size it from the board itself if real boards come near it.
pub(crate) fn board_body() -> usize {
    crate::commands::boards::max_bytes().saturating_add(8 << 20).max(BOARD_BODY).saturating_add(256 << 20)
}

async fn board_body_limit(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    use tower::{Layer, ServiceExt};
    match axum::extract::DefaultBodyLimit::max(board_body()).layer(next).oneshot(req).await {
        Ok(r) => r,
        Err(e) => match e {},
    }
}

/// A guest's few routes, each pinned to their one chat by their own token,
/// which `auth_mw` never accepts — so every other route answers them 401.
fn guest_routes(state: &ApiState) -> Router<ApiState> {
    Router::new()
        .route("/api/guest/me", get(crate::remote::share::me).patch(crate::remote::share::set_me))
        .route("/api/guest/messages", get(crate::remote::share::messages).merge(made_once(post(crate::remote::share::say))))
        .route("/api/guest/typing", post(crate::remote::share::typing))
        .route("/api/guest/key", post(crate::remote::share::set_key_route).delete(crate::remote::share::forget_key_route))
        .route("/api/guest/events", get(crate::remote::share::events))
        .route("/api/guest/board", get(crate::remote::share::board).put(crate::remote::share::board_save).layer(axum::extract::DefaultBodyLimit::max(BOARD_BODY)))
        .route("/api/guest/board/cursor", post(crate::remote::share::board_cursor))
        .route("/api/guest/board/image", post(crate::remote::share::board_image).layer(axum::extract::DefaultBodyLimit::max(crate::remote::share::MAX_GUEST_IMAGE + 1024)))
        .route_layer(middleware::from_fn_with_state(state.db.clone(), crate::remote::share::guest_mw))
}

/// The public listener's router (live sharing phase 3, `remote::funnel`): the
/// guest pages and the guest routes, nothing else. No app files, no pairing,
/// no webhooks, no discovery, no host route; `funnel::allow_only` refuses any
/// other path before routing as well, and marks the request so a guest joins
/// and signs in only to a public share.
pub(crate) fn build_public_router(state: ApiState) -> Router {
    Router::new()
        .route("/guest", get(crate::remote::share::page))
        .route("/guest/board", get(crate::remote::share::board_page))
        .route("/api/guest/join", made_once(post(crate::remote::share::join_route).route_layer(middleware::from_fn(crate::remote::funnel::join_limit))))
        .merge(guest_routes(&state))
        .fallback(crate::remote::funnel::public_asset.layer(squeezed_well()))
        .layer(middleware::from_fn(json_errors_mw))
        .layer(middleware::from_fn(same_as_before))
        .layer(squeezed())
        .layer(middleware::from_fn(crate::remote::funnel::allow_only))
        .with_state(state)
}

/// The public listener: loopback on a port the OS picks, for Tailscale Funnel
/// to forward to. Its static token is a random one nobody is told, and no
/// route on it reads that token anyway.
pub(crate) async fn start_public(app: &AppHandle) -> crate::error::AppResult<ApiHandle> {
    use tauri::Manager;
    let st = app.state::<crate::state::AppState>();
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let state = ApiState {
        db: st.db.clone(),
        http: st.http.clone(),
        active_streams: st.active_streams.clone(),
        tool_approvals: st.tool_approvals.clone(),
        events: Arc::new(events::EventBridge::start(app.clone())),
        app: app.clone(),
        token: new_id(),
        local_port: None,
    };
    // Guests hear that the share ended on the stream they have open, and it ends by itself then.
    Ok(serve(listener, build_public_router(state), false))
}

/// Answers are compressed for whoever asks for it (every browser does), so the app and its lists reach a phone on a mobile
/// link in a quarter of the bytes. Not what is compressed already, nor an event stream, whose events must not wait to fill a block.
fn squeezed() -> tower_http::compression::CompressionLayer<impl tower_http::compression::Predicate> {
    squeezed_at(tower_http::CompressionLevel::Fastest)
}

/// For the app's own files, which a browser fetches once and keeps: a seventh smaller for a little more time here.
fn squeezed_well() -> tower_http::compression::CompressionLayer<impl tower_http::compression::Predicate> {
    squeezed_at(tower_http::CompressionLevel::Default)
}

fn squeezed_at(level: tower_http::CompressionLevel) -> tower_http::compression::CompressionLayer<impl tower_http::compression::Predicate> {
    use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
    let but = DefaultPredicate::new()
        .and(NotForContentType::const_new("font/"))
        .and(NotForContentType::const_new("audio/"))
        .and(NotForContentType::const_new("video/"))
        .and(NotForContentType::const_new("application/zip"));
    tower_http::compression::CompressionLayer::new().quality(level).compress_when(but)
}

/// A list or a chat read again says "the same" (304) in place of all of it, when `If-None-Match` names what it still is.
/// The handler and every check before it have run: nobody learns more than the answer itself would tell them.
async fn same_as_before(req: axum::extract::Request, next: Next) -> Response {
    use axum::http::header::{CACHE_CONTROL, CONTENT_LENGTH, CONTENT_TYPE, ETAG, IF_NONE_MATCH};
    use sha2::{Digest, Sha256};
    let get = req.method() == axum::http::Method::GET;
    let has = req.headers().get(IF_NONE_MATCH).cloned();
    let res = next.run(req).await;
    let json = res.headers().get(CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"application/json"));
    if !get || !json || res.status() != StatusCode::OK {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let large = bytes.len() > 1 << 20;
    let mark = move || (axum::http::HeaderValue::from_str(&format!("\"{:x}\"", Sha256::digest(&bytes))).expect("hex in quotes"), bytes);
    // A full board's 10 MB takes 18 ms on a Mac, and every other request and stream waited for it.
    let marked = if large { tokio::task::spawn_blocking(mark).await } else { Ok(mark()) };
    let Ok((tag, bytes)) = marked else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    let same = has.as_ref() == Some(&tag);
    parts.headers.insert(ETAG, tag);
    // The page keeps the last answers in memory; a browser given a tag would write them, chats too, to the phone's disk.
    parts.headers.entry(CACHE_CONTROL).or_insert(axum::http::HeaderValue::from_static("no-store"));
    if same {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(CONTENT_LENGTH);
        return Response::from_parts(parts, axum::body::Body::empty());
    }
    Response::from_parts(parts, axum::body::Body::from(bytes))
}

/// The header our own page puts on a change it asks for: a new key for each, the same one when the same request is sent again.
pub(crate) const ONCE_KEY: &str = "x-once-key";

/// [`once`] for a route outside the app's own: only what makes something, so nobody can have a large read kept.
fn made_once<S: Clone + Send + Sync + 'static>(route: axum::routing::MethodRouter<S>) -> axum::routing::MethodRouter<S> {
    route.route_layer(middleware::from_fn(once))
}

/// Shorter in tests, so they can wait out how long an answer is kept.
const SECOND: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 4 } else { 1000 });

/// Who asked for what (hashed: a key can be as long as its sender likes), and what it was answered; None until it is.
type Kept = Vec<([u8; 32], std::sync::Arc<tokio::sync::Mutex<Option<(StatusCode, axum::http::HeaderMap, axum::body::Bytes)>>>)>;

/// Oldest first, `all` keeps at most `count` answers and `bytes` of their words. One whose words had to go still says it was
/// made, so it isn't made again; one still being made is never let go of.
fn keep_within(all: &mut Kept, count: usize, bytes: usize) {
    let (mut room, mut over) = (bytes, all.len().saturating_sub(count));
    for (_, answer) in all.iter().rev() {
        let Ok(mut answer) = answer.try_lock() else { continue };
        let Some((status, headers, body)) = answer.as_mut() else { continue };
        if body.len() > room {
            *status = StatusCode::CONFLICT;
            *headers = [(axum::http::header::CONTENT_TYPE, axum::http::HeaderValue::from_static("application/json"))].into_iter().collect();
            *body = axum::body::Bytes::from_static(br#"{"error":"this was done already, and its answer is no longer kept"}"#);
        }
        room = room.saturating_sub(body.len());
    }
    all.retain(|(_, answer)| {
        let goes = over > 0 && answer.try_lock().is_ok_and(|a| a.is_some());
        over -= goes as usize;
        !goes
    });
}

/// A change whose answer was lost is not made twice. A browser sends a request again by itself when a kept connection drops
/// before the answer, and the page does once more: the second gets the first one's answer. An answer is kept two minutes, by who
/// asked, and a small one longer: on a link gone silent a page hears of it only after minutes, and then the person presses again.
async fn once(req: axum::extract::Request, next: Next) -> Response {
    use axum::{body::{Body, Bytes, HttpBody}, http::header::CONTENT_TYPE};
    use sha2::{Digest, Sha256};
    use std::sync::{Arc, Mutex};
    static KEPT: Mutex<Kept> = Mutex::new(Vec::new());
    let Some(key) = req.headers().get(ONCE_KEY) else { return next.run(req).await };
    let key: [u8; 32] = Sha256::digest(format!("{key:?} {:?} {} {}", req.headers().get("authorization"), req.method(), req.uri())).into();
    let kept = {
        let mut all = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        match all.iter().find(|(k, _)| *k == key) {
            Some((_, answer)) => answer.clone(),
            None => {
                let answer = Arc::default();
                all.push((key, Arc::clone(&answer)));
                answer
            }
        }
    };
    // Held while the first runs, so a second that comes meanwhile waits for its answer.
    let mut answer = kept.clone().lock_owned().await;
    if let Some((status, headers, body)) = answer.clone() {
        return (status, headers, body).into_response();
    }
    // On its own, not as part of this request: when the link drops, the request ends there and then, and the change half-way with it.
    let made = tokio::spawn(crate::chat_lock::carry(async move {
        let (parts, mut body) = next.run(req).await.into_parts();
        if parts.headers.get(CONTENT_TYPE).is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream")) {
            // The turn runs on without its listener, and is not started again: the second hears only that it was.
            *answer = Some((parts.status, parts.headers.clone(), Bytes::new()));
        } else if parts.status.as_u16() < 400 && body.size_hint().exact().is_some_and(|n| n <= 32 * 1024 * 1024) {
            // shortcut: an answer over 32 MB is not kept; keep it on disk if such a route ever makes something new.
            let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            };
            *answer = Some((parts.status, parts.headers.clone(), bytes.clone()));
            body = Body::from(bytes);
        }
        // A refusal is not kept: it may be about the half that arrived.
        let kept_for = answer.as_ref().map(|(_, _, body)| if (1..=16 * 1024).contains(&body.len()) { 15 * 60 } else { 120 });
        drop(answer);
        // More than a day's use makes in the quarter of an hour the longest is kept.
        keep_within(&mut KEPT.lock().unwrap_or_else(|e| e.into_inner()), 10_000, 64 * 1024 * 1024);
        tokio::spawn(async move {
            if let Some(secs) = kept_for {
                tokio::time::sleep(SECOND * secs).await;
            }
            // Two hold what nobody else waits for: the list and this. One who waits makes the change, and comes by here after.
            KEPT.lock().unwrap_or_else(|e| e.into_inner()).retain(|(_, a)| !Arc::ptr_eq(a, &kept) || (kept_for.is_none() && Arc::strong_count(a) > 2));
        });
        Response::from_parts(parts, body)
    }));
    made.await.unwrap_or_else(|e| ApiError(AppError::Other(format!("the change stopped unexpectedly: {e}"))).into_response())
}

fn build_router(state: ApiState) -> Router {
    use tower_http::cors::CorsLayer;
    use routes as h;

    let protected = Router::new()
        // Providers, zones, library
        .route("/api/providers", get(h::list_providers).post(h::upsert_provider))
        .route("/api/providers/:id", axum::routing::delete(h::delete_provider))
        .route("/api/providers/:id/models", get(h::provider_models))
        .route("/api/zones", get(list_zones).post(h::upsert_zone))
        .route("/api/thinking-profile", get(h::thinking_profile))
        .route("/api/zones/:id", axum::routing::delete(h::delete_zone))
        .route("/api/zones/:id/keep", post(h::keep_zone))
        .route("/api/zone-fallbacks", get(h::list_zone_fallbacks))
        .route("/api/zones/:id/sandbox-allow", post(h::zone_sandbox_allow))
        .route("/api/zones/:id/probe", post(h::probe_zone))
        .route("/api/zones/:id/return", post(h::return_zone))
        .route("/api/zone-library", get(h::list_library).post(h::upsert_library))
        .route("/api/zone-library/link", post(h::fetch_zone_link))
        .route("/api/zone-library/:id", axum::routing::delete(h::delete_library))
        // Projects, tags
        .route("/api/projects", get(list_projects).post(h::upsert_project))
        .route("/api/projects/schema", get(h::project_schema))
        .route(
            "/api/projects/:id",
            get(h::get_project).patch(h::patch_project).delete(h::delete_project),
        )
        .route("/api/tags", get(list_tags).post(h::upsert_tag))
        .route("/api/tags/:id", axum::routing::delete(h::delete_tag))
        .route("/api/chat-tags", get(h::all_chat_tags))
        // Chats
        .route("/api/chats", get(list_chats).post(create_chat))
        .route("/api/search", get(h::search_messages))
        .route("/api/brain", get(h::brain_status))
        .route("/api/brain/search", get(h::brain_search))
        .route("/api/brain/ask", post(h::brain_ask))
        .route("/api/brain/refresh", post(h::brain_refresh))
        .route("/api/brain/facts", get(h::brain_facts))
        .route("/api/brain/facts/:id", axum::routing::delete(h::brain_delete_fact))
        .route("/api/brain/optout", post(h::brain_set_optout))
        .route("/api/brain/mail", get(h::brain_mail_sources))
        .route("/api/brain/mail/sources", post(h::brain_mail_set_source))
        .route("/api/brain/mail/:id", get(h::brain_mail_get))
        .route("/api/brain/entities", get(h::brain_entities))
        .route("/api/brain/entities/:id", get(h::brain_entity).patch(h::brain_entity_update))
        .route("/api/brain/entities/:id/merge", post(h::brain_entity_merge))
        .route("/api/runs", get(h::list_saved_runs).post(h::upsert_saved_run))
        .route("/api/runs/:id", axum::routing::delete(h::delete_saved_run))
        .route("/api/runs/:id/render", post(h::render_saved_run))
        .route("/api/chats/:id", axum::routing::delete(h::delete_chat))
        .route("/api/chats/:id/restore", post(h::restore_chat))
        .route("/api/projects/:id/restore", post(h::restore_project))
        .route("/api/chats/:id/archive", post(h::set_chat_archived))
        .route("/api/chats/:id/lock", post(h::lock_chat))
        .route("/api/chats/:id/unlock", post(h::unlock_chat))
        .route("/api/chat-locks", get(h::chat_lock_status))
        .route("/api/chat-locks/activity", post(h::chat_lock_activity))
        .route("/api/chats/:id/messages", get(get_messages).post(send_message).layer(axum::extract::DefaultBodyLimit::max(MESSAGE_BODY)))
        .route("/api/chats/:id/research", get(h::list_research).post(start_research))
        .route("/api/research/:id", get(h::get_research))
        .route("/api/research/:id/stop", post(h::stop_research))
        .route("/api/chats/:id/compete", get(h::list_compete).post(start_compete))
        .route("/api/compete/:id", get(h::get_compete))
        .route("/api/compete/:id/candidates/:k/diff", get(h::compete_diff))
        .route("/api/compete/:id/stop", post(h::stop_compete))
        .route("/api/compete/:id/pick", post(h::pick_compete))
        .route("/api/chats/:id/reviews", get(h::list_reviews))
        .route("/api/reviews/:id", get(h::get_review))
        // A board's items (pictures inside) are up to 24 MB, as is a recording: past axum's 2 MB default these were refused.
        .route("/api/boards", get(h::list_boards).post(h::create_board).layer(axum::middleware::from_fn(board_body_limit)))
        .route("/api/boards/:id", get(h::get_board).patch(h::update_board).delete(h::delete_board).layer(axum::middleware::from_fn(board_body_limit)))
        .route("/api/notebooks", get(h::list_notebooks).post(h::create_notebook))
        .route("/api/notebooks/:id", get(h::get_notebook).patch(h::update_notebook).delete(h::delete_notebook))
        .route("/api/notebooks/:id/audio", get(h::get_notebook_audio).put(h::set_notebook_audio).delete(h::delete_notebook_audio).layer(axum::extract::DefaultBodyLimit::max(560 * 1024 * 1024)))
        .route("/api/notebooks/:id/process", post(h::process_notebook))
        .route("/api/notebooks/:id/card", post(h::place_notebook_card))
        .route("/api/notebooks/:id/pages", post(h::lay_out_notebook))
        .route("/api/notebooks/:id/record", post(h::start_notebook_recording))
        .route("/api/notebooks/:id/record/stop", post(h::stop_notebook_recording))
        .route("/api/notebooks/:id/record/level", get(h::notebook_recording_level))
        .route("/api/notebooks/:id/entries", post(h::add_notebook_entry).layer(axum::extract::DefaultBodyLimit::max(24 * 1024 * 1024)))
        .route("/api/notebooks/:id/entries/:entryId", axum::routing::patch(h::update_notebook_entry).delete(h::delete_notebook_entry))
        .route("/api/notebooks/:id/entries/:entryId/photo", get(h::get_notebook_photo))
        .route("/api/reminders", get(h::list_reminders).post(h::create_reminder))
        .route("/api/reminders/:id", axum::routing::patch(h::update_reminder).delete(h::delete_reminder))
        .route("/api/reminders/:id/schedule", post(h::schedule_reminder))
        .route("/api/reminders/:id/automation", post(h::run_reminder_automation))
        .route("/api/boards/:id/pin", post(h::pin_board))
        .route("/api/boards/:id/desk", post(h::board_desk))
        .route("/api/boards/:id/cards", post(h::board_add_card))
        .route("/api/boards/:id/grid", post(h::board_fill))
        .route("/api/boards/grid", post(h::board_make_grid))
        .route("/api/boards/:id/cards/open", post(h::board_open_card))
        .route("/api/chats/:id/tail", get(h::chat_tail))
        .route("/api/chats/:id/handover", get(h::chat_handover))
        .route("/api/chats/:id/handover/sent", post(h::chat_handover_sent))
        .route("/api/chats/:id/handover/:key", axum::routing::delete(h::chat_handover_take_off))
        .route("/api/boards/:id/arrows/:item/connect", post(h::board_connect_arrow))
        .route("/api/boards/:id/reviews", get(h::board_reviews))
        .route("/api/boards/:id/flowchart", post(h::board_flowchart))
        .route("/api/boards/:id/pdf", post(h::board_pdf))
        .route("/api/boards/:id/snapshot", post(h::board_snapshot))
        .route("/api/board-snapshots/:id", post(h::board_snapshot_answer))
        .route("/api/speed-report", get(h::speed_report))
        .route("/api/speed-report/:id", post(h::speed_report_answer))
        .route("/api/graphics", get(h::graphics))
        .route("/api/app/restart", post(h::app_restart))
        .route("/api/boards/:id/tree", post(h::board_tree))
        .route("/api/calc", post(h::calc))
        .route("/api/boards/:id/present", post(h::board_present))
        .route("/api/boards/:id/versions", get(h::board_versions).post(h::board_save_version))
        .route("/api/boards/:id/versions/:versionId/restore", post(h::board_restore_version))
        .route("/api/boards/:id/versions/:versionId/copy", post(h::board_copy_version))
        .route("/api/boards/:id/copy", post(h::board_copy_joined))
        .route("/api/boards/:id/pictures", post(h::board_put_picture).layer(axum::middleware::from_fn(board_body_limit)))
        .route("/api/boards/:id/audio", get(h::board_get_audio).put(h::board_set_audio).delete(h::board_delete_audio).layer(axum::middleware::from_fn(board_body_limit)))
        .route("/api/boards/import-dpo", post(h::board_import_dpo))
        .route("/api/boards/pictures/:hash", get(h::board_picture))
        .route("/api/reviews/:id/dismiss", post(h::dismiss_review))
        .route("/api/chats/:id/messages/:messageId", axum::routing::patch(h::update_message))
        .route("/api/chats/:id/messages/from", axum::routing::delete(h::delete_messages_from))
        .route(
            "/api/chats/:id/participant-messages",
            axum::routing::delete(h::delete_participant_messages),
        )
        .route("/api/chats/:id/zone", post(set_chat_zone))
        .route("/api/chats/:id/smart", post(h::set_chat_smart))
        .route("/api/chats/:id/spend-limit", post(h::set_chat_spend_limit))
        .route("/api/chats/:id/plan-mode", post(h::set_chat_plan_mode))
        .route("/api/chats/:id/plan-entry", post(h::set_chat_plan_entry))
        .route("/api/chats/:id/plans", get(h::list_plans))
        .route("/api/chats/:id/plans/pending", get(h::pending_plan))
        .route("/api/plans/:id", get(h::get_plan))
        .route("/api/plans/:id/approve", post(h::approve_plan))
        .route("/api/plans/:id/reject", post(h::reject_plan))
        .route("/api/plans/:id/discard", post(h::discard_plan))
        .route("/api/plans/:id/continue", post(h::continue_plan))
        .route("/api/plans/:id/steps", post(h::update_plan_steps))
        .route("/api/plans/:id/steps/:stepId/skip", post(h::skip_plan_step))
        .route("/api/plans/:id/stop", post(h::request_plan_stop))
        .route("/api/chats/:id/plan-tree", get(h::plan_tree))
        .route("/api/chats/:id/events", get(h::list_session_events))
        .route("/api/chats/:id/title", post(h::rename_chat))
        .route("/api/chats/:id/pin", post(h::pin_chat))
        .route("/api/chats/:id/generate-title", post(h::generate_title))
        .route("/api/chats/:id/compact", post(h::compact_chat))
        .route("/api/schedules", get(h::list_scheduled_runs).post(h::upsert_scheduled_run))
        .route("/api/schedules/:id", axum::routing::delete(h::delete_scheduled_run))
        .route("/api/schedules/:id/run", post(h::run_scheduled_now))
        .route("/api/triggers", get(h::list_triggers).post(h::upsert_trigger))
        .route("/api/triggers/:id", axum::routing::delete(h::delete_trigger))
        .route("/api/triggers/:id/enabled", post(h::set_trigger_enabled))
        .route("/api/triggers/:id/fire", post(h::fire_trigger))
        .route("/api/triggers/:id/board", post(h::trigger_to_board))
        .route("/api/trigger-runs", get(h::list_trigger_runs))
        .route("/api/trigger-runs/:id/answer", post(h::answer_trigger_approval))
        .route("/api/trigger-runs/:id/retry", post(h::retry_trigger_run))
        .route("/api/trigger-runs/:id/stop", post(h::stop_trigger_run))
        .route("/api/google", get(h::google_status))
        .route("/api/google/connect", post(h::google_connect))
        .route("/api/google/disconnect", post(h::google_disconnect))
        .route("/api/connections/find", post(h::find_local_services))
        .route("/api/connections/check", post(h::check_connection))
        .route("/api/keychain", get(h::keychain_status).post(h::ask_keychain))
        .route("/api/secrets", get(h::list_secrets).post(h::add_secret))
        .route("/api/secrets/:name", axum::routing::patch(h::update_secret).delete(h::delete_secret))
        // Live sharing (docs/LIVE_SHARING.md): the host's side; guests have `/api/guest/…`.
        .route("/api/chats/:id/share", get(h::get_chat_share).post(h::start_chat_share).patch(h::update_chat_share).delete(h::end_chat_share))
        .route("/api/chats/:id/share/guests/:guestId", axum::routing::delete(h::remove_chat_guest).patch(h::set_chat_guest_access))
        .route("/api/boards/:id/share", get(h::get_board_share).post(h::start_board_share).delete(h::end_board_share))
        .route("/api/boards/:id/share/cursor", post(h::board_share_cursor))
        .route("/api/boards/join", post(h::join_board))
        .route("/api/boards/:id/host-ask", get(h::get_host_agent).post(h::ask_host_agent))
        .route("/api/chats/:id/share/presence", post(h::chat_share_presence))
        .route("/api/goals", get(h::list_goals).post(h::create_goal))
        .route("/api/goals/estimate", post(h::estimate_goal))
        .route("/api/goal-templates", get(h::list_goal_templates).post(h::create_goal_template))
        .route("/api/goal-templates/:id", axum::routing::patch(h::update_goal_template).delete(h::delete_goal_template))
        .route("/api/goals/:id/template", post(h::save_goal_template))
        .route("/api/goals/summary", get(h::goals_summary))
        .route("/api/goals/:id/summary", get(h::goal_summary))
        .route("/api/goals/:id", get(h::get_goal).delete(h::delete_goal))
        .route("/api/goals/:id/pause", post(h::pause_goal))
        .route("/api/goals/:id/changes", get(h::goal_changes))
        .route("/api/goals/:id/apply", post(h::apply_goal_changes))
        .route("/api/goals/:id/resume", post(h::resume_goal))
        .route("/api/goals/:id/merge", get(h::goal_merge_preview).post(h::merge_goal))
        .route("/api/goals/:id/cancel", post(h::cancel_goal))
        .route("/api/goals/:id/checkin", post(h::check_in_goal))
        .route("/api/goals/:id/items", get(h::goal_items).post(h::set_goal_items))
        .route("/api/goals/:id/items/:itemId/retry", post(h::retry_goal_item))
        .route("/api/goals/:id/board", post(h::goal_to_board))
        .route("/api/goal-cards/:id", post(h::answer_goal_card))
        .route("/api/projects/:id/setup", post(h::setup_new_project))
        .route("/api/projects/:id/draw-icon", post(h::draw_project_icon))
        .route("/api/icons", get(h::list_generated_icons))
        .route("/api/icons/:id", axum::routing::delete(h::delete_generated_icon))
        .route("/api/projects/:id/study", get(h::study_overview))
        .route("/api/projects/:id/study/due", get(h::due_study_cards))
        .route("/api/study/tools", get(h::list_study_tools))
        .route("/api/chats/:id/study-tools", post(run_study_tool))
        .route("/api/chats/:id/study-teach", post(run_teach_next))
        .route("/api/study/sets/:id/probe", get(h::study_probe))
        .route("/api/study/sets/:id", get(h::get_study_set).delete(h::delete_study_set))
        .route("/api/study/sets/:id/sheet", axum::routing::put(h::update_study_cheatsheet))
        .route(
            "/api/projects/:id/scratchpad",
            get(h::get_study_scratchpad).put(h::write_study_scratchpad),
        )
        .route("/api/study/cards/:id/review", post(h::review_study_card))
        .route("/api/study/questions/:id/answer", post(h::answer_study_question))
        .route("/api/chats/:id/rolling-context", post(h::set_chat_rolling_context))
        .route("/api/chats/:id/pins", get(h::list_context_pins))
        .route("/api/chats/:id/pins/:pinId", axum::routing::delete(h::delete_context_pin))
        .route("/api/chats/:id/project", post(h::set_chat_project))
        .route("/api/chats/:id/project-context", post(h::set_chat_project_context))
        .route("/api/chats/:id/knowledge", post(h::set_chat_knowledge))
        .route("/api/chats/:id/tags", get(h::chat_tags).post(h::add_chat_tag))
        .route("/api/chats/:id/tags/:tagId", axum::routing::delete(h::remove_chat_tag))
        .route("/api/chats/:id/tags/:tagId/context", post(h::set_chat_tag_context))
        .route(
            "/api/chats/:id/perspectives",
            get(list_perspectives).post(add_perspective).delete(remove_perspective),
        )
        .route("/api/chats/:id/perspective-mode", post(h::set_perspective_mode))
        .route("/api/chats/:id/models", post(h::set_chat_models))
        .route("/api/chats/:id/subagents", get(h::list_subagents).post(h::set_subagents))
        .route("/api/chats/:id/subchats", get(h::subchat_tree))
        .route("/api/chats/:id/branch", post(h::branch_chat))
        .route("/api/chats/:id/regenerate", post(regenerate))
        .route(
            "/api/chats/:id/resume",
            post(resume).get(h::get_limit_resume).delete(h::cancel_limit_resume),
        )
        .route("/api/chats/:id/resume/now", post(h::run_limit_resume_now))
        .route("/api/limit-resumes", get(h::list_limit_resumes))
        .route("/api/plan-usage", get(h::plan_usage))
        .route("/api/help", get(h::help_topics))
        .route("/api/chats/:id/turn-state", get(h::chat_turn_state))
        .route("/api/interrupted", get(h::list_interrupted_runs))
        .route("/api/chats/:id/regenerate-participant", post(h::regenerate_participant))
        .route("/api/chats/:id/cancel", post(cancel))
        .route("/api/chats/:id/approval", post(h::respond_approval))
        .route("/api/chats/:id/queue", post(h::queue_message))
        .route("/api/chats/:id/queue/:messageId", axum::routing::delete(h::cancel_queued))
        .route("/api/chats/:id/pending", get(h::list_pending))
        .route("/api/chats/:id/pending/:pid/send", post(h::send_pending))
        .route("/api/chats/:id/pending/:pid", axum::routing::delete(h::discard_pending))
        .route("/api/chats/:id/terminals", get(h::list_terminals).post(h::start_terminal))
        .route(
            "/api/chats/:id/terminals/:terminalId",
            get(h::read_terminal).delete(h::stop_terminal),
        )
        .route("/api/chats/:id/terminals/:terminalId/input", post(h::write_terminal))
        .route("/api/chats/:id/browser", get(h::browser_view).delete(h::browser_close))
        .route("/api/chats/:id/browser/steps", get(h::browser_steps))
        .route("/api/chats/:id/browser/take-over", post(h::browser_take_over))
        .route("/api/chats/:id/browser/window", post(h::browser_window))
        .route("/api/chats/:id/browser/input", post(h::browser_input))
        .route("/api/browser/shots/:id", get(h::browser_shot))
        .route("/api/browser/profiles", get(h::browser_profiles))
        .route("/api/browser/profiles/:zoneId", axum::routing::delete(h::browser_wipe_profile))
        .route("/api/chats/:id/working-dir", get(h::chat_working_dir))
        .route(
            "/api/chats/:id/paths",
            get(h::list_chat_paths).post(h::grant_chat_path).delete(h::revoke_chat_path),
        )
        .route("/api/fs/stat", get(h::stat_path))
        .route("/api/fs/context", get(h::path_context))
        .route("/api/fs/list", get(h::list_dir))
        .route("/api/fs/watch", post(h::watch_dir))
        .route("/api/fs/recent-folders", get(h::recent_folders))
        .route("/api/home/chats", get(h::home_chats))
        .route("/api/fs/file", get(h::read_workspace_file).put(h::write_workspace_file).post(h::create_workspace_file))
        .route("/api/fs/reveal", post(h::reveal_path))
        .route("/api/claude-code/scan", get(h::claude_code_scan))
        .route("/api/claude-code/import", post(h::claude_code_import))
        .route("/api/chats/:id/fix-diagram", post(h::fix_diagram))
        .route("/api/chats/:id/usage", get(h::chat_usage))
        // Reversible work
        .route("/api/chats/:id/checkpoints", get(h::list_checkpoints))
        .route("/api/chats/:id/markdown", get(h::chat_markdown))
        .route("/api/chats/:id/turn-changes", get(h::list_turn_changes))
        .route("/api/chats/:id/turn-changes/diff", get(h::turn_change_diff))
        .route("/api/chats/:id/checkpoints/since/:messageId", get(h::checkpoints_since))
        .route("/api/chats/:id/restore-to/:messageId", post(h::restore_to_message))
        .route("/api/chats/:id/rewind-to/:messageId", post(h::rewind_to_message))
        .route("/api/chats/:id/rewind-forward", post(h::rewind_forward))
        .route("/api/chats/:id/rewind-status", get(h::rewind_status))
        .route("/api/checkpoints/:id/restore", post(h::restore_checkpoint))
        .route("/api/checkpoints/usage", get(h::checkpoint_usage))
        .route("/api/checkpoints/prune", post(h::prune_checkpoints))
        .route(
            "/api/chats/:id/staged-edits",
            get(h::list_staged).delete(h::discard_all_staged),
        )
        .route("/api/chats/:id/staged-edits/apply", post(h::apply_all_staged))
        .route("/api/staged-edits", get(h::chats_with_staged))
        .route("/api/staged-edits/:id/apply", post(h::apply_staged))
        .route("/api/staged-edits/:id", axum::routing::delete(h::discard_staged))
        .route("/api/chats/:id/team", get(h::team_board))
        .route("/api/chats/:id/team/notes", post(h::post_team_note))
        // Skills, memory, MCP
        .route("/api/skills", get(h::list_skills).post(h::upsert_skill))
        .route("/api/skills/:id", axum::routing::delete(h::delete_skill))
        .route("/api/skills/:id/enabled", post(h::set_skill_enabled))
        .route("/api/skill-packs", get(h::list_skill_packs))
        .route("/api/skills/commands", get(h::list_skill_commands))
        .route("/api/skills/invoke", post(h::invoke_skill))
        .route("/api/skill-packs/root", get(h::skill_packs_root))
        .route("/api/memories", get(h::list_memories).post(h::upsert_memory))
        .route("/api/memories/count", get(h::count_memories))
        .route("/api/memories/:id", axum::routing::delete(h::delete_memory))
        .route("/api/memories/:id/pin", post(h::pin_memory))
        .route("/api/memories/:id/move", post(h::move_memory))
        .route("/api/memories/file", post(h::file_memories))
        .route("/api/chats/:id/memories/map", get(h::memory_map))
        .route("/api/chats/:id/memories/recall", get(h::recall_memories))
        .route("/api/mcp/servers", get(h::list_mcp_servers).post(h::upsert_mcp_server))
        .route("/api/mcp/servers/:id", axum::routing::delete(h::delete_mcp_server))
        .route("/api/mcp/servers/:id/connect", post(h::connect_mcp_server))
        .route("/api/mcp/servers/:id/resources", get(h::list_mcp_resources))
        .route("/api/mcp/servers/:id/resources/read", post(h::read_mcp_resource))
        .route("/api/mcp/servers/:id/prompts", get(h::list_mcp_prompts))
        .route("/api/mcp/servers/:id/prompts/get", post(h::get_mcp_prompt))
        .route("/api/mcp/servers/:id/approve", post(h::approve_mcp_server))
        .route("/api/mcp/servers/approve-all", post(h::approve_mcp_servers))
        .route("/api/mcp/servers/:id/revoke", post(h::revoke_mcp_server))
        .route("/api/mcp/servers/:id/keep-tools", post(h::keep_mcp_tools))
        .route("/api/mcp/servers/:id/disconnect", post(h::disconnect_mcp_server))
        .route("/api/mcp/tools/:toolId/danger", post(h::set_mcp_tool_danger))
        .route("/api/mcp/servers/:id/diagnose", get(h::diagnose_mcp_server))
        .route("/api/connectors", get(h::list_connectors))
        .route("/api/connectors/install", post(h::install_connector))
        .route("/api/connectors/import", post(h::import_connectors))
        .route("/api/connectors/:entryId", axum::routing::delete(h::delete_connector))
        // Knowledge
        .route("/api/knowledge", get(h::global_kb).delete(h::clear_global_kb))
        .route("/api/knowledge/config", post(h::set_global_kb_config))
        .route("/api/knowledge/index", post(h::index_global_kb))
        .route("/api/knowledge/documents", get(h::global_kb_documents))
        .route(
            "/api/knowledge/documents/:documentId",
            axum::routing::delete(h::remove_kb_document),
        )
        .route(
            "/api/projects/:id/knowledge",
            get(h::project_kb_status).delete(h::clear_project_kb),
        )
        .route("/api/projects/:id/knowledge/config", post(h::set_project_kb_config))
        .route("/api/projects/:id/knowledge/index", post(h::index_project_kb))
        .route("/api/projects/:id/sources/url", post(h::add_project_url))
        .route("/api/projects/:id/sources", get(h::list_project_sources).post(h::add_project_sources_api))
        .route("/api/projects/:id/sources/reindex", post(h::index_project_kb))
        .route("/api/projects/:id/sources/:documentId", axum::routing::delete(h::remove_project_source))
        .route("/api/projects/:id/knowledge/default", post(h::set_project_kb_default))
        .route("/api/projects/:id/knowledge/documents", get(h::project_kb_documents))
        // Tools, usage, settings, storage
        .route("/api/transcribe", post(h::transcribe_upload))
        .route("/api/voice/voices", get(h::list_tts_voices))
        .route("/api/voice/cloned", get(h::list_cloned_voices).post(h::create_cloned_voice))
        .route("/api/voice/cloned/:name", axum::routing::delete(h::delete_cloned_voice).put(h::set_cloned_voice_text))
        .route("/api/voice/speech", post(h::synthesize_speech))
        .route("/api/voice/speech/summary", post(h::summarize_for_speech))
        .route("/api/voice/local-stt", get(h::local_stt_status))
        .route("/api/voice/local-stt/install", post(h::install_local_stt))
        .route("/api/voice/local-stt/cancel", post(h::cancel_local_stt_install))
        .route("/api/voice/local-stt/models/:model", axum::routing::delete(h::remove_local_stt_model))
        .route("/api/voice/local-stt/gpu-engine", axum::routing::delete(h::remove_local_stt_gpu_engine))
        .route("/api/tools", get(h::list_tools))
        .route("/api/tools/presets", get(h::list_tool_presets))
        .route("/api/first-request", post(h::first_request))
        .route("/api/layout", get(h::get_layout).put(h::set_layout))
        .route("/api/layout/show", post(h::show_tab))
        .route("/api/sync/changes", get(h::sync_changes))
        // A tool output can be tens of MB: this route takes what the default 2 MB limit refuses.
        .route("/api/sync/apply", post(h::sync_apply).layer(axum::extract::DefaultBodyLimit::max(256 << 20)))
        .route("/api/sync/now", post(h::sync_now))
        .route("/api/wake", post(h::wake))
        .route("/api/sync/give-back", post(h::sync_give_back))
        .route("/api/sync/status", get(h::sync_status))
        .route("/api/layout/windows", post(h::open_window))
        .route("/api/layout/windows/:window", axum::routing::delete(h::close_window))
        .route("/api/layout/move", post(h::move_tab))
        .route("/api/quick", get(h::quick_status))
        .route("/api/quick/window", post(h::quick_window))
        .route("/api/window", get(h::get_window).patch(h::set_window))
        .route("/api/quick/chat", post(h::quick_chat))
        .route("/api/quick/open-in-main", post(h::quick_open_in_main))
        .route("/api/tool-usage", get(h::tool_usage).delete(h::reset_tool_usage))
        .route("/api/usage", get(h::lifetime_usage))
        .route("/api/usage/projects", get(h::usage_by_project))
        .route("/api/usage/history", get(h::usage_history))
        .route("/api/usage/trends", get(h::usage_trends))
        .route("/api/usage/nudge/dismiss", post(h::usage_nudge_dismiss))
        .route("/api/usage/review", get(h::usage_review_prompt).post(h::usage_review))
        .route("/api/chats/:id/zone-snapshot", get(h::get_zone_snapshot))
        .route("/api/chats/:id/zone-snapshot/refresh", post(h::refresh_zone_snapshot))
        .route("/api/stats", get(h::db_stats))
        .route("/api/data/vacuum", post(h::vacuum_database))
        .route("/api/old-results", get(h::count_old_results).delete(h::delete_old_results))
        .route("/api/settings/export", get(h::export_settings).post(h::export_settings_selected))
        .route("/api/settings/import", post(h::import_settings))
        .route("/api/settings/import/plan", post(h::plan_settings_import))
        .route("/api/library/source", get(h::get_library_source).put(h::set_library_source))
        .route("/api/library/packs", get(h::library_packs))
        .route("/api/library/preview", post(h::library_preview))
        .route("/api/library/install", post(h::library_install))
        .route("/api/library/update/preview", post(h::library_update_preview))
        .route("/api/library/update", post(h::library_update))
        .route("/api/packs/export", post(h::export_pack))
        .route("/api/packs/preview", post(h::preview_pack).layer(axum::extract::DefaultBodyLimit::max(256 << 20)))
        .route("/api/packs/link", post(h::open_install_link))
        .route("/api/packs/install", post(h::install_pack).layer(axum::extract::DefaultBodyLimit::max(256 << 20)))
        .route(
            "/api/settings/:key",
            get(h::get_setting).put(h::set_setting).patch(h::patch_setting).delete(h::delete_setting),
        )
        .route("/api/theme", get(h::get_theme).patch(h::patch_theme))
        // Remote access (0.17.0)
        .route("/api/remote", get(h::remote_status))
        .route("/api/network-interfaces", get(h::network_interfaces))
        .route("/api/devices", get(h::list_devices))
        .route("/api/devices/:id", axum::routing::delete(h::revoke_device).post(h::rename_device))
        .route("/api/pairing", get(h::pairing_status).post(h::open_pairing).delete(h::close_pairing))
        .route("/api/pairing/arm", post(h::arm_pairing))
        .route("/api/approvals", get(h::pending_approvals))
        .route("/api/approvals/words", post(h::app_call_words))
        .route("/api/questions", get(h::pending_questions))
        .route("/api/chats/:id/questions", get(h::chat_questions))
        .route("/api/questions/:id/answer", post(h::answer_question))
        // The other half of the frontend's one seam: `listen`, as a stream.
        .route("/api/events", get(events::events))
        .route("/api/mirror", post(h::mirror_all))
        .route("/api/chats/:id/kept-edits", get(h::kept_edits))
        .route("/api/mirror/old", get(h::old_mirror_copies).delete(h::delete_old_mirror_copies))
        .route("/api/import/chats", post(h::import_chats))
        .route("/api/import/chats/upload", post(h::import_chats_upload).layer(axum::extract::DefaultBodyLimit::max(256 << 20)))
        .route("/api/mirror/import", post(h::import_markdown));
    // Mounted on the browser listener only, so neither `app_control` (which
    // routes through this same function) nor a paired phone has the route.
    let protected = match state.local_port {
        Some(_) => protected.route("/api/local/invoke", post(crate::remote::local::invoke)),
        None => protected,
    };
    let protected = protected
        // Innermost, so a dry run passes the same doors (auth, chat locks) as the call it asks about.
        .route_layer(middleware::from_fn_with_state(state.clone(), h::dry_run))
        .route_layer(middleware::from_fn(once))
        // Inside auth (route layers wrap outward), so a stranger is told
        // "unauthorized" rather than which chats are locked.
        .route_layer(middleware::from_fn_with_state(state.db.clone(), chat_lock_mw))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth_mw));

    let guest = guest_routes(&state);

    let mut public = Router::new();
    if state.local_port.is_some() {
        public = public
            .route("/api/local/login", post(crate::remote::local::login))
            .route("/api/local/file/:token/*rest", get(crate::remote::local::file))
            .fallback(crate::remote::local::asset);
    } else {
        // The UI on the network address too, when the user asked (`apiServeUi`).
        public = public.fallback(crate::remote::local::network_asset.layer(squeezed_well()));
    }
    let router = public
        // Both discovery routes are unauthenticated on purpose: a caller trying
        // to work out why nothing answers must not have to authenticate to find
        // out that its token is the thing that is wrong.
        .route("/api/health", get(health).route_layer(middleware::from_fn(own_pages_only)))
        .route("/api/routes", get(routes::routes).route_layer(middleware::from_fn(own_pages_only)))
        // Pairing is the *only* unauthenticated write on the surface, and it
        // has to be: a device with no token is exactly what it is for. What
        // keeps that honest is on the other side — see `remote::pairing`. There
        // is no window unless the user opened one on the desktop, the code is
        // single-use, it expires, and five wrong answers burn it.
        .route("/api/pair", made_once(post(h::pair)).route_layer(middleware::from_fn(own_pages_only)))
        .route("/api/pair/request", post(h::pair_request).route_layer(middleware::from_fn(own_pages_only)))
        // A webhook carries its own token (docs/TRIGGERS.md), so apps and
        // scripts that can't hold a bearer token can call it.
        .route("/api/hooks/:id", post(h::webhook))
        .route("/guest", get(crate::remote::share::page))
        .route("/guest/board", get(crate::remote::share::board_page))
        .route(
            "/api/guest/join",
            made_once(post(crate::remote::share::join_route).route_layer(middleware::from_fn(crate::remote::funnel::join_limit))).route_layer(middleware::from_fn(own_pages_only)),
        )
        .merge(guest)
        .layer(middleware::from_fn(never_on_a_dry_run))
        .merge(protected)
        .layer(middleware::from_fn_with_state(state.clone(), notify_gui_mw))
        .layer(middleware::from_fn(json_errors_mw))
        .layer(CorsLayer::permissive());
    // Outermost, so a rebound hostname is refused before anything — even the
    // UI's own files — is served to it.
    let router = match state.local_port {
        Some(_) => router.layer(middleware::from_fn_with_state(state.clone(), crate::remote::local::host_check)),
        None => router.layer(middleware::from_fn(same_as_before)).layer(squeezed()).layer(middleware::from_fn(crate::remote::local::lan_host_check)),
    };
    router.with_state(state)
}

/// The routes with no `h::dry_run` in front of them: a dry run stops here, before their handlers.
async fn never_on_a_dry_run(req: axum::extract::Request, next: Next) -> Response {
    if req.extensions().get::<DryRun>().is_some() {
        return StatusCode::NOT_MODIFIED.into_response();
    }
    next.run(req).await
}

/// The routes that ask for no token answer our own pages only: the phone app, a page this address served, and a page
/// on the same computer (the dev window). A browser names the page in `Origin`; an app or a script sends none. Behind a
/// proxy of the user's own that changes `Host`, the browser itself says it is the same address.
async fn own_pages_only(req: axum::extract::Request, next: Next) -> Response {
    let other_site = {
        let head = |name| req.headers().get(name).map(|v: &axum::http::HeaderValue| v.to_str().unwrap_or("?").to_ascii_lowercase());
        let same = req.headers().get("sec-fetch-site").is_some_and(|v| v == "same-origin");
        !same && head(axum::http::header::ORIGIN).is_some_and(|o| !own_page(&o, head(axum::http::header::HOST).as_deref().unwrap_or("")))
    };
    if other_site {
        return (StatusCode::FORBIDDEN, Json(json!({ "error": "this address answers MultiZone's own pages and apps, not other websites" }))).into_response();
    }
    next.run(req).await
}

fn own_page(origin: &str, host: &str) -> bool {
    let Some((scheme, at)) = origin.split_once("://") else { return false };
    let name = at.rsplit_once(':').map_or(at, |(n, _)| n);
    match scheme {
        "tauri" => at == "localhost",
        "http" | "https" => at == host || at == "tauri.localhost" || matches!(name, "localhost" | "127.0.0.1"),
        _ => false,
    }
}

/// axum's own refusals (bad JSON body, wrong method, a body too large) come back
/// as plain text or empty; every other error on the surface is `{"error": …}`.
/// Make them one shape, so a caller reads `error` whatever refused it.
async fn json_errors_mw(mut req: axum::extract::Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    // An empty body reads as `{}`: a bare POST to a route whose fields are all
    // optional (restore, render) is a valid call, not a JSON parse error.
    // Asked of the body, not the headers: app_control's in-process call has no
    // Content-Length, so a header check emptied every body it sent.
    let bare = axum::body::HttpBody::size_hint(req.body()).exact() == Some(0);
    if api && bare && matches!(*req.method(), axum::http::Method::POST | axum::http::Method::PUT | axum::http::Method::PATCH) {
        req.headers_mut().insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
        *req.body_mut() = axum::body::Body::from("{}");
        req.headers_mut().insert(axum::http::header::CONTENT_LENGTH, "2".parse().unwrap());
    }
    let res = next.run(req).await;
    let status = res.status();
    let plain = res
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .map_or(true, |v| !v.to_str().unwrap_or("").contains("json"));
    if !api || !(status.is_client_error() || status.is_server_error()) || !plain {
        return res;
    }
    let (parts, body) = res.into_parts();
    let bytes = axum::body::to_bytes(body, 8192).await.unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes).trim().to_string();
    let msg = if text.is_empty() { status.canonical_reason().unwrap_or("error").to_lowercase() } else { text };
    let mut out = (status, Json(json!({ "error": msg }))).into_response();
    for h in [axum::http::header::ALLOW, axum::http::header::WWW_AUTHENTICATE] {
        if let Some(v) = parts.headers.get(&h) {
            out.headers_mut().insert(h, v.clone());
        }
    }
    out
}

/// Tell an open window that a request changed something.
///
/// A handful of routes already emitted their own targeted event and the rest
/// changed the database silently, which was survivable while the API's only
/// caller was a script driving a headless app. It stops being survivable once a
/// model can create a zone mid-conversation (`app_control`): the zone exists,
/// the sidebar does not show it, and the user is told about work they cannot
/// see. One event carrying the path, emitted for every write that succeeded,
/// leaves the window to decide what that path means for what it is displaying.
///
/// Writes only, successes only — a GET changes nothing, and a rejected write
/// changed nothing either.
fn is_news(method: &axum::http::Method, path: &str, status: StatusCode) -> bool {
    // A Files panel asks for its folder watch again every 30 s, and saying so woke every window for seconds each time.
    method != axum::http::Method::GET && status.is_success() && path != "/api/fs/watch"
}

async fn notify_gui_mw(
    State(st): State<ApiState>,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let response = next.run(req).await;
    if is_news(&method, &path, response.status()) {
        let _ = st.app.emit(
            "app-data-changed",
            json!({ "method": method.as_str(), "path": path }),
        );
    }
    response
}

// ─── Auth ───────────────────────────────────────────────────────────────────

/// The bearer token a request presented, if any.
fn bearer(req: &axum::extract::Request) -> Option<&str> {
    req.headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// The address this request came from, when the server knows one.
///
/// `None` for the in-process call the `app_control` tool makes, which has no
/// socket — so every use of this is "record it if we have it" rather than a
/// check that would reject the app's own tool for not having an IP.
fn peer_address(req: &axum::extract::Request) -> Option<String> {
    let peer = req.extensions().get::<axum::extract::ConnectInfo<SocketAddr>>().map(|ci| ci.0.ip());
    crate::remote::tailnet::caller(peer, req.headers())
}

/// Two credentials now, not one (0.17.0).
///
/// The static token from Settings still works and still means what it meant: a
/// script on this machine, or the in-process router call. A *device* token is
/// the one pairing mints, belongs to exactly one phone or tablet, and can be
/// revoked on its own — which is the entire reason it exists.
///
/// Whichever it was goes into the request extensions, so a handler that cares
/// can ask rather than guess.
async fn auth_mw(
    State(st): State<ApiState>,
    mut req: axum::extract::Request,
    next: Next,
) -> Response {
    let Some(token) = bearer(&req) else {
        return unauthorized();
    };
    // Compared before the database is touched: the static token is the common
    // case and is not worth a query.
    if crate::remote::pairing::constant_time_eq(token.as_bytes(), st.token.as_bytes()) {
        req.extensions_mut().insert(crate::remote::DeviceAuth::Static);
        return next.run(req).await;
    }
    if st.local_port.is_some() && crate::remote::local::session_valid(token) {
        let session = crate::remote::devices::hash_token(token);
        req.extensions_mut().insert(crate::remote::DeviceAuth::LocalBrowser(session));
        return next.run(req).await;
    }

    let token = token.to_string();
    let Some(device) = crate::remote::devices::authenticate(&st.db, &token).await else {
        // A phone clears the words it kept for this computer only on this answer.
        if crate::remote::devices::is_revoked(&st.db, &token).await {
            return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "revoked" }))).into_response();
        }
        return unauthorized();
    };
    let address = peer_address(&req);
    crate::remote::devices::touch(&st.db, &device, address.as_deref()).await;
    req.extensions_mut()
        .insert(crate::remote::DeviceAuth::Device(Box::new(device)));
    next.run(req).await
}

/// A locked chat is served over the API only to the device or browser tab
/// that unlocked it (0.21) — never to a script or a model's `app_read` on the
/// static token, and not to a phone because the window has it open: an unlock
/// is the holder's, for the person holding it (`chat_lock::Holder`).
///
/// One layer over every `/api/chats/:id/…` route rather than a check in each
/// handler, so a route added next release is covered the day it lands. Exempt:
/// `/lock` and `/unlock` themselves, `/restore` (Undo of a delete: the chat comes back as locked as it was), and `DELETE /api/chats/:id` (no
/// sub-path), which takes the lock's password in its body instead
/// (`chat_lock::ensure_may_delete`).
///
/// It also runs every request as its caller, so a check deeper in (a turn's
/// `ensure_open`, a tool reaching a sub-agent) asks about this caller's unlocks
/// rather than the window's.
async fn chat_lock_mw(
    State(db): State<SqlitePool>,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    let holder = crate::chat_lock::Holder::of(req.extensions().get::<crate::remote::DeviceAuth>());
    let mut chat = lock_checked_chat(req.uri().path()).map(|id| id.into_owned());
    if let Some((table, id)) = lock_checked_row(req.uri().path()) {
        chat = match crate::chat_lock::chat_of(&db, table, &id).await {
            Ok(chat) => chat,
            Err(e) => return ApiError(e.into()).into_response(),
        };
    }
    if let Some(id) = chat {
        match crate::chat_lock::lock_root(&db, &id).await {
            Ok(None) => {}
            Ok(Some(root)) if root == crate::chat_lock::DELETED => return ApiError(crate::chat_lock::gone(&id)).into_response(),
            Ok(Some(root)) if crate::chat_lock::is_unlocked_for(&holder, &root) => {}
            Ok(Some(_)) => {
                return (
                    StatusCode::LOCKED,
                    Json(json!({ "error": crate::chat_lock::LOCKED_MESSAGE })),
                )
                    .into_response()
            }
            Err(e) => return ApiError(e.into()).into_response(),
        }
    }
    crate::chat_lock::as_holder(holder, next.run(req)).await
}

/// The chat a path reads or acts inside, when the lock applies to it: its id decoded, as the handler gets it.
fn lock_checked_chat(path: &str) -> Option<std::borrow::Cow<'_, str>> {
    let (id, rest) = path.strip_prefix("/api/chats/")?.split_once('/')?;
    (!id.is_empty() && !rest.is_empty() && rest != "lock" && rest != "unlock" && rest != "restore").then(|| percent_encoding::percent_decode_str(id).decode_utf8_lossy())
}

/// The same for a path that names something of a chat by its own id: its table, and that id.
fn lock_checked_row(path: &str) -> Option<(&'static str, std::borrow::Cow<'_, str>)> {
    const ROWS: [(&str, &str); 5] = [
        ("/api/compete/", "compete_runs"),
        ("/api/reviews/", "reviews"),
        ("/api/browser/shots/", "browser_shots"),
        ("/api/staged-edits/", "staged_edits"),
        ("/api/checkpoints/", "checkpoints"),
    ];
    let (table, id) = ROWS.iter().find_map(|(at, table)| Some((*table, path.strip_prefix(at)?.split('/').next()?)))?;
    Some((table, percent_encoding::percent_decode_str(id).decode_utf8_lossy()))
}

fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response()
}

// ─── Error mapping ────────────────────────────────────────────────────────────

pub(crate) struct ApiError(pub AppError);

impl From<AppError> for ApiError {
    fn from(e: AppError) -> Self {
        ApiError(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let code = match &self.0 {
            // A row looked up by an id from the URL that isn't there is the
            // caller's mistake, not the server's (sweep 10: it answered 500).
            AppError::NotFound(_) | AppError::Db(sqlx::Error::RowNotFound) => StatusCode::NOT_FOUND,
            // So is an id in the body that names nothing (a project, a tag): the
            // insert or update fails its foreign key (sweep 30: it answered 500).
            AppError::Db(sqlx::Error::Database(e)) if e.is_foreign_key_violation() => StatusCode::NOT_FOUND,
            AppError::Invalid(_) => StatusCode::BAD_REQUEST,
            AppError::Conflict(_) => StatusCode::CONFLICT,
            AppError::BoardFull { limit, size, raise_to } => {
                let body = json!({ "error": self.0.to_string(), "limit": limit, "size": size, "raiseTo": raise_to });
                return (StatusCode::PAYLOAD_TOO_LARGE, Json(body)).into_response();
            }
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let error = match &self.0 {
            AppError::Db(sqlx::Error::Database(e)) if e.is_foreign_key_violation() => {
                "not found: an id in the request names nothing (a project, tag, zone or chat that isn't there)".to_string()
            }
            e => e.to_string(),
        };
        (code, Json(json!({ "error": error }))).into_response()
    }
}

pub(crate) type ApiResult<T> = Result<T, ApiError>;

// ─── Read endpoints ───────────────────────────────────────────────────────────

/// What the API can honestly say about itself (0.11.0).
///
/// The old answer was `{status: "ok"}`, which proves a socket and nothing else
/// — and only in the case where you didn't need to ask. These are five separate
/// questions with five separate answers, and a caller that cannot reach the app
/// needs to know *which one* is false:
///
/// - `enabled` — the user has switched the API on in Settings.
/// - `bound` — the socket actually bound. A port already in use used to leave
///   the toggle reading "on" with no server behind it.
/// - `answering` — trivially true here; if you are reading this, it answered.
/// - `tokenPresent` — a token is configured at all.
/// - `tokenAccepted` — *your* token is the right one. Reported without
///   requiring auth, because "is my token wrong" is exactly the question you
///   cannot ask through a door your token has to open.
async fn health(State(st): State<ApiState>, req: axum::extract::Request) -> impl IntoResponse {
    // Answers for a device token too, and says which kind it was: a phone whose
    // pairing has been revoked otherwise gets a bare 401 from every route and
    // no way to tell "revoked" from "the desktop moved" — which is exactly the
    // distinction this endpoint exists to draw.
    let presented = bearer(&req).map(str::to_string);
    let (token_accepted, token_kind) = match presented {
        Some(t) if t == st.token => (true, "static"),
        Some(t) => match crate::remote::devices::authenticate(&st.db, &t).await {
            Some(_) => (true, "device"),
            None => (false, "unknown"),
        },
        None => (false, "none"),
    };

    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(&st.db)
            .await
            .ok()
            .flatten();
    let settings: serde_json::Value = raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(serde_json::Value::Null);
    let enabled = settings.get("apiEnabled").and_then(|b| b.as_bool()).unwrap_or(false);

    let bind = crate::commands::api::read_bind_state(&st.db).await;

    Json(json!({
        "status": "ok",
        "name": "MultiZone",
        "version": env!("CARGO_PKG_VERSION"),
        "routeSetVersion": routes::ROUTE_SET_VERSION,
        "enabled": enabled,
        "bound": bind.as_ref().map(|b| b.ok).unwrap_or(true),
        "bindError": bind.as_ref().and_then(|b| b.error.clone()),
        "port": bind.as_ref().map(|b| b.port),
        "answering": true,
        "address": bind.as_ref().map(|b| b.address.clone()),
        "lan": bind.as_ref().map(|b| b.address != crate::commands::api::LOOPBACK).unwrap_or(false),
        "tokenPresent": !st.token.trim().is_empty(),
        "tokenAccepted": token_accepted,
        "tokenKind": token_kind,
        "pairingOpen": crate::remote::pairing::status().is_some(),
        // For a browser pairing itself: what to call the desktop, and itself.
        "machine": crate::remote::local::machine_name(),
        "clientAddress": peer_address(&req),
        // For a phone's Wake-on-LAN; only shown to a paired device.
        "mac": if token_accepted { crate::wake::local_mac_cached(bind.as_ref().map(|b| b.address.as_str())).await } else { None },
    }))
}

async fn list_zones(State(st): State<ApiState>, Query(q): Query<std::collections::HashMap<String, String>>) -> ApiResult<Json<Vec<Zone>>> {
    let all = q.get("all").is_some_and(|v| v == "true" || v == "1");
    Ok(Json(crate::commands::zones::zones_in(&st.db, all).await?))
}

/// `?archived=true|false`; left out: every row, archived ones among them.
fn archived_query(q: &std::collections::HashMap<String, String>) -> Result<Option<bool>, ApiError> {
    q.get("archived")
        .map(|v| v.parse::<bool>().map_err(|_| ApiError(AppError::Invalid("`archived` takes true or false".into()))))
        .transpose()
}

async fn list_projects(
    State(st): State<ApiState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Json<Vec<Project>>> {
    let archived = archived_query(&q)?;
    // The command's own column list, so a column added to `Project` cannot
    // leave this route failing to decode rows — which it did, from the 0.14.5
    // check commands until study mode noticed.
    let rows = sqlx::query_as::<_, Project>(&format!(
        "SELECT {} FROM projects WHERE id != ?1 AND id != ?2 AND deleting_at IS NULL ORDER BY name",
        crate::commands::projects::PROJECT_COLS
    ))
    .bind(crate::knowledge::GLOBAL_KB_ID)
    .bind(crate::brain::BRAIN_ID)
    .fetch_all(&st.db)
    .await
    .map_err(AppError::from)?;
    let mut rows = rows;
    rows.retain(|p| archived.is_none_or(|a| p.archived_at.is_some() == a));
    Ok(Json(rows))
}

async fn list_tags(State(st): State<ApiState>) -> ApiResult<Json<Vec<Tag>>> {
    let rows = sqlx::query_as::<_, Tag>(
        "SELECT id, name, color, context_snippet, created_at, updated_at FROM tags ORDER BY name",
    )
    .fetch_all(&st.db)
    .await
    .map_err(AppError::from)?;
    Ok(Json(rows))
}

async fn list_chats(
    State(st): State<ApiState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Json<Vec<Chat>>> {
    let archived = archived_query(&q)?;
    let rows = sqlx::query_as::<_, Chat>(&crate::commands::chats::list_sql())
    .fetch_all(&st.db)
    .await
    .map_err(AppError::from)?;
    let mut rows = rows;
    crate::undelete::cut_loose(&st.db, &mut rows).await?;
    if let Some(a) = archived {
        let gone: std::collections::HashSet<String> = sqlx::query_scalar(&format!("{}SELECT id FROM gone", crate::archive::GONE))
            .fetch_all(&st.db)
            .await
            .map_err(AppError::from)?
            .into_iter()
            .collect();
        rows.retain(|c| gone.contains(&c.id) == a);
    }
    // A tab or device that unlocked a chat sees its title; the token never holds an unlock.
    crate::chat_lock::redact(&st.db, &mut rows, true).await?;
    Ok(Json(rows))
}

async fn get_messages(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Json<Vec<Message>>> {
    let last = q.get("last").and_then(|v| v.parse().ok());
    Ok(Json(crate::commands::chats::read_messages(&st.db, &chat_id, last).await.map_err(AppError::from)?))
}

async fn list_perspectives(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
) -> ApiResult<Json<Vec<ChatZone>>> {
    let rows = sqlx::query_as::<_, ChatZone>(
        "SELECT chat_id, zone_id FROM chat_zones WHERE chat_id = ?1 ORDER BY rowid",
    )
    .bind(&chat_id)
    .fetch_all(&st.db)
    .await
    .map_err(AppError::from)?;
    Ok(Json(rows))
}

// ─── Mutating endpoints ───────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateChatBody {
    #[serde(default)]
    zone_id: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    title: Option<String>,
}

/// The window's chat (project defaults, the knowledge default), titled when asked.
async fn create_chat(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<FromAgent>>,
    Json(body): Json<CreateChatBody>,
) -> ApiResult<Json<Chat>> {
    if let Some(axum::Extension(agent)) = &agent {
        credentials::chat_made(&st.db, agent, body.project_id.as_deref(), body.zone_id.as_deref()).await?;
    }
    let chat = crate::commands::chats::insert_titled_chat(&st.db, body.zone_id, body.project_id, body.title.as_deref()).await?;
    Ok(Json(chat))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ZoneBody {
    zone_id: String,
}

async fn set_chat_zone(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<FromAgent>>,
    Path(chat_id): Path<String>,
    Json(body): Json<ZoneBody>,
) -> ApiResult<StatusCode> {
    crate::commands::messages::require_chat(&st.db, &chat_id).await?;
    if agent.is_some() {
        credentials::chat_rezoned(&st.db, &chat_id, &body.zone_id).await?;
    }
    crate::commands::chats::set_zone(&st.db, &chat_id, Some(&body.zone_id)).await?;
    // Keep an open GUI in sync.
    let _ = st.app.emit("chat-zone-updated", json!({ "chatId": chat_id, "zoneId": body.zone_id }));
    Ok(StatusCode::NO_CONTENT)
}

async fn add_perspective(
    State(st): State<ApiState>,
    agent: Option<axum::Extension<FromAgent>>,
    Path(chat_id): Path<String>,
    Json(body): Json<ZoneBody>,
) -> ApiResult<StatusCode> {
    if agent.is_some() {
        credentials::chat_rezoned(&st.db, &chat_id, &body.zone_id).await?;
    }
    crate::commands::chats::add_perspective(&st.db, &chat_id, &body.zone_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_perspective(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
    Json(body): Json<ZoneBody>,
) -> ApiResult<StatusCode> {
    crate::commands::messages::require_chat(&st.db, &chat_id).await?;
    sqlx::query("DELETE FROM chat_zones WHERE chat_id = ?1 AND zone_id = ?2")
        .bind(&chat_id)
        .bind(&body.zone_id)
        .execute(&st.db)
        .await
        .map_err(AppError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn cancel(State(st): State<ApiState>, Path(chat_id): Path<String>) -> StatusCode {
    crate::commands::messages::cancel_chat(&st.app, &st.active_streams, &st.tool_approvals, &chat_id)
        .await;
    StatusCode::NO_CONTENT
}

// ─── Sending messages (SSE or blocking) ───────────────────────────────────────

#[derive(Deserialize)]
struct SendQuery {
    #[serde(default)]
    wait: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendBody {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    parts: Option<Vec<InputPart>>,
    /// When set, the message is sent on behalf of a zone (a subchat turn) rather
    /// than the user. On first use this marks the chat as a subchat owned by the
    /// zone (`initiated_by_zone_id`). Used by orchestration over the API.
    #[serde(default)]
    sender_zone_id: Option<String>,
    /// Answer this one turn as a different zone, without touching the chat's
    /// stored one (0.17.1). `"__simple__"` forces a Quick turn.
    ///
    /// The GUI has had this since zones did — the API silently discarded it and
    /// ran the chat's own zone instead, which meant a remote window's zone
    /// picker would appear to work and quietly do nothing. Found by building a
    /// client against this route rather than by reading it.
    #[serde(default)]
    override_zone_id: Option<String>,
    /// Model for this one turn, overriding the resolved zone's.
    #[serde(default)]
    override_model: Option<String>,
    /// A drawing board to attach: the model gets a hidden note about it and the
    /// chat shows a board card, no technical text.
    #[serde(default)]
    board: Option<BoardSend>,
    /// The sender's id for this send. A phone whose send was cut off after the computer already
    /// had it sends the same id again; a repeat within ten minutes is answered, not run twice.
    #[serde(default)]
    client_id: Option<String>,
    /// This run's shell sandbox switch, beating the zone's and the app's
    /// `shellSandbox` (docs/SANDBOX.md). Unset: the settings decide.
    #[serde(default)]
    sandbox: Option<bool>,
    /// Edit & resend: the message this one takes the place of. It and all after it go when this one is saved.
    #[serde(default)]
    replaces: Option<String>,
}

/// The sends (chat, `clientId`) not decided yet: neither saved nor refused.
fn sending() -> std::sync::MutexGuard<'static, std::collections::HashSet<(String, String)>> {
    static SENDING: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<(String, String)>>> = std::sync::LazyLock::new(Default::default);
    SENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Holds a client id until its message is taken or refused.
struct SendGuard((String, String));
impl Drop for SendGuard {
    fn drop(&mut self) {
        sending().remove(&self.0);
    }
}

/// The guard for a client id's send; None once its message is stored, and a conflict before that is decided.
async fn first_send(db: &SqlitePool, chat_id: &str, client_id: &str) -> Result<Option<SendGuard>, AppError> {
    let key = (chat_id.to_string(), client_id.to_string());
    if !sending().insert(key.clone()) {
        return Err(AppError::Conflict("this message is still being taken in: ask again in a moment".into()));
    }
    let guard = SendGuard(key); // held while looking, so one stored meanwhile is seen
    Ok((!sent_before(db, chat_id, client_id).await?).then_some(guard))
}

/// `{id, page?, items?}`: which board, which 1-based page, and the ids of the
/// items the sender is pointing at.
#[derive(Deserialize)]
struct BoardSend {
    id: String,
    #[serde(default)]
    page: Option<i64>,
    #[serde(default)]
    items: Option<Vec<String>>,
}

/// The model-only note for a board sent over the API (the window's twin is
/// `boardMarker` in attachmentParts.ts, whose reader also parses this one).
/// With the boards tools the note points at them; without, the board's text rides along.
fn board_marker(title: &str, id: &str, page: Option<i64>, pages: usize, items: &[String], tools: bool, dump: &str) -> String {
    let meta = json!({ "id": id, "title": title, "page": page, "pages": pages, "selection": !items.is_empty() });
    let mut where_ = if pages > 1 { format!("page {} of {pages}", page.unwrap_or(1)) } else { "the board".to_string() };
    if !items.is_empty() { where_ += &format!(", pointing at items {}", items.join(", ")); }
    let tail = if tools {
        format!("Use board_read with board_id {id} (or the board snapshot tool, if you have it) to read its exact items.")
    } else {
        format!("Its items as text:\n```\n{dump}\n```")
    };
    format!("[Attached board] {meta}\nThe user's drawing board \"{title}\" ({where_}) is attached. {tail}")
}

/// The hidden part for `board`: the chat's zone decides whether it points at the tools or carries the text.
async fn board_part(db: &SqlitePool, chat_id: &str, b: &BoardSend) -> Result<InputPart, ApiError> {
    let board = crate::commands::boards::get(db, &b.id).await?;
    let pages = crate::tools::boards::page_ids(&board.pages).len();
    if let Some(p) = b.page {
        if p < 1 || (p as usize) > pages.max(1) {
            return Err(ApiError(AppError::Invalid(format!("page {p} is not on this board, which has {}", pages.max(1)))));
        }
    }
    let zone_tools: Option<(String,)> = sqlx::query_as("SELECT z.tools_enabled FROM chats c JOIN zones z ON z.id = c.zone_id WHERE c.id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .map_err(AppError::from)?;
    let tools = zone_tools.is_some_and(|(t,)| serde_json::from_str::<Vec<String>>(&t).is_ok_and(|v| v.iter().any(|x| x == "boards")));
    let dump = if tools { String::new() } else { let names = crate::tools::boards::card_names(db, None, chat_id, &board).await; crate::tools::boards::read_named_for(chat_id, &board, &names) };
    Ok(InputPart::HiddenText { text: board_marker(&board.title, &board.id, b.page, pages, b.items.as_deref().unwrap_or(&[]), tools, &dump) })
}

/// The window's chip warns above this many estimated tokens (`LARGE_TEXT_TOKENS` in largeDrop.ts).
const LARGE_TEXT_TOKENS: usize = 100_000;

/// Text parts over ~100k tokens, by the chip's chars/4 estimate: reported back
/// with a `?wait=true` send, never refused.
fn large_parts(parts: &[InputPart]) -> Vec<Value> {
    parts
        .iter()
        .enumerate()
        .filter_map(|(index, p)| match p {
            InputPart::Text { text } | InputPart::HiddenText { text } => {
                let chars = text.chars().count();
                let est_tokens = chars.div_ceil(4);
                (est_tokens > LARGE_TEXT_TOKENS).then(|| json!({ "index": index, "chars": chars, "estTokens": est_tokens }))
            }
            _ => None,
        })
        .collect()
}

fn resolve_parts(body: SendBody, board: Option<InputPart>) -> Result<Vec<InputPart>, ApiError> {
    if let Some(mut parts) = body.parts.filter(|p| !p.is_empty()) {
        parts.extend(board);
        return Ok(parts);
    }
    if let Some(text) = body.text.filter(|t| !t.trim().is_empty()) {
        let mut parts = vec![InputPart::Text { text }];
        parts.extend(board);
        return Ok(parts);
    }
    // A board alone is a message: the picture of it, for the model to read.
    if let Some(b) = board {
        return Ok(vec![b]);
    }
    Err(ApiError(AppError::Invalid(
        "request must include 'text' or non-empty 'parts'".into(),
    )))
}

/// Is this event the one that says the message was taken: saved, or queued behind the running turn?
fn took_message(line: &str) -> bool {
    // Unescaped quotes can't be part of a message's own words.
    line.contains(r#""type":"user_message_saved""#) || line.contains(r#""type":"pending_queued""#)
}

/// Run a send, handing each event on with whether it is the one that says the message was taken. `guard` goes with the
/// run, not with the request: a caller that hangs up early must still find out by sending again.
async fn watched(
    run: impl std::future::Future<Output = Result<(), AppError>>,
    events: &mut tokio::sync::mpsc::UnboundedReceiver<String>,
    guard: Option<SendGuard>,
    mut on: impl FnMut(String, bool),
) -> Result<(), AppError> {
    let mut guard = Some(guard);
    let mut pass = |line: String| {
        let now = guard.is_some() && took_message(&line);
        if now {
            guard = None; // it is stored: the database knows a repeat
        }
        on(line, now);
    };
    tokio::pin!(run);
    let ran = loop {
        tokio::select! {
            Some(line) = events.recv() => pass(line),
            ran = &mut run => break ran,
        }
    };
    while let Ok(line) = events.try_recv() {
        pass(line);
    }
    ran
}

/// A streamed send: its events, and an `answer` once the message was taken or refused. Answering 200 before that told a
/// phone whose message was refused that it was sent, and it threw the words away.
async fn relay(
    run: impl std::future::Future<Output = Result<(), AppError>>,
    mut events: tokio::sync::mpsc::UnboundedReceiver<String>,
    out: tokio::sync::mpsc::UnboundedSender<String>,
    answer: tokio::sync::oneshot::Sender<Result<(), AppError>>,
    guard: Option<SendGuard>,
) {
    let mut answer = Some(answer);
    let ran = watched(run, &mut events, guard, |line, taken| {
        if taken {
            let _ = answer.take().unwrap().send(Ok(()));
        }
        let _ = out.send(line);
    })
    .await;
    if let Some(answer) = answer {
        let _ = answer.send(ran);
    }
    while let Some(line) = events.recv().await {
        let _ = out.send(line);
    }
}

async fn send_message(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
    Query(q): Query<SendQuery>,
    Json(body): Json<SendBody>,
) -> ApiResult<Response> {
    let mut guard = None;
    if let Some(id) = body.client_id.as_deref().filter(|i| !i.is_empty()) {
        guard = first_send(&st.db, &chat_id, id).await?;
        if guard.is_none() {
            if q.wait {
                return Ok(Json(json!({"duplicate": true})).into_response());
            }
            // Already stored: answer with nothing new to stream.
            let none = UnboundedReceiverStream::new(tokio::sync::mpsc::unbounded_channel::<String>().1)
                .map(|line| Ok::<Event, Infallible>(Event::default().data(line)));
            return Ok(Sse::new(none).into_response());
        }
    }
    let sender_zone_id = body.sender_zone_id.clone();
    let turn = TurnOverride {
        zone_id: body.override_zone_id.clone(),
        model: body.override_model.clone(),
        // A caller blocked on `?wait=true` is a script, not someone at the window.
        unattended: q.wait,
        sandbox: body.sandbox,
        replaces: body.replaces.clone(),
        client_id: body.client_id.clone().filter(|i| !i.is_empty()),
        // Sent for a zone: not the user's own message.
        not_yours: body.sender_zone_id.is_some(),
        ..TurnOverride::default()
    };
    let board = match &body.board {
        Some(b) => Some(board_part(&st.db, &chat_id, b).await?),
        None => None,
    };
    let parts = resolve_parts(body, board)?;
    let large = large_parts(&parts);
    let ctx = st.engine();

    // A message sent on behalf of a zone marks the chat as that zone's subchat
    // (on first use). The turn itself runs normally — the prompt is persisted as
    // a user-role message and attribution is read at the chat level.
    if let Some(zone_id) = sender_zone_id {
        let exists: Option<(String,)> = sqlx::query_as("SELECT id FROM zones WHERE id = ?1")
            .bind(&zone_id)
            .fetch_optional(&st.db)
            .await
            .map_err(AppError::from)?;
        if exists.is_none() {
            return Err(ApiError(AppError::NotFound(format!("zone {zone_id}"))));
        }
        sqlx::query(
            "UPDATE chats SET initiated_by_zone_id = ?1, updated_at = ?2
             WHERE id = ?3 AND initiated_by_zone_id IS NULL",
        )
        .bind(&zone_id)
        .bind(now_ts())
        .bind(&chat_id)
        .execute(&st.db)
        .await
        .map_err(AppError::from)?;
    }

    let (tx, mut events) = tokio::sync::mpsc::unbounded_channel::<String>();
    let sink = StreamSink::api(st.app.clone(), tx);
    if q.wait {
        // Blocking: run to completion, then return the turn's new primary messages.
        let before = before(&st.db, &chat_id).await?;
        // Spawned and then awaited, not run in place: a caller that hangs up
        // (a client timeout) would otherwise drop the turn halfway through,
        // leaving a tool approval waiting on a turn that no longer exists.
        let id = chat_id.clone();
        tokio::spawn(crate::chat_lock::carry(async move {
            watched(Box::pin(run_send_entry(&ctx, &sink, &id, parts, turn)), &mut events, guard, |_, _| {}).await
        }))
        .await
        .map_err(|e| AppError::Other(format!("the answer stopped unexpectedly: {e}")))??;
        let extra = (!large.is_empty()).then(|| json!(large));
        return waited(&st, &chat_id, before, extra).await;
    }

    // Streaming: feed the same event envelopes the GUI gets over SSE.
    let (out, rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let (answer, accepted) = tokio::sync::oneshot::channel();
    // Carried into the task: the turn runs as the device that sent it. Dropping `sink` when the run finishes ends the SSE.
    // Boxed (here and above): a turn is large, and each layer around it would keep a copy on the stack.
    let run = Box::pin(async move { run_send_entry(&ctx, &sink, &chat_id, parts, turn).await });
    tokio::spawn(crate::chat_lock::carry(relay(run, events, out, answer, guard)));
    accepted.await.map_err(|_| AppError::Other("the answer stopped unexpectedly".into()))??;

    let stream = UnboundedReceiverStream::new(rx)
        .map(|line| Ok::<Event, Infallible>(Event::default().data(line)));
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()).into_response())
}

/// `POST /api/chats/:id/research` (0.22.x): arm a research run and, unless
/// `send` is false, start the turn that does it with the question as the
/// message. Answers at once with the run; read its progress from
/// `GET /api/research/:id`.
async fn start_research(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
    agent: Option<axum::Extension<FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let question = body.get("question").and_then(Value::as_str).unwrap_or("").to_string();
    let n = |k: &str| body.get(k).and_then(Value::as_i64);
    let send = body.get("send").and_then(Value::as_bool).unwrap_or(true);
    agent_sends_no_turn(agent.is_some() && send)?;
    let live = st.active_streams.read().await.contains_key(&chat_id);
    let run = crate::research::start(&st.db, &chat_id, &question, n("searches"), n("fetches"), body.get("team").and_then(Value::as_bool), live).await?;
    crate::commands::research::announce(&st.app, &run);
    if send {
        let ctx = st.engine();
        let sink = StreamSink::tauri(st.app.clone());
        let parts = vec![InputPart::Text { text: question }];
        tokio::spawn(crate::chat_lock::carry(async move {
            if let Err(e) = run_send_entry(&ctx, &sink, &chat_id, parts, TurnOverride::default()).await {
                if let Some(run) = crate::research::fail(&ctx.db, &chat_id, &e.to_string()).await {
                    crate::commands::research::announce(sink.app(), &run);
                }
            }
        }));
    }
    Ok((StatusCode::CREATED, Json(run)).into_response())
}

/// `POST /api/chats/:id/compete` (0.23.3): arm a compete run and, unless
/// `send` is false, start the lead's turn with the task as the message.
async fn start_compete(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
    agent: Option<axum::Extension<FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let task = body.get("task").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let send = body.get("send").and_then(Value::as_bool).unwrap_or(true);
    if send && task.is_empty() {
        return Err(AppError::Invalid("give the `task`, or send: false and send it yourself".into()).into());
    }
    agent_sends_no_turn(agent.is_some() && send)?;
    let run = crate::compete::run::arm(&st.db, &chat_id, &task).await?;
    crate::compete::run::announce(&st.app, &run);
    if send {
        let ctx = st.engine();
        let sink = StreamSink::tauri(st.app.clone());
        let parts = vec![InputPart::Text { text: task }];
        tokio::spawn(crate::chat_lock::carry(async move {
            if let Err(e) = run_send_entry(&ctx, &sink, &chat_id, parts, TurnOverride::default()).await {
                if let Some(run) = crate::compete::run::fail(&ctx.db, &chat_id, &e.to_string()).await {
                    crate::compete::run::announce(sink.app(), &run);
                }
            }
        }));
    }
    Ok((StatusCode::CREATED, Json(crate::compete::run::view(&run))).into_response())
}

/// For routes that start a turn unless `send` is false, which app_control's path rules can't see.
fn agent_sends_no_turn(sends: bool) -> ApiResult<()> {
    if sends {
        return Err(AppError::Invalid("nothing was started: running a turn from inside a turn is what the `subchat` tool is for. Pass send: false to set this up for the user to send".into()).into());
    }
    Ok(())
}

/// `POST /api/chats/:id/study-tools`: a study tool's turn, as the Study panel
/// sends it — the short ask shown, the grounding instructions hidden.
async fn run_study_tool(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
    agent: Option<axum::Extension<FromAgent>>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let kind = body.get("kind").and_then(Value::as_str).unwrap_or("");
    let Some((text, instructions)) =
        crate::study::study_tool_parts(kind, body.get("topic").and_then(Value::as_str))
    else {
        return Err(AppError::Invalid(format!("unknown study tool `{kind}`")).into());
    };
    let send = body.get("send").and_then(Value::as_bool).unwrap_or(true);
    agent_sends_no_turn(agent.is_some() && send)?;
    if send {
        send_with_hidden(&st, &chat_id, &text, &instructions);
    }
    Ok((StatusCode::CREATED, Json(json!({ "kind": kind, "text": text, "instructions": instructions }))).into_response())
}

/// Send `text` as the message with `instructions` as a hidden part, in the background.
fn send_with_hidden(st: &ApiState, chat_id: &str, text: &str, instructions: &str) {
    let ctx = st.engine();
    let sink = StreamSink::tauri(st.app.clone());
    let parts = vec![InputPart::Text { text: text.into() }, InputPart::HiddenText { text: instructions.into() }];
    let id = chat_id.to_string();
    tokio::spawn(crate::chat_lock::carry(async move {
        let _ = run_send_entry(&ctx, &sink, &id, parts, TurnOverride::default()).await;
    }));
}

/// `POST /api/chats/:id/study-teach`: teach the first topic a level check
/// found not known ({setId, send?}), as the Study panel's "Teach next" does.
async fn run_teach_next(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
    Json(body): Json<Value>,
) -> ApiResult<Response> {
    let set_id = body.get("setId").and_then(Value::as_str).unwrap_or("");
    let probe = crate::study::probe_state(&st.db, set_id).await?;
    let Some(step) = probe.teach else {
        return Err(AppError::Invalid(if probe.done {
            "nothing to teach: the level check found every topic known".into()
        } else {
            "nothing to teach yet: every topic checked so far is known; finish the level check".into()
        })
        .into());
    };
    if body.get("send").and_then(Value::as_bool).unwrap_or(true) {
        send_with_hidden(&st, &chat_id, &step.text, &step.instructions);
    }
    Ok((StatusCode::CREATED, Json(step)).into_response())
}

/// Where a chat stands before a `?wait=true` turn, for telling that turn's messages from the ones there already.
struct Before {
    start: i64,
    /// Primary messages dated later than now, by a device whose clock runs ahead.
    ahead: Vec<String>,
}

async fn before(db: &sqlx::SqlitePool, chat_id: &str) -> crate::error::AppResult<Before> {
    let start = now_ts();
    let ahead = sqlx::query_scalar("SELECT id FROM messages WHERE chat_id = ?1 AND zone_id IS NULL AND created_at >= ?2").bind(chat_id).bind(start).fetch_all(db).await?;
    Ok(Before { start, ahead })
}

async fn said_since(db: &sqlx::SqlitePool, chat_id: &str, before: &Before) -> crate::error::AppResult<Vec<Message>> {
    let mut rows = sqlx::query_as::<_, Message>(&format!(
        "SELECT {MSG_COLS} FROM messages
         WHERE chat_id = ?1 AND zone_id IS NULL AND created_at >= ?2
         ORDER BY created_at ASC"
    ))
    .bind(chat_id)
    .bind(before.start)
    .fetch_all(db)
    .await?;
    rows.retain(|m| !before.ahead.contains(&m.id));
    Ok(rows)
}

/// What a `?wait=true` turn answers: the chat's new primary messages, and
/// `largeParts` when given. A turn that failed is reported as a stream event,
/// not returned, so it is read back from the event log: 502 when the provider
/// failed, 500 otherwise, with the error and the messages saved before it.
/// Without this the caller got a 200 with only its own message (sweep 15).
async fn waited(st: &ApiState, chat_id: &str, before: Before, large: Option<Value>) -> ApiResult<Response> {
    let rows = said_since(&st.db, chat_id, &before).await?;
    let mut body = json!({ "messages": rows });
    if let Some(large) = large {
        body["largeParts"] = large;
    }
    let Some(error) = crate::events::turn_error_since(&st.db, chat_id, before.start).await? else {
        return Ok(Json(body).into_response());
    };
    let upstream = error.starts_with("provider error") || error.starts_with("http error");
    body["error"] = json!(error);
    let code = if upstream { StatusCode::BAD_GATEWAY } else { StatusCode::INTERNAL_SERVER_ERROR };
    Ok((code, Json(body)).into_response())
}

async fn regenerate(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
    Query(q): Query<SendQuery>,
) -> ApiResult<Response> {
    let ctx = st.engine();

    if q.wait {
        let before = before(&st.db, &chat_id).await?;
        let sink = StreamSink::tauri(st.app.clone());
        // Spawned for the same reason as a send's `wait`.
        let id = chat_id.clone();
        tokio::spawn(crate::chat_lock::carry(async move {
            run_regenerate_entry(&ctx, &sink, &id).await
        }))
        .await
        .map_err(|e| AppError::Other(format!("the answer stopped unexpectedly: {e}")))??;
        return waited(&st, &chat_id, before, None).await;
    }

    // Refused here with words; the stream below would only end at once.
    if st.active_streams.read().await.contains_key(&chat_id) {
        return Err(AppError::Conflict(crate::commands::messages::BUSY.into()).into());
    }
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let sink = StreamSink::api(st.app.clone(), tx);
    tokio::spawn(crate::chat_lock::carry(async move {
        let _ = run_regenerate_entry(&ctx, &sink, &chat_id).await;
    }));

    let stream = UnboundedReceiverStream::new(rx)
        .map(|line| Ok::<Event, Infallible>(Event::default().data(line)));
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()).into_response())
}

/// `POST /api/chats/:id/resume` (0.22.0): the same two shapes as regenerate.
async fn resume(
    State(st): State<ApiState>,
    Path(chat_id): Path<String>,
    Query(q): Query<SendQuery>,
) -> ApiResult<Response> {
    let ctx = st.engine();
    // Refused before the stream opens, so a caller hears why rather than
    // reading an empty event stream.
    crate::commands::messages::resume::resumable(&st.db, &chat_id).await?;

    if q.wait {
        let before = before(&st.db, &chat_id).await?;
        let sink = StreamSink::tauri(st.app.clone());
        // Spawned for the same reason as a send's `wait`.
        let id = chat_id.clone();
        tokio::spawn(crate::chat_lock::carry(async move {
            crate::commands::messages::resume::run_resume_entry(&ctx, &sink, &id).await
        }))
        .await
        .map_err(|e| AppError::Other(format!("the answer stopped unexpectedly: {e}")))??;
        return waited(&st, &chat_id, before, None).await;
    }

    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let sink = StreamSink::api(st.app.clone(), tx);
    tokio::spawn(crate::chat_lock::carry(async move {
        let _ = crate::commands::messages::resume::run_resume_entry(&ctx, &sink, &chat_id).await;
    }));

    let stream = UnboundedReceiverStream::new(rx)
        .map(|line| Ok::<Event, Infallible>(Event::default().data(line)));
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()).into_response())
}

#[cfg(test)]
mod tests {
    async fn a_chat() -> sqlx::SqlitePool {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'T', 1, 1), ('other', 'O', 1, 1)").execute(&db).await.unwrap();
        db
    }

    async fn stored(db: &sqlx::SqlitePool, id: &str) {
        sqlx::query("INSERT INTO sent_ids (chat_id, client_id, sent_at) VALUES ('c', ?1, 1)").bind(id).execute(db).await.unwrap();
    }

    /// The chat's last message has an ordinary time, or one an hour ahead (a device with a wrong clock wrote it).
    #[tokio::test]
    async fn a_waiting_caller_gets_this_turns_messages_whatever_the_time_of_the_last_one() {
        for ahead in [-1, 3_600_000] {
            let db = a_chat().await;
            let say = |id: &'static str, at: i64| sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'c', 'assistant', '[]', ?2)").bind(id).bind(at).execute(&db);
            say("old", crate::commands::now_ts() + ahead).await.unwrap();
            let before = super::before(&db, "c").await.unwrap();
            say("new", crate::commands::message_time(&db, "c", crate::commands::now_ts()).await.unwrap()).await.unwrap();
            let ids: Vec<String> = super::said_since(&db, "c", &before).await.unwrap().into_iter().map(|m| m.id).collect();
            assert_eq!(ids, ["new"], "{ahead}");
        }
    }

    /// A streamed send answered 200 before the message was saved: a phone whose message was refused threw the words away.
    #[tokio::test]
    async fn a_streamed_send_that_is_refused_is_not_answered_as_sent() {
        use super::{first_send, relay, took_message, AppError};
        let db = a_chat().await;
        let send = |id: &'static str, said: &'static [&'static str], ends: Result<(), AppError>| {
            let db = db.clone();
            async move {
                let guard = first_send(&db, "c", id).await.unwrap();
                assert!(guard.is_some());
                let (tx, events) = tokio::sync::mpsc::unbounded_channel();
                let (out, mut rx) = tokio::sync::mpsc::unbounded_channel();
                let (answer, answered) = tokio::sync::oneshot::channel();
                let run = async move { said.iter().for_each(|l| tx.send(l.to_string()).unwrap()); drop(tx); ends };
                relay(run, events, out, answer, guard).await;
                let mut lines = 0;
                while rx.recv().await.is_some() { lines += 1 }
                (answered.await.unwrap(), lines, first_send(&db, "c", id).await.is_ok())
            }
        };
        let saved = r#"{"chat_id":"c","event":{"type":"user_message_saved"}}"#;
        assert!(took_message(saved) && !took_message(r#"{"type":"token","text":"\"type\":\"user_message_saved\""}"#));
        let (answer, _, decided) = send("r1", &[r#"{"event":{"type":"error"}}"#], Err(AppError::Invalid("no model".into()))).await;
        assert!(matches!(answer, Err(AppError::Invalid(_))) && decided, "refused, and a second try is let in");
        static OK: &[&str] = &[r#"{"event":{"type":"research"}}"#, r#"{"chat_id":"c","event":{"type":"user_message_saved"}}"#, r#"{"event":{"type":"error"}}"#];
        let (answer, lines, _) = send("r2", OK, Err(AppError::Other("later".into()))).await;
        assert!(answer.is_ok() && lines == 3, "saved: the answer that failed later is the stream's to tell");
    }

    #[tokio::test]
    async fn the_same_client_id_twice_stores_one_message() {
        use super::{first_send, AppError};
        let db = a_chat().await;
        let first = first_send(&db, "c", "id-1").await.unwrap();
        assert!(first.is_some());
        assert!(matches!(first_send(&db, "c", "id-1").await, Err(AppError::Conflict(_))), "not stored yet, so not answered as stored");
        stored(&db, "id-1").await;
        drop(first);
        assert!(first_send(&db, "c", "id-1").await.unwrap().is_none(), "a repeat is not run again");
        assert!(first_send(&db, "c", "id-2").await.unwrap().is_some() && first_send(&db, "other", "id-1").await.unwrap().is_some());
        // a send refused before it was stored gives its id back
        drop(first_send(&db, "c", "g1").await.unwrap());
        assert!(first_send(&db, "c", "g1").await.unwrap().is_some(), "the retry of a refused send runs");
    }

    /// `?wait=true`: a refused send kept its id, so the retry was answered as stored. A repeat of one saved is known while its
    /// turn still runs.
    #[tokio::test]
    async fn a_waiting_send_holds_its_id_only_until_it_is_decided() {
        use super::{first_send, watched, AppError};
        let db = a_chat().await;
        for (id, said, decided) in [("w1", r#"{"event":{"type":"research"}}"#, false), ("w2", r#"{"event":{"type":"user_message_saved"}}"#, true)] {
            let (tx, mut events) = tokio::sync::mpsc::unbounded_channel();
            let guard = first_send(&db, "c", id).await.unwrap();
            let again = db.clone();
            let run = async move {
                tx.send(said.to_string()).unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                assert_eq!(first_send(&again, "c", id).await.is_ok(), decided, "{id}");
                Err(AppError::Invalid("no".into()))
            };
            assert!(watched(run, &mut events, guard, |_, _| {}).await.is_err());
            assert!(first_send(&db, "c", id).await.is_ok());
        }
    }
    #[test]
    fn a_board_note_points_at_the_tools_or_carries_the_text() {
        use super::board_marker;
        let with = board_marker("Plan", "b1", Some(2), 3, &["n1".into()], true, "");
        assert!(with.starts_with("[Attached board] {"), "the window's reader finds the card on this line");
        assert!(with.contains("board_read with board_id b1") && !with.contains("```"));
        assert!(with.contains("page 2 of 3") && with.contains("pointing at items n1"));
        let without = board_marker("Plan", "b1", None, 1, &[], false, "#1 note");
        assert!(without.contains("```\n#1 note\n```") && !without.contains("board_read"));
    }

    #[test]
    fn a_text_part_over_100k_estimated_tokens_is_reported() {
        use super::{large_parts, InputPart};
        let small = InputPart::Text { text: "x".repeat(400_000) };
        let big = InputPart::Text { text: "é".repeat(400_001) };
        let out = large_parts(&[small, big]);
        assert_eq!(out.len(), 1, "exactly 100k is not over");
        assert_eq!(out[0]["index"], 1);
        assert_eq!(out[0]["chars"], 400_001, "characters, not bytes");
        assert_eq!(out[0]["estTokens"], 100_001);
    }
    use super::{chat_lock_mw, lock_checked_chat, lock_checked_row};

    /// axum's own refusals read like the API's: `{"error": …}`; a bare POST is `{}`.
    #[tokio::test]
    async fn framework_errors_are_json_and_a_bare_post_is_empty_json() {
        use axum::{http::Request, routing::post};
        use tower::ServiceExt;
        let app = || {
            Router::new()
                .route("/api/x", post(|axum::Json(b): axum::Json<serde_json::Value>| async move { axum::Json(b) }))
                .layer(middleware::from_fn(super::json_errors_mw))
        };
        let call = |m: &str, body: &str| Request::builder().method(m).uri("/api/x").header("content-type", "application/json").header("content-length", body.len()).body(Body::from(body.to_string())).unwrap();
        let read = |r: axum::response::Response| async move { (r.status(), axum::body::to_bytes(r.into_body(), 4096).await.unwrap()) };
        let (st, b) = read(app().oneshot(call("POST", "")).await.unwrap()).await;
        assert_eq!((st.as_u16(), &b[..]), (200, &b"{}"[..]));
        let (st, b) = read(app().oneshot(call("POST", "nope")).await.unwrap()).await;
        assert_eq!(st.as_u16(), 400);
        assert!(serde_json::from_slice::<serde_json::Value>(&b).unwrap()["error"].as_str().unwrap().contains("JSON"));
        // app_control's in-process call carries a body and no Content-Length.
        let bare_headers = Request::post("/api/x").header("content-type", "application/json").body(Body::from(r#"{"a":1}"#)).unwrap();
        let (st, b) = read(app().oneshot(bare_headers).await.unwrap()).await;
        assert_eq!((st.as_u16(), &b[..]), (200, &br#"{"a":1}"#[..]));
        let (st, b) = read(app().oneshot(call("GET", "")).await.unwrap()).await;
        assert_eq!((st.as_u16(), &b[..]), (405, &br#"{"error":"method not allowed"}"#[..]));
    }

    /// An id that matches no row is a 404, not a 500.
    #[test]
    fn a_missing_row_is_not_found() {
        use axum::response::IntoResponse;
        let res = super::ApiError(crate::error::AppError::Db(sqlx::Error::RowNotFound)).into_response();
        assert_eq!(res.status(), axum::http::StatusCode::NOT_FOUND);
    }
    #[tokio::test]
    async fn an_id_that_names_nothing_is_not_found() {
        use axum::response::IntoResponse;
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON").execute(&db).await.unwrap();
        sqlx::query("CREATE TABLE p (id TEXT PRIMARY KEY)").execute(&db).await.unwrap();
        sqlx::query("CREATE TABLE c (id TEXT, p TEXT REFERENCES p(id))").execute(&db).await.unwrap();
        let e = sqlx::query("INSERT INTO c VALUES ('x', 'nope')").execute(&db).await.unwrap_err();
        let res = super::ApiError(crate::error::AppError::Db(e)).into_response();
        assert_eq!(res.status(), axum::http::StatusCode::NOT_FOUND);
    }
    #[test]
    fn nothing_there_to_carry_it_out_is_a_409() {
        use axum::response::IntoResponse;
        let res = super::ApiError(crate::error::AppError::Conflict("no window".into())).into_response();
        assert_eq!(res.status(), axum::http::StatusCode::CONFLICT);
    }
    use axum::{body::Body, http::Request, middleware, routing::get, Router};
    use tower::ServiceExt;

    /// The layer itself, in front of a stand-in route: a locked chat's
    /// messages answer 423 whoever asks, an unlocked chat's are served, and
    /// opening the lock in the window does not open it to the API.
    #[tokio::test]
    async fn the_api_refuses_a_locked_chat_even_while_it_is_open_in_the_window() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, kind) in [("open", None), ("shut", Some("app"))] {
            sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES (?1, ?1, ?2, 0, 0)")
                .bind(id)
                .bind(kind)
                .execute(&db)
                .await
                .unwrap();
        }
        let app = Router::new()
            .route("/api/chats/:id/messages", get(|| async { "transcript" }))
            .route_layer(middleware::from_fn_with_state(db.clone(), chat_lock_mw));
        let status = |path: &'static str| {
            let app = app.clone();
            async move {
                app.oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap().status().as_u16()
            }
        };
        assert_eq!(status("/api/chats/open/messages").await, 200);
        assert_eq!(status("/api/chats/shut/messages").await, 423);
        crate::chat_lock::tests_support::open_session("shut");
        assert_eq!(status("/api/chats/shut/messages").await, 423);
    }

    /// The gate decisions for a device's unlock (0.21): through for the chat it
    /// unlocked and that chat's sub-chats, 423 for everyone else and for every
    /// other locked chat — whatever credential they hold.
    #[tokio::test]
    async fn a_device_unlock_lets_that_device_and_only_it_through() {
        use crate::remote::{devices::PairedDevice, DeviceAuth};
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, parent, kind) in [
            ("dl", None, Some("app")),
            ("dl-sub", Some("dl"), None),
            ("dl-own", Some("dl"), Some("chat")),
            ("other", None, Some("app")),
        ] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, lock_kind, created_at, updated_at) VALUES (?1, ?1, ?2, ?3, 0, 0)")
                .bind(id)
                .bind(parent)
                .bind(kind)
                .execute(&db)
                .await
                .unwrap();
        }
        let app = Router::new()
            .route("/api/chats/:id/messages", get(|| async { "transcript" }))
            .route("/api/chats/:id/unlock", axum::routing::post(|| async { "unlock" }))
            .route_layer(middleware::from_fn_with_state(db.clone(), chat_lock_mw));
        let device = |id: &str| {
            DeviceAuth::Device(Box::new(PairedDevice {
                id: id.into(),
                name: id.into(),
                platform: "android".into(),
                created_at: 0,
                last_seen_at: None,
                last_seen_ip: None,
                revoked_at: None,
            }))
        };
        let status = |auth: Option<DeviceAuth>, path: &'static str| {
            let app = app.clone();
            async move {
                let mut req = Request::get(path).body(Body::empty()).unwrap();
                if let Some(a) = auth {
                    req.extensions_mut().insert(a);
                }
                app.oneshot(req).await.unwrap().status().as_u16()
            }
        };
        crate::chat_lock::tests_support::open_for(&crate::chat_lock::Holder::Device("gate-phone".into()), "dl");

        assert_eq!(status(Some(device("gate-phone")), "/api/chats/dl/messages").await, 200);
        assert_eq!(status(Some(device("gate-phone")), "/api/chats/dl-sub/messages").await, 200, "a sub-chat under the lock");
        assert_eq!(status(Some(device("gate-phone")), "/api/chats/dl-own/messages").await, 423, "its own lock");
        assert_eq!(status(Some(device("gate-phone")), "/api/chats/other/messages").await, 423, "another lock");
        assert_eq!(status(Some(device("gate-tablet")), "/api/chats/dl/messages").await, 423, "another device");
        assert_eq!(status(Some(DeviceAuth::Static), "/api/chats/dl/messages").await, 423, "the API token / app_control");
        assert_eq!(status(Some(DeviceAuth::LocalBrowser("tab".into())), "/api/chats/dl/messages").await, 423, "a browser tab");
        assert_eq!(status(None, "/api/chats/dl/messages").await, 423);
        // The handler reads the id decoded, so the gate must too.
        assert_eq!(status(Some(DeviceAuth::Static), "/api/chats/%64l/messages").await, 423, "the same chat, spelled another way");
        assert_eq!(status(Some(device("gate-tablet")), "/api/chats/o%74her/messages").await, 423);
        assert_eq!(status(Some(device("gate-phone")), "/api/chats/%64l/messages").await, 200, "still open to who opened it");
        // The unlock route itself is reachable while locked, or nothing could unlock.
        assert_eq!(status(Some(device("gate-tablet")), "/api/chats/other/unlock").await, 405, "past the gate (GET on a POST route)");
    }

    #[test]
    fn windows_hear_of_writes_that_worked_and_not_of_a_folder_watch() {
        use super::is_news;
        use axum::http::{Method, StatusCode};
        assert!(is_news(&Method::POST, "/api/zones", StatusCode::CREATED) && is_news(&Method::PUT, "/api/fs/file", StatusCode::OK));
        assert!(!is_news(&Method::GET, "/api/zones", StatusCode::OK) && !is_news(&Method::POST, "/api/zones", StatusCode::BAD_REQUEST));
        assert!(!is_news(&Method::POST, "/api/fs/watch", StatusCode::OK), "asked again every 30 s by each Files panel");
    }

    /// And so is what a chat owns, reached by its own id, whatever the route does with it.
    #[tokio::test]
    async fn a_row_of_a_locked_chat_is_behind_its_lock_too() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for sql in [
            "INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES ('row-shut', 't', 'chat', 0, 0), ('row-free', 't', NULL, 0, 0)",
            "INSERT INTO compete_runs (id, chat_id, status, created_at, updated_at) SELECT id || '-r', id, 'ranked', 0, 0 FROM chats",
            "INSERT INTO reviews (id, chat_id, turn_id, created_at, updated_at) SELECT id || '-r', id, id, 0, 0 FROM chats",
            "INSERT INTO browser_shots (id, chat_id, action, image, created_at) SELECT id || '-r', id, 'open', X'00', 0 FROM chats",
            "INSERT INTO staged_edits (id, chat_id, path, display_path, tool, existed, content, created_at) SELECT id || '-r', id, 'p', 'p', 'write', 0, '', 0 FROM chats",
            "INSERT INTO checkpoints (id, chat_id, turn_id, created_at) SELECT id || '-r', id, id, 0 FROM chats",
        ] {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        // Every route the app has under these ids, answered by nothing but the gate.
        let source = include_str!("mod.rs");
        let paths: Vec<&str> = source
            .split('"')
            .filter(|p| p.contains("/:id") && lock_checked_row(p).is_some())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        assert!(paths.len() >= 8, "{paths:?}");
        let app = paths
            .iter()
            .fold(Router::new(), |r, p| r.route(p, axum::routing::any(|| async { "row" })))
            .route_layer(middleware::from_fn_with_state(db.clone(), chat_lock_mw));
        let status = |path: String| {
            let app = app.clone();
            async move { app.oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap().status().as_u16() }
        };
        for p in &paths {
            let at = |id: &str| p.replace(":id", id).replace(":k", "1");
            assert_eq!(status(at("row-shut-r")).await, 423, "{p}");
            assert_eq!(status(at("row-%73hut-r")).await, 423, "{p}, spelled another way");
            assert_eq!(status(at("row-free-r")).await, 200, "{p}");
            assert_eq!(status(at("none")).await, 200, "{p}: the route says it isn't there");
        }
    }

    /// Every route inside a chat is behind its lock — messages, events, export
    /// material, sends — except locking, unlocking and deleting the chat.
    #[test]
    fn every_route_inside_a_chat_is_lock_checked() {
        for p in [
            "/api/chats/c1/messages",
            "/api/chats/c1/events",
            "/api/chats/c1/subchats",
            "/api/chats/c1/plans/pending",
            "/api/chats/c1/generate-title",
            "/api/chats/c1/some-route-added-later",
        ] {
            assert_eq!(lock_checked_chat(p).as_deref(), Some("c1"), "{p}");
        }
        for p in ["/api/chats/c1/lock", "/api/chats/c1/unlock", "/api/chats/c1", "/api/chats", "/api/search", "/api/chats/"] {
            assert_eq!(lock_checked_chat(p), None, "{p}");
        }
    }
}

#[cfg(test)]
mod open_route_tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn an_answer_that_has_not_changed_is_not_sent_again_and_a_big_one_is_compressed() {
        let big = json!({ "words": "the same words over and over ".repeat(200) });
        let refused = || async { (StatusCode::LOCKED, Json(json!({ "error": "locked" }))) };
        let events = || async { ([("content-type", "text/event-stream")], "data: ".to_string() + &"a".repeat(500)) };
        let app = Router::new()
            .route("/list", get(move || { let b = big.clone(); async move { Json(b) } }))
            .route("/locked", get(refused))
            .route("/events", get(events))
            .fallback((|| async { (0..20_000).map(|n| format!("f{};", n * 7919 % 9973)).collect::<String>() }).layer(squeezed_well()))
            .route("/quick", get(|| async { (0..20_000).map(|n| format!("f{};", n * 7919 % 9973)).collect::<String>() }))
            .layer(middleware::from_fn(same_as_before))
            .layer(squeezed());
        let ask = |path: &str, head: &[(&str, &str)]| {
            let req = head.iter().fold(Request::get(path), |r, (k, v)| r.header(*k, *v)).body(Body::empty()).unwrap();
            app.clone().oneshot(req)
        };
        let plain = ask("/list", &[]).await.unwrap();
        let tag = plain.headers()["etag"].to_str().unwrap().to_string();
        assert_eq!(plain.headers()["cache-control"], "no-store", "a chat is not left on the phone's disk");
        let whole = axum::body::to_bytes(plain.into_body(), usize::MAX).await.unwrap();
        let small = ask("/list", &[("accept-encoding", "gzip")]).await.unwrap();
        assert_eq!((small.headers()["content-encoding"].as_bytes(), small.headers()["etag"].to_str().unwrap()), (&b"gzip"[..], &tag[..]));
        assert!(axum::body::to_bytes(small.into_body(), usize::MAX).await.unwrap().len() * 5 < whole.len());
        let same = ask("/list", &[("if-none-match", &tag), ("accept-encoding", "gzip")]).await.unwrap();
        assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
        assert!(axum::body::to_bytes(same.into_body(), usize::MAX).await.unwrap().is_empty());
        assert_eq!(ask("/list", &[("if-none-match", "\"old\"")]).await.unwrap().status(), StatusCode::OK);
        assert_eq!(ask("/locked", &[("if-none-match", &tag)]).await.unwrap().status(), StatusCode::LOCKED);
        let sent = |path: &'static str| { let got = ask(path, &[("accept-encoding", "gzip")]); async { axum::body::to_bytes(got.await.unwrap().into_body(), usize::MAX).await.unwrap() } };
        let (file, quick) = (sent("/assets/main.js").await, sent("/quick").await);
        assert!(file.starts_with(&[0x1f, 0x8b]) && file.len() < quick.len(), "the app's files are made smaller still: {} and {}", file.len(), quick.len());
        assert!(!ask("/events", &[("accept-encoding", "gzip")]).await.unwrap().headers().contains_key("content-encoding"), "an event waits for no block to fill");
    }

    #[tokio::test]
    async fn a_change_sent_again_with_its_key_is_made_once() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let make = || async {
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            (StatusCode::CREATED, Json(json!({ "id": MADE.fetch_add(1, SeqCst) })))
        };
        let app = Router::new().route("/make", post(make)).layer(middleware::from_fn(once));
        let ask = |who: &'static str, key: Option<&'static str>| {
            let app = app.clone();
            async move {
                let req = Request::post("/make").header("authorization", who);
                let req = key.iter().fold(req, |r, k| r.header(ONCE_KEY, *k)).body(Body::empty()).unwrap();
                let res = app.oneshot(req).await.unwrap();
                (res.status(), axum::body::to_bytes(res.into_body(), 1000).await.unwrap())
            }
        };
        let (a, b) = tokio::join!(ask("phone", Some("k1")), ask("phone", Some("k1")));
        assert_eq!((&a, MADE.load(SeqCst)), (&b, 1), "sent again while the first still runs");
        assert_eq!(ask("phone", Some("k1")).await, a, "and after it");
        assert_ne!(ask("phone", Some("k2")).await, a);
        assert_ne!(ask("another", Some("k1")).await, a, "nobody else's answer");
        ask("phone", None).await;
        ask("phone", None).await;
        assert_eq!(MADE.load(SeqCst), 5, "without a key, as before");
        // Given up on part-way: the next one with the key does it.
        assert!(tokio::time::timeout(std::time::Duration::from_millis(5), ask("phone", Some("k3"))).await.is_err());
        assert_eq!(ask("phone", Some("k3")).await.0, StatusCode::CREATED);
    }

    /// Asks over a socket as a page does. `sends` of the body goes out; `waits`: hang up after that long, else read the answer.
    async fn over_a_socket(port: u16, key: &str, body: &str, sends: usize, waits: Option<u64>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut to = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let head = format!("POST /make HTTP/1.1\r\nhost: x\r\nconnection: close\r\ncontent-type: application/json\r\n{ONCE_KEY}: {key}\r\ncontent-length: {}\r\n\r\n", body.len());
        to.write_all(&[head.as_bytes(), &body.as_bytes()[..sends]].concat()).await.unwrap();
        if let Some(ms) = waits {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
            return String::new();
        }
        let mut said = String::new();
        to.read_to_string(&mut said).await.unwrap();
        said
    }

    /// The link that dropped is the reason it is sent again: what the first had begun isn't stopped half-way and begun anew, and
    /// what never arrived whole isn't answered with that.
    #[tokio::test]
    async fn a_change_cut_off_on_the_way_is_made_once_and_whole() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let make = |Json(b): Json<Value>| async move {
            let n = MADE.fetch_add(1, SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            Json(json!({ "id": n, "of": b }))
        };
        let app = Router::new().route("/make", post(make)).layer(middleware::from_fn(once));
        let server = serve(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(), app, true);
        let body = r#"{"words":"a picture, or a long message"}"#;
        over_a_socket(server.port, "half", body, 10, Some(50)).await;
        let said = over_a_socket(server.port, "half", body, body.len(), None).await;
        assert!(said.starts_with("HTTP/1.1 200"), "the half that arrived is not the answer to the whole: {said}");
        assert_eq!(MADE.load(SeqCst), 1);
        over_a_socket(server.port, "begun", body, body.len(), Some(100)).await;
        let said = over_a_socket(server.port, "begun", body, body.len(), None).await;
        assert!(said.contains(r#""id":1"#), "{said}");
        assert_eq!(MADE.load(SeqCst), 2, "made once");
    }

    /// However many come and however large: the oldest answers go, never the word that it was done, nor what is being done now.
    #[tokio::test]
    async fn the_answers_kept_have_a_limit() {
        use axum::{body::Bytes, http::HeaderMap};
        let answered = |k: u8, n: usize| ([k; 32], std::sync::Arc::new(tokio::sync::Mutex::new(Some((StatusCode::OK, HeaderMap::new(), Bytes::from(vec![k; n]))))));
        let mut all: super::Kept = vec![([0; 32], Default::default()), answered(1, 600), answered(2, 10), answered(3, 600)];
        let working = all[0].1.clone().lock_owned().await;
        super::keep_within(&mut all, 4, 1000);
        let said: Vec<_> = all[1..].iter().map(|(_, a)| a.try_lock().unwrap().as_ref().map(|(s, _, b)| (*s, b.len() < 100)).unwrap()).collect();
        assert_eq!(said, [(StatusCode::CONFLICT, true), (StatusCode::OK, true), (StatusCode::OK, false)]);
        super::keep_within(&mut all, 2, 1000);
        assert_eq!(all.iter().map(|(k, _)| k[0]).collect::<Vec<_>>(), [0, 3]);
        drop(working);
    }

    #[tokio::test]
    async fn a_change_with_a_big_answer_or_a_streamed_one_is_made_once_too() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let copy = || async { Json(json!({ "id": MADE.fetch_add(1, SeqCst), "items": "x".repeat(300_000) })) };
        let turn = || async {
            MADE.fetch_add(1, SeqCst);
            Sse::new(futures_util::stream::iter([Ok::<_, Infallible>(Event::default().data("word"))]))
        };
        let app = Router::new().route("/copy", post(copy)).route("/turn", post(turn)).layer(middleware::from_fn(once));
        for path in ["/copy", "/turn"] {
            let ask = || app.clone().oneshot(Request::post(path).header(ONCE_KEY, "k").body(Body::empty()).unwrap());
            let (a, b) = (ask().await.unwrap(), ask().await.unwrap());
            assert_eq!((a.status(), &a.headers()["content-type"]), (b.status(), &b.headers()["content-type"]));
        }
        assert_eq!(MADE.load(SeqCst), 2, "one copy, one turn");
    }

    /// Fifteen minutes for a small answer, two for a large one or one with nothing in it; after that the same key makes another.
    #[tokio::test]
    async fn an_answer_is_kept_for_as_long_as_someone_may_press_again() {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let make = |n: usize| move || async move { MADE.fetch_add(1, SeqCst); "x".repeat(n) };
        let app = Router::new()
            .route("/small", post(make(16 * 1024)))
            .route("/large", post(make(16 * 1024 + 1)))
            .route("/empty", post(make(0)))
            .layer(middleware::from_fn(once));
        let begun = tokio::time::Instant::now();
        let made = |after: u32| {
            let app = app.clone();
            async move {
                tokio::time::sleep_until(begun + SECOND * after).await;
                let mut new = vec![];
                for path in ["/small", "/large", "/empty"] {
                    let had = MADE.load(SeqCst);
                    app.clone().oneshot(Request::post(path).header(ONCE_KEY, "held").body(Body::empty()).unwrap()).await.unwrap();
                    if MADE.load(SeqCst) > had { new.push(path); }
                }
                new
            }
        };
        assert_eq!(made(0).await, ["/small", "/large", "/empty"]);
        assert!(made(1).await.is_empty(), "all three are kept at first");
        assert_eq!(made(5 * 60).await, ["/large", "/empty"], "past two minutes");
        assert_eq!(made(17 * 60).await, ["/small", "/large", "/empty"], "past fifteen");
    }

    #[tokio::test]
    async fn a_large_answer_is_marked_while_others_are_served() {
        let big = json!("x".repeat(8 << 20));
        let app = Router::new().route("/big", get(move || async move { Json(big) })).layer(middleware::from_fn(same_as_before));
        // One thread for everything here: what is worked out on it holds up the other.
        let served = std::sync::atomic::AtomicUsize::new(0);
        let answer = tokio::select! {
            biased;
            r = app.oneshot(Request::get("/big").body(Body::empty()).unwrap()) => r.unwrap(),
            _ = async { loop { served.fetch_add(1, std::sync::atomic::Ordering::SeqCst); tokio::task::yield_now().await; } } => unreachable!(),
        };
        assert!(answer.headers().contains_key("etag"));
        assert!(served.into_inner() > 0, "nothing else ran until it was done");
    }

    /// Pairing and a guest's join and message stand behind `once`, like every change of the app's own. Read from
    /// the source: the router itself needs a running app.
    #[test]
    fn what_makes_a_device_a_guest_or_a_message_is_made_once() {
        let source = include_str!("mod.rs").split("mod open_route_tests").next().unwrap();
        for (route, times) in [("made_once(post(h::pair))", 1), ("made_once(post(crate::remote::share::say))", 1), ("made_once(post(crate::remote::share::join_route)", 2)] {
            assert_eq!(source.matches(route).count(), times, "{route}");
        }
    }

    /// What a guest reads over the public address carries the headers it does over the network. Read from the source: the router
    /// itself needs a running app.
    #[test]
    fn the_public_router_marks_its_answers_as_the_network_one_does() {
        let source = include_str!("mod.rs");
        let public = source.split("fn build_public_router").nth(1).unwrap().split("\n}\n").next().unwrap();
        assert!(public.contains("from_fn(same_as_before)"));
    }

    /// Whoever holds an event stream open when the server stops (switched off, another port) hears no more on it.
    #[tokio::test]
    async fn a_stopped_server_ends_its_event_streams() {
        let words = || async { Sse::new(futures_util::stream::unfold((), |_| async {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            Some((Ok::<_, Infallible>(Event::default().data("word")), ()))
        })) };
        let server = serve(tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap(), Router::new().route("/api/events", get(words)), true);
        let mut heard = reqwest::get(format!("http://127.0.0.1:{}/api/events", server.port)).await.unwrap().bytes_stream();
        assert!(heard.next().await.is_some());
        server.stop();
        let ended = tokio::time::timeout(std::time::Duration::from_secs(2), async { while heard.next().await.is_some_and(|b| b.is_ok()) {} }).await;
        assert!(ended.is_ok(), "still talking two seconds after it was switched off");
    }

    /// A route without a token answers the phone app and the pages this address serves, not another website; a script
    /// (no Origin) as before.
    #[tokio::test]
    async fn the_open_routes_answer_our_own_pages_only() {
        let app = Router::new().route("/api/health", get(|| async { "ok" }).route_layer(middleware::from_fn(own_pages_only)));
        for (origin, status) in [
            (None, 200),
            (Some("http://tauri.localhost"), 200),
            (Some("tauri://localhost"), 200),
            (Some("http://192.168.1.5:8765"), 200),
            (Some("http://localhost:1421"), 200),
            (Some("http://127.0.0.1:1420"), 200),
            (Some("https://evil.example"), 403),
            (Some("http://192.168.1.5:80"), 403),
            (Some("http://localhost.evil.example"), 403),
            (Some("null"), 403),
        ] {
            let mut req = Request::get("/api/health").header("host", "192.168.1.5:8765");
            if let Some(o) = origin {
                req = req.header("origin", o);
            }
            assert_eq!(app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap().status().as_u16(), status, "{origin:?}");
        }
        for (site, status) in [("same-origin", 200), ("cross-site", 403), ("same-site", 403)] {
            let req = Request::get("/api/health").header("host", "127.0.0.1:8765").header("origin", "https://chats.example").header("sec-fetch-site", site);
            assert_eq!(app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap().status().as_u16(), status, "{site}");
        }
        assert_eq!(include_str!("mod.rs").matches(".route_layer(middleware::from_fn(own_pages_only))").count(), 7, "health, routes, pair, pair/request, guest/join, and twice in this test");
    }

    /// A dry run asks what a call would answer and must not make it: every route has `h::dry_run` or this in front of it.
    #[tokio::test]
    async fn a_dry_run_reaches_no_handler() {
        let app = Router::new().route("/api/pair/request", post(|| async { "made" })).layer(middleware::from_fn(never_on_a_dry_run));
        let ask = || Request::post("/api/pair/request").body(Body::empty()).unwrap();
        assert_eq!(app.clone().oneshot(ask()).await.unwrap().status(), 200);
        let mut dry = ask();
        dry.extensions_mut().insert(DryRun);
        assert_eq!(app.oneshot(dry).await.unwrap().status(), 304);
        let src = include_str!("mod.rs");
        let open = src.find(".layer(middleware::from_fn(never_on_a_dry_run))\n        .merge(protected)").expect("the open routes and the guests' stand behind it");
        assert!(src[..open].contains(".merge(guest)") && !src[open + 60..].split("fn never_on_a_dry_run").next().unwrap().contains(".route("), "none is added after it");
    }

    #[test]
    fn an_agent_starts_no_turn_by_a_route_whose_send_is_in_the_body() {
        assert!(agent_sends_no_turn(true).is_err() && agent_sends_no_turn(false).is_ok());
        assert_eq!(include_str!("mod.rs").matches("agent_sends_no_turn(agent.is_some() && send)?;").count(), 4, "research, compete, study tools, and this line");
    }
}
