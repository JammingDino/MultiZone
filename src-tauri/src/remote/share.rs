//! Live shared chats, phase 1 (docs/LIVE_SHARING.md, docs/designs/live-sharing.md).
//!
//! The host invites guests to one chat with a link holding an expiring code.
//! A guest opens it in a browser on the same network or tailnet, names
//! themselves, and gets a token that is good for that one chat and nothing
//! else. The isolation is structural rather than a check per route:
//!
//! - A guest token lives in `chat_guests`, which `auth_mw` never reads, so it
//!   is refused (401) by every route of the app. Guests have their own few
//!   routes under `/api/guest/`, and each of them is pinned to the guest's chat.
//! - While a chat is shared every turn in it, the host's too, is offered only
//!   the guest-safe tools ([`GUEST_SAFE`], narrowed by the `guestTools`
//!   setting), and the host's memories stay out of its prompt.
//! - The host pays; each guest's turns count against a daily cap.

use crate::api::{ApiError, ApiState};
use crate::commands::messages::{run_send_entry, InputPart, StreamSink, TurnOverride};
use crate::commands::{new_id, now_ts};
use crate::db::models::Message;
use crate::error::{AppError, AppResult};
use crate::llm::types::Tool;
use axum::{
    extract::{Query, State},
    http::{header, StatusCode},
    middleware::Next,
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    Extension, Json,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter};

/// The most a guest's turn may use. `guestTools` (app or zone) can only narrow
/// it. Search and charts; no files, shell, browser, MCP, memories, boards,
/// sub-agents or the app's own settings.
// shortcut: smart_fetch/extract_url are left out because they reach any address
// (a router's admin page on the host's network); add them once fetching refuses
// private addresses.
pub const GUEST_SAFE: &[&str] =
    &["smart_search", "web_search", "get_current_datetime", "render_chart", "plot_function", "draw_diagram"];

pub const CLI_REFUSAL: &str =
    "This chat is shared, and its zone runs a command-line agent that uses its own tools, which a guest must not reach. Pick a zone with an ordinary provider, or stop sharing.";

/// Default daily cap per guest, in dollars (`shareGuestDailyCapUsd`).
const DEFAULT_CAP_USD: f64 = 1.0;
/// How long an invite link works for joining, unless the host says otherwise.
const DEFAULT_HOURS: i64 = 24;
const MAX_TEXT: usize = 8000;
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

#[derive(Debug, Clone)]
pub struct GuestRef {
    pub id: String,
    pub name: String,
}

// ─── Guest-safe tools ────────────────────────────────────────────────────────

/// The tools a shared chat offers: the zone's `guestTools` if it has them,
/// else the app's, else every guest-safe tool; never anything outside
/// [`GUEST_SAFE`], whatever a setting lists.
pub fn guest_tool_set(app_settings: &Value, zone_tool_config: &str) -> HashSet<String> {
    let zone: Value = serde_json::from_str(zone_tool_config).unwrap_or(Value::Null);
    let listed = zone
        .get("guestTools")
        .and_then(Value::as_array)
        .or_else(|| app_settings.get("guestTools").and_then(Value::as_array));
    match listed {
        Some(names) => names
            .iter()
            .filter_map(Value::as_str)
            .filter(|n| GUEST_SAFE.contains(n))
            .map(str::to_string)
            .collect(),
        None => GUEST_SAFE.iter().map(|s| s.to_string()).collect(),
    }
}

pub async fn is_shared(db: &SqlitePool, chat_id: &str) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT 1 FROM chat_shares WHERE chat_id = ?1 AND ended_at IS NULL")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .is_some()
}

async fn app_guest_tools(db: &SqlitePool) -> Value {
    json!({ "guestTools": crate::limit_resume::app_setting(db, "guestTools").await })
}

pub async fn apply_guest_tools(db: &SqlitePool, chat_id: &str, zone_tool_config: &str, tools: &mut Vec<Tool>) {
    if !is_shared(db, chat_id).await {
        return;
    }
    let allowed = guest_tool_set(&app_guest_tools(db).await, zone_tool_config);
    tools.retain(|t| allowed.contains(t.function.name.as_str()));
}

/// A guest's message as the model reads it: their name in front of the text.
pub fn with_author(content_json: &str, name: &str) -> String {
    let Ok(mut parts) = serde_json::from_str::<Vec<Value>>(content_json) else {
        return content_json.to_string();
    };
    if let Some(text) = parts
        .iter_mut()
        .find(|p| p.get("type").and_then(Value::as_str) == Some("text"))
        .and_then(|p| p.get_mut("text"))
    {
        *text = json!(format!("[{name}, a guest in this shared chat]: {}", text.as_str().unwrap_or("")));
    }
    serde_json::to_string(&parts).unwrap_or_else(|_| content_json.to_string())
}

// ─── Shares and guests ───────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub id: String,
    pub chat_id: String,
    pub code: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub daily_cap_micros: i64,
    pub ended_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Guest {
    pub id: String,
    pub share_id: String,
    pub name: String,
    pub created_at: i64,
    pub last_seen_at: Option<i64>,
    pub removed_at: Option<i64>,
    pub spent_day: Option<String>,
    pub spent_micros: i64,
}

const SHARE_COLS: &str = "id, chat_id, code, created_at, expires_at, daily_cap_micros, ended_at";
const GUEST_COLS: &str = "id, share_id, name, created_at, last_seen_at, removed_at, spent_day, spent_micros";

fn new_code() -> String {
    let bytes = [uuid::Uuid::new_v4().into_bytes(), uuid::Uuid::new_v4().into_bytes()].concat();
    let raw: String = bytes.iter().take(12).map(|b| CODE_ALPHABET[*b as usize % CODE_ALPHABET.len()] as char).collect();
    format!("{}-{}-{}", &raw[0..4], &raw[4..8], &raw[8..12])
}

/// What a guest typed or the link carried, in the stored form.
fn normalize_code(code: &str) -> String {
    let raw: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    if raw.len() != 12 {
        return raw;
    }
    format!("{}-{}-{}", &raw[0..4], &raw[4..8], &raw[8..12])
}

fn today() -> String {
    crate::usage_history::local_day(now_ts())
}

/// What a guest has spent today, in micro-dollars.
pub fn spent_today(spent_day: Option<&str>, spent_micros: i64, today: &str) -> i64 {
    if spent_day == Some(today) { spent_micros } else { 0 }
}

pub fn over_cap(spent_micros: i64, cap_micros: i64) -> bool {
    spent_micros >= cap_micros
}

fn usd_to_micros(usd: f64) -> AppResult<i64> {
    if !usd.is_finite() || usd < 0.0 {
        return Err(AppError::Invalid("capUsd is dollars a day per guest, 0 or more".into()));
    }
    Ok((usd * 1e6).round() as i64)
}

async fn default_cap_micros(db: &SqlitePool) -> i64 {
    let usd = crate::limit_resume::app_setting(db, "shareGuestDailyCapUsd").await.as_f64().filter(|v| v.is_finite() && *v >= 0.0);
    (usd.unwrap_or(DEFAULT_CAP_USD) * 1e6).round() as i64
}

pub async fn active(db: &SqlitePool, chat_id: &str) -> AppResult<Option<Share>> {
    Ok(sqlx::query_as::<_, Share>(&format!(
        "SELECT {SHARE_COLS} FROM chat_shares WHERE chat_id = ?1 AND ended_at IS NULL ORDER BY created_at DESC LIMIT 1"
    ))
    .bind(chat_id)
    .fetch_optional(db)
    .await?)
}

/// Share a chat, or change the live share: `cap_usd` per guest per day,
/// `hours` the invite link works for. Refuses a locked chat — a guest would
/// read it without the password.
pub async fn start(db: &SqlitePool, chat_id: &str, cap_usd: Option<f64>, hours: Option<i64>) -> AppResult<Share> {
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM chats WHERE id = ?1").bind(chat_id).fetch_optional(db).await?;
    if exists.is_none() {
        return Err(AppError::NotFound(format!("chat {chat_id}")));
    }
    if crate::chat_lock::lock_root(db, chat_id).await?.is_some() {
        return Err(AppError::Invalid("a locked chat can't be shared: a guest would read it without the password".into()));
    }
    let cap = match cap_usd {
        Some(c) => Some(usd_to_micros(c)?),
        None => None,
    };
    let hours = hours.map(|h| h.clamp(1, 24 * 30));
    if active(db, chat_id).await?.is_some() {
        return update(db, chat_id, cap_usd, hours, false).await;
    }
    let now = now_ts();
    let id = new_id();
    sqlx::query(
        "INSERT INTO chat_shares (id, chat_id, code, created_at, expires_at, daily_cap_micros) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(new_code())
    .bind(now)
    .bind(now + hours.unwrap_or(DEFAULT_HOURS) * 3_600_000)
    .bind(match cap {
        Some(c) => c,
        None => default_cap_micros(db).await,
    })
    .execute(db)
    .await?;
    active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("share".into()))
}

/// Change the live share. `new_code` replaces the invite code, so the old link
/// stops working for anyone who has not joined yet.
pub async fn update(db: &SqlitePool, chat_id: &str, cap_usd: Option<f64>, hours: Option<i64>, new_code_now: bool) -> AppResult<Share> {
    let share = active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("this chat isn't shared".into()))?;
    if let Some(c) = cap_usd {
        sqlx::query("UPDATE chat_shares SET daily_cap_micros = ?2 WHERE id = ?1").bind(&share.id).bind(usd_to_micros(c)?).execute(db).await?;
    }
    if let Some(h) = hours {
        sqlx::query("UPDATE chat_shares SET expires_at = ?2 WHERE id = ?1")
            .bind(&share.id)
            .bind(now_ts() + h.clamp(1, 24 * 30) * 3_600_000)
            .execute(db)
            .await?;
    }
    if new_code_now {
        sqlx::query("UPDATE chat_shares SET code = ?2 WHERE id = ?1").bind(&share.id).bind(new_code()).execute(db).await?;
    }
    active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("share".into()))
}

/// Stop sharing: every guest's token and the link stop working at once.
pub async fn end(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    sqlx::query("UPDATE chat_shares SET ended_at = ?2 WHERE chat_id = ?1 AND ended_at IS NULL")
        .bind(chat_id)
        .bind(now_ts())
        .execute(db)
        .await?;
    Ok(())
}

/// Remove one guest: their token stops working, and the invite code changes so
/// the link they hold can't bring them back.
pub async fn remove_guest(db: &SqlitePool, chat_id: &str, guest_id: &str) -> AppResult<Share> {
    let share = active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("this chat isn't shared".into()))?;
    let n = sqlx::query("UPDATE chat_guests SET removed_at = ?3 WHERE id = ?1 AND share_id = ?2 AND removed_at IS NULL")
        .bind(guest_id)
        .bind(&share.id)
        .bind(now_ts())
        .execute(db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::NotFound(format!("no guest {guest_id} in this chat")));
    }
    update(db, chat_id, None, None, true).await
}

pub async fn guests(db: &SqlitePool, share_id: &str) -> AppResult<Vec<Guest>> {
    Ok(sqlx::query_as::<_, Guest>(&format!(
        "SELECT {GUEST_COLS} FROM chat_guests WHERE share_id = ?1 AND removed_at IS NULL ORDER BY created_at"
    ))
    .bind(share_id)
    .fetch_all(db)
    .await?)
}

/// A guest signs in with the invite code and a name. One code, many guests.
pub async fn join(db: &SqlitePool, code: &str, name: &str) -> AppResult<(String, Guest, Share)> {
    let code = normalize_code(code);
    let share = sqlx::query_as::<_, Share>(&format!(
        "SELECT {SHARE_COLS} FROM chat_shares WHERE code = ?1 AND ended_at IS NULL AND expires_at > ?2"
    ))
    .bind(&code)
    .bind(now_ts())
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound("this invite isn't valid: it has expired, been replaced, or sharing has stopped. Ask for a new link.".into()))?;
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
    if name.is_empty() {
        return Err(AppError::Invalid("say your name, so the others know who's typing".into()));
    }
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let id = new_id();
    sqlx::query("INSERT INTO chat_guests (id, share_id, name, token_hash, created_at, last_seen_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)")
        .bind(&id)
        .bind(&share.id)
        .bind(&name)
        .bind(crate::remote::devices::hash_token(&token))
        .bind(now_ts())
        .execute(db)
        .await?;
    let guest = sqlx::query_as::<_, Guest>(&format!("SELECT {GUEST_COLS} FROM chat_guests WHERE id = ?1")).bind(&id).fetch_one(db).await?;
    Ok((token, guest, share))
}

/// A signed-in guest, as every guest route sees them.
#[derive(Debug, Clone)]
pub struct GuestCtx {
    pub guest: Guest,
    pub chat_id: String,
    pub cap_micros: i64,
}

/// A live guest token: not removed, and its share not ended.
pub async fn authenticate(db: &SqlitePool, token: &str) -> Option<GuestCtx> {
    if token.trim().is_empty() {
        return None;
    }
    let row: Option<(String, i64)> = sqlx::query_as(
        "SELECT s.chat_id, s.daily_cap_micros FROM chat_guests g JOIN chat_shares s ON s.id = g.share_id
          WHERE g.token_hash = ?1 AND g.removed_at IS NULL AND s.ended_at IS NULL",
    )
    .bind(crate::remote::devices::hash_token(token))
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    let (chat_id, cap_micros) = row?;
    let guest = sqlx::query_as::<_, Guest>(&format!("SELECT {GUEST_COLS} FROM chat_guests WHERE token_hash = ?1"))
        .bind(crate::remote::devices::hash_token(token))
        .fetch_optional(db)
        .await
        .ok()
        .flatten()?;
    Some(GuestCtx { guest, chat_id, cap_micros })
}

async fn guest_live(db: &SqlitePool, guest_id: &str) -> bool {
    sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM chat_guests g JOIN chat_shares s ON s.id = g.share_id
          WHERE g.id = ?1 AND g.removed_at IS NULL AND s.ended_at IS NULL",
    )
    .bind(guest_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .is_some()
}

// ─── Spend ──────────────────────────────────────────────────────────────────

/// The guest whose message each running turn answers, by chat.
static GUEST_TURNS: std::sync::LazyLock<Mutex<HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);
/// Guests some of whose use had no price (no reported cost, no `modelPrices`).
static UNPRICED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Marks a chat's turn as a guest's while it is held.
pub struct GuestTurn(String);

impl GuestTurn {
    pub fn enter(chat_id: &str, guest: Option<&GuestRef>) -> Option<GuestTurn> {
        let g = guest?;
        GUEST_TURNS.lock().ok()?.insert(chat_id.to_string(), g.id.clone());
        Some(GuestTurn(chat_id.to_string()))
    }
}

impl Drop for GuestTurn {
    fn drop(&mut self) {
        if let Ok(mut m) = GUEST_TURNS.lock() {
            m.remove(&self.0);
        }
    }
}

/// Count one request of a guest's turn against their day. Called for every
/// request the app books (`record_request_on`); a no-op outside guest turns.
#[allow(clippy::too_many_arguments)]
pub async fn charge(db: &SqlitePool, chat_id: &str, model: &str, input: i64, cached: i64, writes: (i64, i64), output: i64, cost: Option<f64>) {
    let Some(guest_id) = GUEST_TURNS.lock().ok().and_then(|m| m.get(chat_id).cloned()) else { return };
    let cost = match cost {
        Some(c) => Some(c),
        None => {
            let prices = crate::limit_resume::app_setting(db, "modelPrices").await;
            crate::tools::lead::priced(&prices, model, input, cached, writes, output)
        }
    };
    if cost.is_none() {
        if let Ok(mut u) = UNPRICED.lock() {
            u.get_or_insert_with(HashSet::new).insert(guest_id.clone());
        }
    }
    let micros = (cost.unwrap_or(0.0).max(0.0) * 1e6).round() as i64;
    let _ = add_spend(db, &guest_id, micros, &today()).await;
}

async fn add_spend(db: &SqlitePool, guest_id: &str, micros: i64, today: &str) -> AppResult<()> {
    sqlx::query(
        "UPDATE chat_guests SET spent_micros = CASE WHEN spent_day = ?3 THEN spent_micros + ?2 ELSE ?2 END, spent_day = ?3 WHERE id = ?1",
    )
    .bind(guest_id)
    .bind(micros)
    .bind(today)
    .execute(db)
    .await?;
    Ok(())
}

fn unpriced(guest_id: &str) -> bool {
    UNPRICED.lock().ok().and_then(|u| u.as_ref().map(|s| s.contains(guest_id))).unwrap_or(false)
}

pub fn cap_message(cap_micros: i64) -> String {
    format!(
        "You've reached today's limit of ${:.2} for this shared chat, so the agent can't answer you until tomorrow. You can still read along, and the host can raise the limit.",
        cap_micros as f64 / 1e6
    )
}

// ─── Presence ───────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Present {
    name: String,
    kind: &'static str,
    seen: i64,
    typing_until: i64,
}

/// Who is in each shared chat, by chat then person ("host" or a guest id).
static PRESENCE: Mutex<Option<HashMap<String, HashMap<String, Present>>>> = Mutex::new(None);
/// Someone not heard from for this long has gone.
const PRESENT_MS: i64 = 45_000;
const TYPING_MS: i64 = 6_000;

pub fn people(chat_id: &str) -> Vec<Value> {
    let now = now_ts();
    let guard = PRESENCE.lock();
    let Some(room) = guard.as_ref().ok().and_then(|g| g.as_ref()).and_then(|m| m.get(chat_id)) else {
        return Vec::new();
    };
    let mut out: Vec<Value> = room
        .iter()
        .filter(|(_, p)| now - p.seen < PRESENT_MS)
        .map(|(id, p)| json!({ "id": id, "name": p.name, "kind": p.kind, "typing": p.typing_until > now }))
        .collect();
    out.sort_by(|a, b| a["kind"].as_str().cmp(&b["kind"].as_str()).reverse().then(a["name"].as_str().cmp(&b["name"].as_str())));
    out
}

fn announce(app: &AppHandle, chat_id: &str) {
    let _ = app.emit("share-presence", json!({ "chatId": chat_id, "people": people(chat_id) }));
}

/// Someone is here (and maybe typing). Tells everyone when that changes what
/// they would see.
pub fn touch(app: &AppHandle, chat_id: &str, person: &str, name: &str, kind: &'static str, typing: Option<bool>) {
    let now = now_ts();
    let changed = {
        let Ok(mut guard) = PRESENCE.lock() else { return };
        let room = guard.get_or_insert_with(HashMap::new).entry(chat_id.to_string()).or_default();
        let before = room.get(person).map(|p| (now - p.seen < PRESENT_MS, p.typing_until > now));
        let p = room.entry(person.to_string()).or_insert(Present { name: name.to_string(), kind, seen: now, typing_until: 0 });
        p.seen = now;
        p.name = name.to_string();
        if let Some(t) = typing {
            p.typing_until = if t { now + TYPING_MS } else { 0 };
        }
        before != Some((true, p.typing_until > now))
    };
    if changed {
        announce(app, chat_id);
    }
}

pub fn leave(app: &AppHandle, chat_id: &str, person: &str) {
    if let Ok(mut guard) = PRESENCE.lock() {
        if let Some(room) = guard.as_mut().and_then(|m| m.get_mut(chat_id)) {
            room.remove(person);
        }
    }
    announce(app, chat_id);
}

/// Everyone out of a chat whose sharing stopped, so a later share starts empty.
fn clear(app: &AppHandle, chat_id: &str) {
    if let Ok(mut guard) = PRESENCE.lock() {
        if let Some(m) = guard.as_mut() {
            m.remove(chat_id);
        }
    }
    announce(app, chat_id);
}

// ─── The host's view ─────────────────────────────────────────────────────────

/// The share panel: the link, the guests with spend against cap, who's here.
pub async fn status(db: &SqlitePool, chat_id: &str) -> AppResult<Value> {
    let Some(share) = active(db, chat_id).await? else {
        return Ok(json!({ "active": false, "people": [] }));
    };
    let day = today();
    let here: HashSet<String> = people(chat_id).iter().filter_map(|p| p["id"].as_str().map(str::to_string)).collect();
    let list: Vec<Value> = guests(db, &share.id)
        .await?
        .into_iter()
        .map(|g| {
            let spent = spent_today(g.spent_day.as_deref(), g.spent_micros, &day);
            json!({
                "id": g.id, "name": g.name, "joinedAt": g.created_at, "lastSeenAt": g.last_seen_at,
                "here": here.contains(&g.id),
                "spentUsd": spent as f64 / 1e6, "capUsd": share.daily_cap_micros as f64 / 1e6,
                "capped": over_cap(spent, share.daily_cap_micros),
                "unpriced": unpriced(&g.id),
            })
        })
        .collect();
    let bind = crate::commands::api::read_bind_state(db).await;
    let path = format!("/guest#{}", share.code);
    let (link, on_network) = match bind.filter(|b| b.ok) {
        Some(b) => {
            let lan = b.address.parse::<std::net::Ipv4Addr>().is_ok_and(|a| !a.is_loopback());
            (Some(format!("http://{}:{}{path}", b.address, b.port)), lan)
        }
        None => (None, false),
    };
    let app = app_guest_tools(db).await;
    let zone_cfg: Option<String> = sqlx::query_scalar("SELECT z.tool_config FROM chats c JOIN zones z ON z.id = c.zone_id WHERE c.id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await?;
    let mut tools: Vec<String> = guest_tool_set(&app, zone_cfg.as_deref().unwrap_or("{}")).into_iter().collect();
    tools.sort();
    Ok(json!({
        "active": true,
        "share": share,
        "code": share.code,
        "path": path,
        "link": link,
        "onNetwork": on_network,
        "capUsd": share.daily_cap_micros as f64 / 1e6,
        "guests": list,
        "people": people(chat_id),
        "guestTools": tools,
    }))
}

/// After any host change: tell windows and guests, and drop presence on an end.
pub fn changed(app: &AppHandle, chat_id: &str, ended: bool) {
    if ended {
        clear(app, chat_id);
    } else {
        announce(app, chat_id);
    }
}

// ─── Guest routes ───────────────────────────────────────────────────────────

/// `GET /guest`: the guest's page. Self-contained, so it needs neither the
/// app's own files nor "serve the app to browsers".
pub async fn page() -> Response {
    (
        [
            (header::CONTENT_SECURITY_POLICY, "default-src 'self'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'self' data:"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Html(include_str!("guest.html")),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct JoinBody {
    #[serde(default)]
    code: String,
    #[serde(default)]
    name: String,
}

/// `POST /api/guest/join`, unauthenticated like pairing: what keeps it honest
/// is the code (about 60 bits, expiring, replaced on a removal).
pub async fn join_route(State(st): State<ApiState>, Json(body): Json<JoinBody>) -> Result<Response, ApiError> {
    let (token, guest, share) = join(&st.db, &body.code, &body.name).await?;
    touch(&st.app, &share.chat_id, &guest.id, &guest.name, "guest", Some(false));
    Ok((StatusCode::CREATED, Json(json!({ "token": token, "guestId": guest.id, "name": guest.name, "chatId": share.chat_id }))).into_response())
}

/// Every other guest route: a live guest token (a header, or `?token=` for the
/// event stream, which a browser's EventSource can't give a header), and the
/// chat not locked since it was shared.
pub async fn guest_mw(State(st): State<ApiState>, mut req: axum::extract::Request, next: Next) -> Response {
    let header_token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim().to_string());
    let query_token = req.uri().query().and_then(|q| {
        q.split('&').find_map(|kv| kv.strip_prefix("token=")).map(str::to_string)
    });
    let Some(token) = header_token.or(query_token) else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response();
    };
    let Some(ctx) = authenticate(&st.db, &token).await else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "this invite has ended: the host stopped sharing or removed you" }))).into_response();
    };
    if crate::chat_lock::lock_root(&st.db, &ctx.chat_id).await.ok().flatten().is_some() {
        return (StatusCode::LOCKED, Json(json!({ "error": "the host locked this chat" }))).into_response();
    }
    if ctx.guest.last_seen_at.map_or(true, |t| now_ts() - t > 60_000) {
        let _ = sqlx::query("UPDATE chat_guests SET last_seen_at = ?2 WHERE id = ?1").bind(&ctx.guest.id).bind(now_ts()).execute(&st.db).await;
    }
    req.extensions_mut().insert(ctx);
    next.run(req).await
}

fn guest_view(ctx: &GuestCtx, title: &str) -> Value {
    let spent = spent_today(ctx.guest.spent_day.as_deref(), ctx.guest.spent_micros, &today());
    json!({
        "chat": { "id": ctx.chat_id, "title": title },
        "me": { "id": ctx.guest.id, "name": ctx.guest.name },
        "spentUsd": spent as f64 / 1e6,
        "capUsd": ctx.cap_micros as f64 / 1e6,
        "capped": over_cap(spent, ctx.cap_micros),
        "people": people(&ctx.chat_id),
    })
}

pub async fn me(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>) -> Result<Response, ApiError> {
    let title: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1").bind(&ctx.chat_id).fetch_one(&st.db).await.map_err(AppError::from)?;
    Ok(Json(guest_view(&ctx, &title)).into_response())
}

pub async fn messages(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>) -> Result<Response, ApiError> {
    let rows = sqlx::query_as::<_, Message>(
        "SELECT id, chat_id, role, content, tool_calls, tool_call_id, NULL AS reasoning, zone_id, active_zone_id, edited, created_at, consult_id, agents_asked, author
           FROM messages WHERE chat_id = ?1 AND zone_id IS NULL AND role IN ('user', 'assistant') ORDER BY created_at ASC",
    )
    .bind(&ctx.chat_id)
    .fetch_all(&st.db)
    .await
    .map_err(AppError::from)?;
    Ok(Json(rows).into_response())
}

#[derive(Deserialize)]
pub struct SayBody {
    #[serde(default)]
    text: String,
}

/// Why a guest's message can't be sent now, if it can't.
pub fn refuse_send(text: &str, spent_micros: i64, cap_micros: i64, busy: bool) -> Option<(StatusCode, String)> {
    let t = text.trim();
    if t.is_empty() {
        return Some((StatusCode::BAD_REQUEST, "type a message first".into()));
    }
    if t.chars().count() > MAX_TEXT {
        return Some((StatusCode::BAD_REQUEST, format!("that message is too long for a shared chat (at most {MAX_TEXT} characters)")));
    }
    // `/research`, `/agents compete` and the like start runs with the host's tools.
    if t.starts_with('/') {
        return Some((StatusCode::BAD_REQUEST, "commands starting with / are for the host; write it as a normal message".into()));
    }
    if over_cap(spent_micros, cap_micros) {
        return Some((StatusCode::PAYMENT_REQUIRED, cap_message(cap_micros)));
    }
    if busy {
        return Some((StatusCode::CONFLICT, "the agent is still answering; send yours when it's done".into()));
    }
    None
}

pub async fn say(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>, Json(body): Json<SayBody>) -> Result<Response, ApiError> {
    let spent = spent_today(ctx.guest.spent_day.as_deref(), ctx.guest.spent_micros, &today());
    let busy = st.active_streams.read().await.contains_key(&ctx.chat_id);
    if let Some((code, why)) = refuse_send(&body.text, spent, ctx.cap_micros, busy) {
        return Ok((code, Json(json!({ "error": why }))).into_response());
    }
    touch(&st.app, &ctx.chat_id, &ctx.guest.id, &ctx.guest.name, "guest", Some(false));
    let engine = st.engine();
    let sink = StreamSink::tauri(st.app.clone());
    let ov = TurnOverride {
        guest: Some(GuestRef { id: ctx.guest.id.clone(), name: ctx.guest.name.clone() }),
        ..TurnOverride::default()
    };
    let chat_id = ctx.chat_id.clone();
    let parts = vec![InputPart::Text { text: body.text.trim().to_string() }];
    tokio::spawn(async move {
        if let Err(e) = run_send_entry(&engine, &sink, &chat_id, parts, ov).await {
            tracing::info!("guest turn in {chat_id} failed: {e}");
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "ok": true }))).into_response())
}

#[derive(Deserialize)]
pub struct TypingBody {
    #[serde(default)]
    typing: bool,
}

pub async fn typing(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>, Json(body): Json<TypingBody>) -> StatusCode {
    touch(&st.app, &ctx.chat_id, &ctx.guest.id, &ctx.guest.name, "guest", Some(body.typing));
    StatusCode::NO_CONTENT
}

/// Is this bus event about the guest's chat? Only its own turn, title and room.
fn for_chat(name: &str, payload: &str, chat_id: &str) -> bool {
    if !matches!(name, "stream" | "share-presence" | "chat-title-updated") {
        return false;
    }
    serde_json::from_str::<Value>(payload).ok().and_then(|v| v.get("chatId").and_then(Value::as_str).map(|c| c == chat_id)).unwrap_or(false)
}

#[derive(Deserialize)]
pub struct EventsQuery {
    #[allow(dead_code)]
    token: Option<String>,
}

/// `GET /api/guest/events`: the guest's chat live, and who's here. The guest
/// is "here" while it is open; it ends when they are removed or sharing stops.
pub async fn events(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>, Query(_q): Query<EventsQuery>) -> Response {
    let mut rx = st.events.subscribe();
    let db = st.db.clone();
    let app = st.app.clone();
    touch(&app, &ctx.chat_id, &ctx.guest.id, &ctx.guest.name, "guest", None);
    struct Leave(AppHandle, String, String);
    impl Drop for Leave {
        fn drop(&mut self) {
            leave(&self.0, &self.1, &self.2);
        }
    }
    let stream = async_stream::stream! {
        let _leave = Leave(app.clone(), ctx.chat_id.clone(), ctx.guest.id.clone());
        yield Ok::<Event, std::convert::Infallible>(Event::default().event("ready").data(json!({ "people": people(&ctx.chat_id) }).to_string()));
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
        loop {
            tokio::select! {
                ev = rx.recv() => match ev {
                    Ok(ev) => {
                        if ev.name == "share-presence" && !guest_live(&db, &ctx.guest.id).await {
                            yield Ok(Event::default().event("ended").data("{}"));
                            break;
                        }
                        if for_chat(ev.name, &ev.payload, &ctx.chat_id) {
                            yield Ok(Event::default().event(ev.name).data(ev.payload));
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        yield Ok(Event::default().event("lagged").data(json!({ "missed": n }).to_string()));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
                _ = tick.tick() => {
                    if !guest_live(&db, &ctx.guest.id).await {
                        yield Ok(Event::default().event("ended").data("{}"));
                        break;
                    }
                    // Keeps the guest "here" while the page is open.
                    touch(&app, &ctx.chat_id, &ctx.guest.id, &ctx.guest.name, "guest", None);
                }
            }
        }
    };
    Sse::new(stream.boxed()).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(crate::api::events::KEEPALIVE_SECS))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'Shared', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('other', 'Private', 0, 0)").execute(&db).await.unwrap();
        db
    }

    fn names(set: &HashSet<String>) -> Vec<&str> {
        let mut v: Vec<&str> = set.iter().map(String::as_str).collect();
        v.sort();
        v
    }

    #[test]
    fn the_guest_set_never_holds_a_dangerous_tool_whatever_a_setting_lists() {
        let app = json!({ "guestTools": ["run_command", "read", "write", "smart_search", "app_control", "spawn_subagent", "mcp__github__x"] });
        assert_eq!(names(&guest_tool_set(&app, "{}")), ["smart_search"]);
        // Nothing listed: every guest-safe tool, and still no shell or files.
        let all = guest_tool_set(&json!({}), "{}");
        assert_eq!(all.len(), GUEST_SAFE.len());
        for bad in ["run_command", "execute_code", "read", "write", "edit", "glob", "grep", "save_memory", "read_memory", "board_read", "app_read", "app_control", "browser_open", "smart_fetch"] {
            assert!(!all.contains(bad), "{bad} must not reach a guest");
        }
    }

    #[test]
    fn a_zones_guest_tools_beat_the_apps() {
        let app = json!({ "guestTools": ["smart_search", "render_chart"] });
        assert_eq!(names(&guest_tool_set(&app, r#"{"guestTools": ["get_current_datetime"]}"#)), ["get_current_datetime"]);
        assert_eq!(names(&guest_tool_set(&app, r#"{"guestTools": []}"#)), Vec::<&str>::new());
        assert_eq!(names(&guest_tool_set(&app, "not json")), ["render_chart", "smart_search"]);
    }

    #[test]
    fn spend_counts_only_today_and_the_cap_is_inclusive() {
        assert_eq!(spent_today(Some("2026-12-12"), 900_000, "2026-12-12"), 900_000);
        assert_eq!(spent_today(Some("2026-12-11"), 900_000, "2026-12-12"), 0);
        assert_eq!(spent_today(None, 5, "2026-12-12"), 0);
        assert!(!over_cap(999_999, 1_000_000));
        assert!(over_cap(1_000_000, 1_000_000));
        assert!(over_cap(0, 0), "a cap of 0 lets a guest read along but not ask");
    }

    #[test]
    fn a_guest_send_is_refused_politely_at_the_cap_and_for_commands() {
        assert!(refuse_send("hi", 0, 1_000_000, false).is_none());
        let (code, why) = refuse_send("hi", 1_000_000, 1_000_000, false).unwrap();
        assert_eq!(code, StatusCode::PAYMENT_REQUIRED);
        assert!(why.contains("today's limit of $1.00"), "{why}");
        assert_eq!(refuse_send("/agents compete do it", 0, 1_000_000, false).unwrap().0, StatusCode::BAD_REQUEST);
        assert_eq!(refuse_send("  ", 0, 1_000_000, false).unwrap().0, StatusCode::BAD_REQUEST);
        assert_eq!(refuse_send("hi", 0, 1_000_000, true).unwrap().0, StatusCode::CONFLICT);
        assert_eq!(refuse_send(&"x".repeat(MAX_TEXT + 1), 0, 1_000_000, false).unwrap().0, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn charging_adds_up_within_a_day_and_starts_again_the_next() {
        let db = db().await;
        let share = start(&db, "c", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &share.code, "Sam").await.unwrap();
        add_spend(&db, &g.id, 400_000, "2026-12-12").await.unwrap();
        add_spend(&db, &g.id, 700_000, "2026-12-12").await.unwrap();
        let row = &guests(&db, &share.id).await.unwrap()[0];
        assert_eq!(spent_today(row.spent_day.as_deref(), row.spent_micros, "2026-12-12"), 1_100_000);
        assert!(over_cap(1_100_000, share.daily_cap_micros));
        add_spend(&db, &g.id, 100_000, "2026-12-13").await.unwrap();
        let row = &guests(&db, &share.id).await.unwrap()[0];
        assert_eq!(spent_today(row.spent_day.as_deref(), row.spent_micros, "2026-12-13"), 100_000);
    }

    #[tokio::test]
    async fn charge_counts_only_while_a_guests_turn_is_held() {
        let db = db().await;
        let share = start(&db, "c", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &share.code, "Sam").await.unwrap();
        charge(&db, "c", "m", 10, 0, (0, 0), 10, Some(0.25)).await;
        assert_eq!(guests(&db, &share.id).await.unwrap()[0].spent_micros, 0, "the host's own turn");
        let turn = GuestTurn::enter("c", Some(&GuestRef { id: g.id.clone(), name: g.name.clone() }));
        charge(&db, "c", "m", 10, 0, (0, 0), 10, Some(0.25)).await;
        drop(turn);
        charge(&db, "c", "m", 10, 0, (0, 0), 10, Some(0.25)).await;
        assert_eq!(guests(&db, &share.id).await.unwrap()[0].spent_micros, 250_000);
    }

    #[tokio::test]
    async fn a_guest_token_reaches_only_its_chat_and_dies_on_removal_or_end() {
        let db = db().await;
        let share = start(&db, "c", None, None).await.unwrap();
        assert_eq!(share.daily_cap_micros, 1_000_000, "the default cap");
        let (token, g, _) = join(&db, &share.code.to_lowercase().replace('-', " "), " Sam ").await.unwrap();
        assert_eq!(g.name, "Sam");
        let ctx = authenticate(&db, &token).await.unwrap();
        assert_eq!(ctx.chat_id, "c");
        // Not a device token: the app's own auth never accepts it.
        assert!(crate::remote::devices::authenticate(&db, &token).await.is_none());
        assert!(authenticate(&db, "forged").await.is_none());

        let (token2, g2, _) = join(&db, &share.code, "Ana").await.unwrap();
        let after = remove_guest(&db, "c", &g.id).await.unwrap();
        assert!(authenticate(&db, &token).await.is_none(), "removed");
        assert!(authenticate(&db, &token2).await.is_some(), "the other guest stays");
        assert_ne!(after.code, share.code, "the removed guest's link is dead");
        assert!(join(&db, &share.code, "Sam again").await.is_err());
        assert!(guest_live(&db, &g2.id).await);

        end(&db, "c").await.unwrap();
        assert!(authenticate(&db, &token2).await.is_none(), "sharing stopped");
        assert!(join(&db, &after.code, "Late").await.is_err());
        assert!(!is_shared(&db, "c").await);
    }

    #[tokio::test]
    async fn an_expired_invite_is_refused_and_a_locked_chat_cant_be_shared() {
        let db = db().await;
        let share = start(&db, "c", None, Some(1)).await.unwrap();
        sqlx::query("UPDATE chat_shares SET expires_at = 1").execute(&db).await.unwrap();
        assert!(join(&db, &share.code, "Sam").await.is_err());
        // Starting again on a live share keeps the one share and its code.
        let again = start(&db, "c", Some(2.5), Some(2)).await.unwrap();
        assert_eq!((again.id.as_str(), again.daily_cap_micros), (share.id.as_str(), 2_500_000));
        assert!(join(&db, &again.code, "Sam").await.is_ok());
        assert!(start(&db, "nope", None, None).await.is_err());
        assert!(start(&db, "c", Some(-1.0), None).await.is_err());
    }

    #[test]
    fn the_model_hears_who_said_it() {
        let c = with_author(r#"[{"type":"text","text":"hello"}]"#, "Sam");
        assert!(c.contains("[Sam, a guest in this shared chat]: hello"), "{c}");
        assert_eq!(with_author("not json", "Sam"), "not json");
    }

    #[test]
    fn a_guest_stream_carries_only_its_own_chat() {
        assert!(for_chat("stream", r#"{"chatId":"c","event":{}}"#, "c"));
        assert!(!for_chat("stream", r#"{"chatId":"other","event":{}}"#, "c"));
        assert!(!for_chat("settings-updated", r#"{"chatId":"c"}"#, "c"));
        assert!(!for_chat("chats-changed", r#"{}"#, "c"));
    }

    #[test]
    fn codes_are_grouped_and_typed_forms_normalize() {
        let c = new_code();
        assert_eq!(c.len(), 14);
        assert_eq!(normalize_code(&c.to_lowercase().replace('-', "")), c);
    }
}
