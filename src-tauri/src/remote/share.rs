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
//! - The host pays; all the guests' turns together count against the share's daily cap.

use crate::api::{ActiveStreams, ApiError, ApiState};
use crate::commands::messages::{run_send_entry, InputPart, StreamSink, TurnOverride};
use crate::commands::{new_id, now_ts};
use crate::db::models::Message;
use crate::error::{AppError, AppResult};
use crate::llm::thinking::{strip_thinking_blocks, strip_thinking_so_far};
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
/// The same once sharing has stopped, for a guest's question answered again.
pub const CLI_REFUSAL_UNSHARED: &str =
    "A guest asked this, and the zone runs a command-line agent that uses its own tools, which a guest's question must not reach. Pick a zone with an ordinary provider, or ask the question yourself.";

/// The same in the room of a board joined from someone else.
pub const CLI_REFUSAL_JOINED: &str =
    "This chat reads a board that someone else shares, and the zone answering here runs a command-line agent (Claude Code or Codex), which has its own way to your files. Pick another zone for this chat.";

/// Default daily cap for a share's guests together, in dollars (`shareGuestDailyCapUsd`).
const DEFAULT_CAP_USD: f64 = 1.0;
/// How long an invite link works for joining, unless the host says otherwise.
const DEFAULT_HOURS: i64 = 24;
const MAX_TEXT: usize = 8000;
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

#[derive(Debug, Clone)]
pub struct GuestRef {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    /// The provider this turn pays with the guest's own key; `None`: the host pays, up to the daily limit.
    pub own_key: Option<String>,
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

/// The tools a chat's guests may have used for them: [`guest_tool_set`] for the chat's own zone.
async fn chat_guest_tools(db: &SqlitePool, chat_id: &str) -> AppResult<HashSet<String>> {
    let zone_cfg: Option<String> = sqlx::query_scalar("SELECT z.tool_config FROM chats c JOIN zones z ON z.id = c.zone_id WHERE c.id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await?;
    Ok(guest_tool_set(&app_guest_tools(db).await, zone_cfg.as_deref().unwrap_or("{}")))
}

/// The steps a guest is told of, by tool name: those the share lets the agent use for them. Any other (the host's
/// own, from before the chat was shared) is not even named.
async fn shown_steps(db: &SqlitePool, ctx: &GuestCtx) -> HashSet<String> {
    let mut shown = chat_guest_tools(db, &ctx.chat_id).await.unwrap_or_default();
    if ctx.board_id.is_some() {
        shown.insert("board_write".into());
    }
    shown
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

/// Whether the chat's turn keeps to a guest's tools and view: it answers a guest, or it is in the room of a joined board,
/// whose words are someone else's.
pub async fn as_a_guest(db: &SqlitePool, chat_id: &str) -> bool {
    is_guest_turn(chat_id) || super::joined::room(db, chat_id).await.is_some()
}

/// Whether anyone but the owner reads the chat or has a say in it: shared, a guest's turn, or a joined board's room.
pub async fn others_in(db: &SqlitePool, chat_id: &str) -> bool {
    is_shared(db, chat_id).await || as_a_guest(db, chat_id).await
}

/// Refuses a command-line agent where others have a say (`others_in`), whatever asks for it: an answer, a title, a summary.
/// It brings its own tools.
pub async fn refuse_cli(db: &SqlitePool, chat_id: &str, base_url: &str) -> AppResult<()> {
    if crate::llm::cli::Cli::from_base_url(base_url).is_none() || !others_in(db, chat_id).await {
        return Ok(());
    }
    Err(AppError::Invalid(if is_shared(db, chat_id).await { CLI_REFUSAL } else if is_guest_turn(chat_id) { CLI_REFUSAL_UNSHARED } else { CLI_REFUSAL_JOINED }.into()))
}

/// Whether the chat holds anything a guest wrote, shared now or not.
pub async fn has_guest_words(db: &SqlitePool, chat_id: &str) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT 1 FROM messages WHERE chat_id = ?1 AND author IS NOT NULL LIMIT 1").bind(chat_id).fetch_optional(db).await.ok().flatten().is_some()
}

pub(crate) async fn app_guest_tools(db: &SqlitePool) -> Value {
    json!({ "guestTools": crate::limit_resume::app_setting(db, "guestTools").await })
}

pub async fn apply_guest_tools(db: &SqlitePool, chat_id: &str, zone_tool_config: &str, tools: &mut Vec<Tool>) {
    if !others_in(db, chat_id).await {
        return;
    }
    let mut allowed = guest_tool_set(&app_guest_tools(db).await, zone_tool_config);
    // A shared board's room chat may also draw on that board (`board_write`, pinned to it below).
    if room_board(db, chat_id).await.is_some() {
        allowed.insert("board_write".into());
    }
    tools.retain(|t| allowed.contains(t.function.name.as_str()));
}

/// The board a chat is the live room of, if it is one and still shared.
/// Or the joined board it is the local room of (phase 4): this app's agent draws there.
pub async fn room_board(db: &SqlitePool, chat_id: &str) -> Option<String> {
    match active(db, chat_id).await.ok().flatten().and_then(|s| s.board_id) {
        Some(b) => Some(b),
        None => super::joined::room(db, chat_id).await,
    }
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
    /// A shared board's id: this share is the board's room chat (phase 2).
    pub board_id: Option<String>,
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
    /// False: view-only, can't draw on a shared board or ask the agent.
    pub can_edit: bool,
    /// The name of a picture the pages hold (src/lib/guestIcons.ts); one they don't know is drawn as a person.
    pub icon: Option<String>,
}

const SHARE_COLS: &str = "id, chat_id, code, created_at, expires_at, daily_cap_micros, ended_at, board_id";
const GUEST_COLS: &str = "id, share_id, name, created_at, last_seen_at, removed_at, spent_day, spent_micros, can_edit, icon";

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
        return Err(AppError::Invalid("capUsd is dollars a day for all guests together, 0 or more".into()));
    }
    Ok((usd * 1e6).round() as i64)
}

async fn default_cap_micros(db: &SqlitePool) -> i64 {
    let usd = crate::limit_resume::app_setting(db, "shareGuestDailyCapUsd").await.as_f64().filter(|v| v.is_finite() && *v >= 0.0);
    (usd.unwrap_or(DEFAULT_CAP_USD) * 1e6).round() as i64
}

/// An agent's `capUsd` for a chat's or a board's share: up to what the user set, on the live share or else as the default.
pub async fn agent_cap(db: &SqlitePool, id: &str, cap_usd: Option<f64>) -> AppResult<()> {
    let Some(cap) = cap_usd else { return Ok(()) };
    let live = match active(db, id).await? {
        Some(s) => Some(s),
        None => active_board(db, id).await?,
    };
    let most = match live {
        Some(s) => s.daily_cap_micros,
        None => default_cap_micros(db).await,
    };
    if crate::api::credentials::raises(Some(most), Some(usd_to_micros(cap)?)) {
        return Err(AppError::Invalid(format!("nothing was changed: a guest may spend up to ${} a day here, and raising that is the user's to do. Send that or less, or leave capUsd out", most as f64 / 1e6)));
    }
    Ok(())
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
    start_for(db, chat_id, None, cap_usd, hours).await
}

/// [`start`], for a board's room chat too: the new share names its board in the same write, so it is never left half made.
async fn start_for(db: &SqlitePool, chat_id: &str, board_id: Option<&str>, cap_usd: Option<f64>, hours: Option<i64>) -> AppResult<Share> {
    let exists: Option<i64> = sqlx::query_scalar("SELECT 1 FROM chats WHERE id = ?1").bind(chat_id).fetch_optional(db).await?;
    if exists.is_none() {
        return Err(AppError::NotFound(format!("chat {chat_id}")));
    }
    if crate::chat_lock::lock_root(db, chat_id).await?.is_some() {
        return Err(AppError::Invalid("a locked chat can't be shared: a guest would read it without the password".into()));
    }
    // A shared turn gets only the guest tools, so a running goal's lead or worker would lose its own.
    let goal: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM goals g WHERE g.status NOT IN ('done', 'cancelled')
           AND (g.lead_chat_id = ?1 OR EXISTS (SELECT 1 FROM goal_items i WHERE i.goal_id = g.id AND i.chat_id = ?1))",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await?;
    if goal.is_some() {
        return Err(AppError::Invalid("this chat is working on a goal: shared, it would lose the tools the goal needs. Share it once the goal is done or cancelled".into()));
    }
    let cap = match cap_usd {
        Some(c) => Some(usd_to_micros(c)?),
        None => None,
    };
    let hours = hours.map(|h| h.clamp(1, 24 * 30));
    if let Some(s) = active(db, chat_id).await? {
        // The room chat, shared as a chat meanwhile: that share becomes the board's.
        if let Some(b) = board_id {
            sqlx::query("UPDATE chat_shares SET board_id = ?2 WHERE id = ?1").bind(&s.id).bind(b).execute(db).await?;
        }
        return update(db, chat_id, cap_usd, hours, false).await;
    }
    let now = now_ts();
    let id = new_id();
    sqlx::query(
        "INSERT INTO chat_shares (id, chat_id, code, created_at, expires_at, daily_cap_micros, board_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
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
    .bind(board_id)
    .execute(db)
    .await?;
    active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("share".into()))
}

/// Change the live share. `new_code` replaces the invite code, so the old link
/// stops working for anyone who has not joined yet.
pub async fn update(db: &SqlitePool, chat_id: &str, cap_usd: Option<f64>, hours: Option<i64>, new_code_now: bool) -> AppResult<Share> {
    let share = active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("this chat isn't shared".into()))?;
    let cap = cap_usd.map(usd_to_micros).transpose()?;
    // A new code for a link whose time is up would be dead as it is made: it gets a new link's time.
    let expires = hours.or((new_code_now && share.expires_at <= now_ts()).then_some(DEFAULT_HOURS)).map(|h| now_ts() + h.clamp(1, 24 * 30) * 3_600_000);
    // One statement: stopped halfway, a lapsed link would be alive again under its old code.
    sqlx::query("UPDATE chat_shares SET daily_cap_micros = COALESCE(?2, daily_cap_micros), expires_at = COALESCE(?3, expires_at), code = COALESCE(?4, code) WHERE id = ?1")
        .bind(&share.id)
        .bind(cap)
        .bind(expires)
        .bind(new_code_now.then(new_code))
        .execute(db)
        .await?;
    active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("share".into()))
}

/// Stop sharing: every guest's token and the link stop working at once.
pub async fn end(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    let guests: Vec<String> = sqlx::query_scalar(
        "SELECT g.id FROM chat_guests g JOIN chat_shares s ON s.id = g.share_id WHERE s.chat_id = ?1 AND s.ended_at IS NULL",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    sqlx::query("UPDATE chat_shares SET ended_at = ?2 WHERE chat_id = ?1 AND ended_at IS NULL")
        .bind(chat_id)
        .bind(now_ts())
        .execute(db)
        .await?;
    guests.iter().for_each(|g| forget_key(g));
    crate::remote::funnel::release(chat_id).await;
    Ok(())
}

/// Remove one guest: their token stops working, and the invite code changes so
/// the link they hold can't bring them back.
pub async fn remove_guest(db: &SqlitePool, chat_id: &str, guest_id: &str) -> AppResult<Share> {
    let share = active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("this chat isn't shared".into()))?;
    forget_key(guest_id);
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
    // Not `update`: a new code asked for there gives a lapsed link time again, and only "New link" may do that.
    sqlx::query("UPDATE chat_shares SET code = ?2 WHERE id = ?1").bind(&share.id).bind(new_code()).execute(db).await?;
    active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("share".into()))
}

pub async fn guests(db: &SqlitePool, share_id: &str) -> AppResult<Vec<Guest>> {
    Ok(sqlx::query_as::<_, Guest>(&format!(
        "SELECT {GUEST_COLS} FROM chat_guests WHERE share_id = ?1 AND removed_at IS NULL ORDER BY created_at"
    ))
    .bind(share_id)
    .fetch_all(db)
    .await?)
}

/// A guest's name as everyone is shown it: one line, nothing that reorders or hides letters, and not one the
/// pages use for someone else.
fn clean_name(name: &str) -> AppResult<String> {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'))
        .collect();
    let name: String = name.trim().chars().take(40).collect();
    let letters: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    if letters.is_empty() && name.chars().all(|c| c.is_whitespace() || matches!(c, '\u{200C}' | '\u{200D}')) {
        return Err(AppError::Invalid("say your name, so the others know who's typing".into()));
    }
    if matches!(letters.as_str(), "host" | "agent" | "you") {
        return Err(AppError::Invalid("that name is taken here; pick another, so people know it's you".into()));
    }
    Ok(name)
}

/// An icon is a short word the pages look up in their own list, never anything they draw as given.
fn clean_icon(icon: Option<&str>) -> Option<String> {
    icon.filter(|i| (1..=20).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')).map(str::to_string)
}

/// A guest signs in with the invite code and a name. One code, many guests.
/// `public_only`: through the public link, where only a public share's code works.
pub async fn join(db: &SqlitePool, code: &str, name: &str, icon: Option<&str>, public_only: bool) -> AppResult<(String, Guest, Share)> {
    let code = normalize_code(code);
    let share = sqlx::query_as::<_, Share>(&format!(
        "SELECT {SHARE_COLS} FROM chat_shares WHERE code = ?1 AND ended_at IS NULL AND expires_at > ?2"
    ))
    .bind(&code)
    .bind(now_ts())
    .fetch_optional(db)
    .await?
    .filter(|s| !public_only || crate::remote::funnel::is_public(&s.chat_id))
    .ok_or_else(|| AppError::NotFound("this invite isn't valid: it has expired, been replaced, or sharing has stopped. Ask for a new link.".into()))?;
    let name = clean_name(name)?;
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let id = new_id();
    sqlx::query("INSERT INTO chat_guests (id, share_id, name, token_hash, created_at, last_seen_at, icon) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6)")
        .bind(&id)
        .bind(&share.id)
        .bind(&name)
        .bind(crate::remote::devices::hash_token(&token))
        .bind(now_ts())
        .bind(clean_icon(icon))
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
    /// The shared board this guest's share opens, if it is a board's.
    pub board_id: Option<String>,
    /// Came in through the public link, so stays only while the share is public.
    pub public_only: bool,
}

/// A live guest token: not removed, and its share not ended.
pub async fn authenticate(db: &SqlitePool, token: &str) -> Option<GuestCtx> {
    if token.trim().is_empty() {
        return None;
    }
    let row: Option<(String, i64, Option<String>)> = sqlx::query_as(
        "SELECT s.chat_id, s.daily_cap_micros, s.board_id FROM chat_guests g JOIN chat_shares s ON s.id = g.share_id
          WHERE g.token_hash = ?1 AND g.removed_at IS NULL AND s.ended_at IS NULL",
    )
    .bind(crate::remote::devices::hash_token(token))
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    let (chat_id, cap_micros, board_id) = row?;
    let guest = sqlx::query_as::<_, Guest>(&format!("SELECT {GUEST_COLS} FROM chat_guests WHERE token_hash = ?1"))
        .bind(crate::remote::devices::hash_token(token))
        .fetch_optional(db)
        .await
        .ok()
        .flatten()?;
    Some(GuestCtx { guest, chat_id, cap_micros, board_id, public_only: false })
}

/// The one rule for whether a guest token opens its share now: live, public if it came through the public link, and
/// its chat not locked since.
async fn let_in(db: &SqlitePool, token: &str, public_only: bool) -> Result<GuestCtx, (StatusCode, &'static str)> {
    let Some(ctx) = authenticate(db, token).await.map(|c| GuestCtx { public_only, ..c }).filter(|c| !public_only || crate::remote::funnel::is_public(&c.chat_id)) else {
        return Err((StatusCode::UNAUTHORIZED, "this invite has ended: the host stopped sharing or removed you"));
    };
    if crate::chat_lock::lock_root(db, &ctx.chat_id).await.ok().flatten().is_some() {
        return Err((StatusCode::LOCKED, "the host locked this chat"));
    }
    Ok(ctx)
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

/// A guest's open stream stays only while they may still read the chat: not
/// removed, the share not ended (nor taken off the public link they came by), and the chat not locked since.
async fn still_in(db: &SqlitePool, ctx: &GuestCtx) -> bool {
    (!ctx.public_only || crate::remote::funnel::is_public(&ctx.chat_id)) && guest_live(db, &ctx.guest.id).await && crate::chat_lock::lock_root(db, &ctx.chat_id).await.ok().flatten().is_none()
}

// ─── Spend ──────────────────────────────────────────────────────────────────

/// The guest whose message each running turn answers, by chat.
static GUEST_TURNS: std::sync::LazyLock<Mutex<HashMap<String, GuestRef>>> = std::sync::LazyLock::new(Default::default);

/// Marks a chat's turn as a guest's while it is held.
pub struct GuestTurn(String);

impl GuestTurn {
    pub fn enter(chat_id: &str, guest: Option<&GuestRef>) -> Option<GuestTurn> {
        let g = guest?;
        GUEST_TURNS.lock().ok()?.insert(chat_id.to_string(), g.clone());
        Some(GuestTurn(chat_id.to_string()))
    }
}

/// Whether the chat's running turn answers a guest (docs/LIVE_SHARING.md).
pub fn is_guest_turn(chat_id: &str) -> bool {
    GUEST_TURNS.lock().map_or(true, |m| m.contains_key(chat_id))
}

fn turn_of(chat_id: &str) -> Option<GuestRef> {
    GUEST_TURNS.lock().ok()?.get(chat_id).cloned()
}

/// The id of the guest the chat's running turn answers, if it is a guest's.
pub fn turn_guest(chat_id: &str) -> Option<String> {
    turn_of(chat_id).map(|g| g.id)
}

/// Whether the running turn is paid with a guest's own key: such a turn never moves to another provider or key, and what
/// goes wrong with it says nothing about the zone.
pub fn on_own_key(chat_id: &str) -> bool {
    turn_of(chat_id).is_some_and(|g| g.own_key.is_some())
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
pub async fn charge(db: &SqlitePool, chat_id: &str, provider_id: &str, model: &str, input: i64, cached: i64, writes: (i64, i64), output: i64, cost: Option<f64>) {
    let Some(GuestRef { id: guest_id, name, own_key, .. }) = turn_of(chat_id) else { return };
    // On the guest's own key, the guest pays the provider, not the host.
    if own_key.is_some_and(|p| p == provider_id) {
        return;
    }
    let cost = match cost {
        Some(c) => Some(c),
        None => {
            let prices = crate::limit_resume::app_setting(db, "modelPrices").await;
            match crate::tools::lead::priced(&prices, model, input, cached, writes, output) {
                Some(c) => Some(c),
                None => match usual_cost(db, provider_id, model, input + output).await {
                    Some(c) => Some(c),
                    // On the host's own computer or network: free, as in `usage_history::cost_of`.
                    None => at_home(db, provider_id).await.then_some(0.0),
                },
            }
        }
    };
    let micros = (cost.unwrap_or(0.0).max(0.0) * 1e6).round() as i64;
    let day = today();
    if let Ok(row) = book(db, chat_id, &guest_id, &name, micros, &day).await {
        if cost.is_none() {
            let _ = note_unpriced(db, &row, &day).await;
        }
    }
}

async fn at_home(db: &SqlitePool, provider_id: &str) -> bool {
    let url: Option<String> = sqlx::query_scalar("SELECT base_url FROM providers WHERE id = ?1").bind(provider_id).fetch_optional(db).await.ok().flatten();
    url.is_some_and(|u| crate::llm::context_window::is_private_host(&u))
}

/// What so many tokens usually cost on a model whose provider reports its costs: a reply cut off part-way ends before the
/// provider has said. `None` when it never has. shortcut: input and output at one average rate, price the model for better.
async fn usual_cost(db: &SqlitePool, provider_id: &str, model: &str, tokens: i64) -> Option<f64> {
    let (micros, of): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT SUM(reported_cost_micros), SUM(input_tokens + output_tokens) FROM usage_daily WHERE provider_id = ?1 AND model = ?2 AND reported_cost_micros IS NOT NULL",
    )
    .bind(provider_id)
    .bind(model)
    .fetch_one(db)
    .await
    .ok()?;
    let of = of.filter(|n| *n > 0)?;
    Some(micros? as f64 / of as f64 * tokens as f64 / 1e6)
}

/// Book it to the share in force now. Someone who asked under an earlier share, or before ids were kept, isn't among its
/// guests: they get a row there, already removed, so the share's total counts them like anyone who left.
/// Returns the row it was booked to.
async fn book(db: &SqlitePool, chat_id: &str, guest_id: &str, name: &str, micros: i64, today: &str) -> AppResult<String> {
    let Some(share) = active(db, chat_id).await? else { return add_spend(db, guest_id, micros, today).await.map(|_| guest_id.to_string()) };
    let here: Option<i64> = sqlx::query_scalar("SELECT 1 FROM chat_guests WHERE id = ?1 AND share_id = ?2").bind(guest_id).bind(&share.id).fetch_optional(db).await?;
    if here.is_some() {
        return add_spend(db, guest_id, micros, today).await.map(|_| guest_id.to_string());
    }
    let row = format!("{}:{}", share.id, if guest_id.is_empty() { name } else { guest_id });
    // The hash of a token nobody was given.
    sqlx::query("INSERT OR IGNORE INTO chat_guests (id, share_id, name, token_hash, created_at, removed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)")
        .bind(&row)
        .bind(&share.id)
        .bind(name)
        .bind(crate::remote::devices::hash_token(&uuid::Uuid::new_v4().to_string()))
        .bind(now_ts())
        .execute(db)
        .await?;
    add_spend(db, &row, micros, today).await.map(|_| row)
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

/// What all of a share's guests have spent today, those removed since too: joining again is no fresh allowance.
async fn share_spent(db: &SqlitePool, share_id: &str, today: &str) -> AppResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(SUM(spent_micros), 0) FROM chat_guests WHERE share_id = ?1 AND spent_day = ?2").bind(share_id).bind(today).fetch_one(db).await?)
}

/// Why the chat's running turn may take no further step: it is a guest's, on the host's key, and the share's day is spent.
/// A turn is many paid requests, so what `say` checked before it began isn't enough.
pub async fn turn_over_cap(db: &SqlitePool, chat_id: &str) -> Option<String> {
    turn_of(chat_id).filter(|g| g.own_key.is_none())?;
    let share = active(db, chat_id).await.ok().flatten()?;
    let spent = share_spent(db, &share.id, &today()).await.ok()?;
    over_cap(spent, share.daily_cap_micros).then(|| cap_message(share.daily_cap_micros, share.board_id.is_some()))
}

/// What the host says into a guest's running answer steers it, and the question stays the guest's: noted, so that
/// [`asked_again`] looks past it, until the host edits it to ask it themselves.
pub async fn note_steer(db: &SqlitePool, chat_id: &str, message_id: &str) {
    if is_guest_turn(chat_id) {
        record_steer(db, chat_id, message_id).await;
    }
}

async fn record_steer(db: impl sqlx::SqliteExecutor<'_>, chat_id: &str, message_id: &str) {
    crate::events::record(db, chat_id, None, None, "guest_steer", "You added to a guest's question", Some(json!({ "message": message_id }))).await;
}

/// The notes of [`note_steer`], for a copy of the chat: `ids` maps its messages old to new.
pub async fn copy_steers(db: &mut sqlx::SqliteConnection, from: &str, to: &str, ids: &HashMap<String, String>) -> AppResult<()> {
    let noted: Vec<Option<String>> =
        sqlx::query_scalar("SELECT json_extract(detail, '$.message') FROM session_events WHERE chat_id = ?1 AND kind = 'guest_steer' ORDER BY created_at, rowid").bind(from).fetch_all(&mut *db).await?;
    for new in noted.iter().flatten().filter_map(|old| ids.get(old)) {
        record_steer(&mut *db, to, new).await;
    }
    Ok(())
}

/// The guest whose question the chat ends on, removed since or not: to answer it again is their turn, on the host's key and
/// out of the share's limit, so refused with the same words once that is spent. Once sharing has stopped there is no limit,
/// but the question is still a guest's: it gets a guest's tools and view, never the host's.
pub async fn asked_again(db: &SqlitePool, chat_id: &str) -> AppResult<Option<GuestRef>> {
    let last: Option<(Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT author_id, author, author_icon FROM messages m WHERE chat_id = ?1 AND role = 'user'
               AND (edited OR NOT EXISTS (SELECT 1 FROM session_events WHERE chat_id = ?1 AND kind = 'guest_steer' AND json_extract(detail, '$.message') = m.id))
             ORDER BY created_at DESC, rowid DESC LIMIT 1")
            .bind(chat_id)
            .fetch_optional(db)
            .await?;
    // A message from before ids were kept has only the name: still a guest's.
    let Some((id, Some(name), icon)) = last else { return Ok(None) };
    if let Some(share) = active(db, chat_id).await? {
        if over_cap(share_spent(db, &share.id, &today()).await?, share.daily_cap_micros) {
            return Err(AppError::Other(cap_message(share.daily_cap_micros, share.board_id.is_some())));
        }
    }
    Ok(Some(GuestRef { id: id.unwrap_or_default(), name, icon, own_key: None }))
}

/// Guest rows some of whose use had no price (no reported cost, no `modelPrices`), each with the last day it happened.
/// Kept in the database, so a restart doesn't turn an unknown cost into "$0.00". Days gone by are dropped.
async fn note_unpriced(db: &SqlitePool, row: &str, day: &str) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('guestUnpriced', json_object(?1, ?2)) ON CONFLICT(key) DO UPDATE SET
           value = json_patch((SELECT json_group_object(j.key, j.value) FROM json_each(settings.value) j WHERE j.value >= ?2), excluded.value)",
    )
    .bind(row)
    .bind(day)
    .execute(db)
    .await?;
    Ok(())
}

/// The share's guest rows with unpriced use on `day`.
async fn unpriced(db: &SqlitePool, share_id: &str, day: &str) -> AppResult<HashSet<String>> {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT g.id FROM settings s, json_each(s.value) j JOIN chat_guests g ON g.id = j.key WHERE s.key = 'guestUnpriced' AND g.share_id = ?1 AND j.value = ?2",
    )
    .bind(share_id)
    .bind(day)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

pub fn cap_message(cap_micros: i64, board: bool) -> String {
    format!(
        "This shared {} has reached today's limit of ${:.2} for all its guests together, so the agent can't answer you until tomorrow.{CAP_HINT}",
        shared(board),
        cap_micros as f64 / 1e6
    )
}

/// What its guests see it as: a board's room is a chat too.
fn shared(board: bool) -> &'static str {
    if board { "board" } else { "chat" }
}

/// Ends [`cap_message`], and like [`KEY_HINT`] marks an error every guest may read in full.
const CAP_HINT: &str = " You can still read along, and the host can raise the limit.";

// ─── Presence ───────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Present {
    name: String,
    kind: &'static str,
    seen: i64,
    typing_until: i64,
    icon: Option<String>,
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
        .map(|(id, p)| json!({ "id": id, "name": p.name, "kind": p.kind, "icon": p.icon, "typing": p.typing_until > now }))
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
    here(app, chat_id, person, name, None, kind, typing)
}

fn touch_guest(app: &AppHandle, chat_id: &str, g: &Guest, typing: Option<bool>) {
    here(app, chat_id, &g.id, &g.name, g.icon.as_deref(), "guest", typing)
}

fn here(app: &AppHandle, chat_id: &str, person: &str, name: &str, icon: Option<&str>, kind: &'static str, typing: Option<bool>) {
    let now = now_ts();
    let changed = {
        let Ok(mut guard) = PRESENCE.lock() else { return };
        let room = guard.get_or_insert_with(HashMap::new).entry(chat_id.to_string()).or_default();
        let before = room.get(person).map(|p| (now - p.seen < PRESENT_MS && p.name == name && p.icon.as_deref() == icon, p.typing_until > now));
        let p = room.entry(person.to_string()).or_insert(Present { name: name.to_string(), kind, seen: now, typing_until: 0, icon: None });
        p.seen = now;
        p.name = name.to_string();
        p.icon = icon.map(str::to_string);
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
    let together = share_spent(db, &share.id, &day).await?;
    let here: HashSet<String> = people(chat_id).iter().filter_map(|p| p["id"].as_str().map(str::to_string)).collect();
    let no_price = unpriced(db, &share.id, &day).await?;
    let list: Vec<Value> = guests(db, &share.id)
        .await?
        .into_iter()
        .map(|g| {
            let spent = spent_today(g.spent_day.as_deref(), g.spent_micros, &day);
            json!({
                "id": g.id, "name": g.name, "icon": g.icon, "joinedAt": g.created_at, "lastSeenAt": g.last_seen_at,
                "here": here.contains(&g.id),
                "spentUsd": spent as f64 / 1e6,
                "unpriced": no_price.contains(&g.id),
                "canEdit": g.can_edit,
            })
        })
        .collect();
    let bind = crate::commands::api::read_bind_state(db).await;
    let path = match &share.board_id {
        Some(_) => format!("/guest/board#{}", share.code),
        None => format!("/guest#{}", share.code),
    };
    let (mut link, on_network) = match bind.filter(|b| b.ok) {
        Some(b) => {
            let lan = b.address.parse::<std::net::Ipv4Addr>().is_ok_and(|a| !a.is_loopback());
            (Some(format!("http://{}:{}{path}", b.address, b.port)), lan)
        }
        None => (None, false),
    };
    let public_link = crate::remote::funnel::public_base(chat_id).map(|b| format!("{b}{path}"));
    let network_link = link.clone();
    if public_link.is_some() {
        link = public_link.clone();
    }
    let mut tools: Vec<String> = chat_guest_tools(db, chat_id).await?.into_iter().collect();
    // As `apply_guest_tools` lets it, outside what the settings narrow.
    if share.board_id.is_some() {
        tools.push("board_write".into());
    }
    tools.sort();
    Ok(json!({
        "active": true,
        "share": share,
        "code": share.code,
        "path": path,
        "link": link,
        "onNetwork": on_network,
        "public": public_link.is_some(),
        "publicLink": public_link,
        "networkLink": network_link,
        "capUsd": share.daily_cap_micros as f64 / 1e6,
        "spentUsd": together as f64 / 1e6,
        "unpriced": !no_price.is_empty(),
        "capped": over_cap(together, share.daily_cap_micros),
        "guests": list,
        "people": people(chat_id),
        "guestTools": tools,
        "chatId": chat_id,
        "boardId": share.board_id,
    }))
}

/// After any host change: tell windows and guests, and drop presence on an end.
pub fn changed(app: &AppHandle, chat_id: &str, ended: bool) {
    if ended {
        clear(app, chat_id);
    } else {
        // `changed`: a guest's page reads again what it may do and spend.
        let _ = app.emit("share-presence", json!({ "chatId": chat_id, "people": people(chat_id), "changed": true }));
    }
}

// ─── A guest's own key (phase 3) ────────────────────────────────────────────
//
// A guest may pay for their own turns with their own API key for the provider
// the chat runs on. It is held here, in memory, for as long as they are a
// guest and the app runs: never written to the database or a file, never
// logged, and sent only to that provider, as the bearer of a request this
// guest's turn makes (`key_for`). It goes when the guest takes it back, is
// removed, the share ends, or the app quits.

/// Deliberately not `Debug`, so it can't end up in a log line by `{:?}`.
struct GuestKey {
    provider_id: String,
    base_url: String,
    key: String,
}

impl GuestKey {
    fn is_for(&self, p: &crate::db::models::Provider) -> bool {
        self.provider_id == p.id && self.base_url == p.base_url
    }
}

static GUEST_KEYS: std::sync::LazyLock<Mutex<HashMap<String, GuestKey>>> = std::sync::LazyLock::new(Default::default);

/// The provider a guest's own key pays for a turn started now: the one it was given for, while the chat still runs on it.
async fn own_key_now(db: &SqlitePool, chat_id: &str, guest_id: &str) -> Option<String> {
    if !GUEST_KEYS.lock().ok()?.contains_key(guest_id) {
        return None;
    }
    let (now, ..) = key_target(db, chat_id).await.ok()?;
    GUEST_KEYS.lock().ok()?.get(guest_id).filter(|k| k.is_for(&now)).map(|k| k.provider_id.clone())
}

pub fn forget_key(guest_id: &str) {
    if let Ok(mut m) = GUEST_KEYS.lock() {
        m.remove(guest_id);
    }
}

/// Where a key may be sent: an https provider, or one on this computer.
/// Never a plain-http address on the network, where anyone between could read it.
pub fn key_host(base_url: &str) -> Result<String, &'static str> {
    let url = reqwest::Url::parse(base_url).map_err(|_| "the host's model isn't at a web address, so it can't take your key")?;
    let host = url.host_str().unwrap_or("").to_string();
    let local = matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]" | "::1");
    match url.scheme() {
        "https" if !host.is_empty() => Ok(host),
        "http" if local => Ok(host),
        _ => Err("the host's model isn't at an https address, so your key can't be sent to it safely"),
    }
}

/// A plausible key: no spaces or control characters, a sane length.
pub fn valid_key(key: &str) -> Result<&str, &'static str> {
    let k = key.trim();
    if k.len() < 8 || k.len() > 512 || !k.chars().all(|c| c.is_ascii_graphic()) {
        return Err("that doesn't look like an API key");
    }
    Ok(k)
}

/// The provider this chat's turns run on: (id, name, host the key would go to).
async fn key_target(db: &SqlitePool, chat_id: &str) -> Result<(crate::db::models::Provider, String, String), String> {
    let smart: Option<bool> = sqlx::query_scalar("SELECT smart_routing FROM chats WHERE id = ?1").bind(chat_id).fetch_optional(db).await.map_err(|e| e.to_string())?;
    if smart == Some(true) {
        return Err("this chat picks a zone for each message, and the next one may run on another provider, so it can't take your key".into());
    }
    let (_, provider) = crate::commands::messages::effective_zone_and_provider(db, chat_id).await.map_err(|e| e.to_string())?;
    let host = key_host(&provider.base_url).map_err(str::to_string)?;
    let name = provider.name.clone();
    Ok((provider, name, host))
}

/// The key a request of this chat's turn sends to `provider`: the provider's own, or on a turn a guest pays with their
/// own key, only that key and only to the very provider (same id, same address) it is for.
pub fn key_for(chat_id: &str, provider: &crate::db::models::Provider) -> AppResult<Option<String>> {
    let Some(g) = turn_of(chat_id).filter(|g| g.own_key.is_some()) else { return Ok(provider.api_key.clone()) };
    let own = GUEST_KEYS.lock().ok().and_then(|m| m.get(&g.id).filter(|k| k.is_for(provider)).map(|k| k.key.clone()));
    own.map(Some).ok_or_else(|| AppError::Other(format!("{}'s own API key isn't for the provider this chat uses now.{KEY_HINT}", g.name)))
}

/// Ends the few errors every guest may read in full: they name the guest, and nothing of the host's.
const KEY_HINT: &str = " Check it, or stop using it, and send again.";

/// What to say when the provider turned down the guest's own key this turn runs on; `None` for any other failure.
pub fn own_key_refused(chat_id: &str, error: &str) -> Option<String> {
    let g = turn_of(chat_id).filter(|g| g.own_key.is_some())?;
    let e = error.to_lowercase();
    let refused = ["401 unauthorized", "403 forbidden", "invalid_api_key", "api key not valid", "invalid api key", "incorrect api key"].iter().any(|s| e.contains(s));
    refused.then(|| format!("{}'s own API key was refused.{KEY_HINT}", g.name))
}

/// Take a guest's key out of a text (a provider's error may quote it).
pub fn scrub_key_of(guest_id: &str, text: &mut String) {
    if let Some(k) = GUEST_KEYS.lock().ok().and_then(|m| m.get(guest_id).map(|k| k.key.clone())) {
        if text.contains(&k) {
            *text = text.replace(&k, "[your key]");
        }
    }
}

/// As [`scrub_key_of`], for the guest whose turn is running in this chat.
pub fn scrub_key(chat_id: &str, text: &mut String) {
    if let Some(g) = turn_guest(chat_id) {
        scrub_key_of(&g, text);
    }
}

#[derive(Deserialize)]
pub struct KeyBody {
    #[serde(default)]
    key: String,
}

/// `POST /api/guest/key {key}`: pay for my own turns with my key. Never echoed back.
pub async fn set_key_route(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>, Json(body): Json<KeyBody>) -> Result<Response, ApiError> {
    let key = match valid_key(&body.key) {
        Ok(k) => k.to_string(),
        Err(why) => return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": why }))).into_response()),
    };
    let (provider, name, host) = match key_target(&st.db, &ctx.chat_id).await {
        Ok(t) => t,
        Err(why) => return Ok((StatusCode::CONFLICT, Json(json!({ "error": why }))).into_response()),
    };
    if let Ok(mut m) = GUEST_KEYS.lock() {
        m.insert(ctx.guest.id.clone(), GuestKey { provider_id: provider.id, base_url: provider.base_url, key });
    }
    Ok(Json(json!({ "ownKey": true, "keyFor": { "provider": name, "host": host } })).into_response())
}

/// `DELETE /api/guest/key`: forget my key; the host pays again, up to the cap.
pub async fn forget_key_route(Extension(ctx): Extension<GuestCtx>) -> Response {
    forget_key(&ctx.guest.id);
    Json(json!({ "ownKey": false })).into_response()
}

// ─── Shared boards (phase 2) ────────────────────────────────────────────────
//
// A board is shared through a chat share of its own: the board's room chat,
// where guests ask the agent, with `board_id` naming the board. So guests,
// tokens, removal, the cap and the guest-safe tools are the chat's, unchanged.
// Edits merge on the clients (src/lib/boardLive.ts) by each item's `u`; the
// server only refuses a save made from a stale read (`baseRev`, see
// `commands::boards::update`), so the later save merges instead of winning.

pub const VIEW_ONLY: &str = "the host made you view-only: you can watch, but not draw or ask the agent";

pub async fn active_board(db: &SqlitePool, board_id: &str) -> AppResult<Option<Share>> {
    Ok(sqlx::query_as::<_, Share>(&format!(
        "SELECT {SHARE_COLS} FROM chat_shares WHERE board_id = ?1 AND ended_at IS NULL ORDER BY created_at DESC LIMIT 1"
    ))
    .bind(board_id)
    .fetch_optional(db)
    .await?)
}

pub async fn board_shared(db: &SqlitePool, board_id: &str) -> bool {
    active_board(db, board_id).await.ok().flatten().is_some()
}

/// Told when a chat is deleted (`commands::chats::after_delete`): its guests' streams end at once, not at the next tick.
static DELETED: std::sync::LazyLock<tokio::sync::watch::Sender<()>> = std::sync::LazyLock::new(|| tokio::sync::watch::channel(()).0);

pub fn chat_deleted() {
    DELETED.send_replace(());
}

/// A chat's id, when words already said in it were edited or deleted: its guests' pages read it again. No bus event says so.
static REWRITTEN: std::sync::LazyLock<tokio::sync::broadcast::Sender<String>> = std::sync::LazyLock::new(|| tokio::sync::broadcast::channel(64).0);

pub fn chat_rewritten(chat_id: &str) {
    // A Claude Code process kept for the chat remembers it with the old words.
    crate::llm::cli::drop_runs(chat_id);
    let _ = REWRITTEN.send(chat_id.to_string()); // nobody listening is fine
}

fn new_uid() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
}

/// Gives every item a `u` of its own (none, or a copy's twin, gets a new one),
/// which is what lets two people's edits merge item by item. True if any changed.
pub fn with_ids(items: &mut [Value]) -> bool {
    let mut seen = HashSet::new();
    let mut changed = false;
    for it in items.iter_mut() {
        let Some(o) = it.as_object_mut() else { continue };
        let ok = o.get("u").and_then(Value::as_str).filter(|u| !u.is_empty() && u.len() <= 40).is_some_and(|u| seen.insert(u.to_string()));
        if !ok {
            let u = new_uid();
            seen.insert(u.clone());
            o.insert("u".into(), json!(u));
            changed = true;
        }
    }
    changed
}

/// Share a board, or change its live share. Its room chat is made on the first
/// share and used again on the next, so the questions asked stay together.
pub async fn start_board(db: &SqlitePool, board_id: &str, cap_usd: Option<f64>, hours: Option<i64>) -> AppResult<Share> {
    if super::joined::get(db, board_id).await.is_some() {
        return Err(AppError::Invalid("This board is joined from another app's share: only its host can share it.".into()));
    }
    let board = crate::commands::boards::get(db, board_id).await?;
    if let Some(s) = active_board(db, board_id).await? {
        return update(db, &s.chat_id, cap_usd, hours, false).await;
    }
    let mut items: Vec<Value> = board.items.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    with_ids(&mut items);
    let items = Value::Array(items).to_string();
    crate::commands::boards::fits_shared(items.len())?;
    let room: Option<String> = sqlx::query_scalar(
        "SELECT s.chat_id FROM chat_shares s JOIN chats c ON c.id = s.chat_id WHERE s.board_id = ?1 ORDER BY s.created_at DESC LIMIT 1",
    )
    .bind(board_id)
    .fetch_optional(db)
    .await?;
    let chat_id = match room {
        Some(c) => c,
        None => {
            // The zone a new chat gets in the window (Settings' default zone), else the project's, else the base zone.
            let zone: Option<String> = sqlx::query_scalar("SELECT z.id FROM settings s JOIN zones z ON z.id = s.value WHERE s.key = 'default_zone_id'").fetch_optional(db).await?;
            crate::commands::chats::insert_titled_chat(db, zone, board.project_id.clone(), Some(&format!("{} · shared board", board.title))).await?.id
        }
    };
    start_for(db, &chat_id, Some(board_id), cap_usd, hours).await?;
    crate::commands::boards::edit(db, board_id, |_, items| Ok(with_ids(items))).await?;
    active(db, &chat_id).await?.ok_or_else(|| AppError::NotFound("share".into()))
}

/// The host makes a guest view-only, or lets them draw again.
pub async fn set_access(db: &SqlitePool, chat_id: &str, guest_id: &str, can_edit: bool) -> AppResult<()> {
    let share = active(db, chat_id).await?.ok_or_else(|| AppError::NotFound("this isn't shared".into()))?;
    let n = sqlx::query("UPDATE chat_guests SET can_edit = ?3 WHERE id = ?1 AND share_id = ?2 AND removed_at IS NULL")
        .bind(guest_id)
        .bind(&share.id)
        .bind(can_edit)
        .execute(db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::NotFound(format!("no guest {guest_id} here")));
    }
    Ok(())
}

/// A cursor as everyone else is told it: where on which page, and the `u`s of
/// what is selected. None for anything malformed.
pub fn cursor_payload(body: &Value) -> Option<Value> {
    let n = |k: &str| body.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && v.abs() < 1e7);
    let sel: Vec<&str> = match body.get("sel") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => v.as_array()?.iter().take(200).map(|u| u.as_str().filter(|u| u.len() <= 40)).collect::<Option<_>>()?,
    };
    let pg = body.get("pg").and_then(Value::as_str).filter(|p| p.len() <= 40);
    Some(json!({ "x": n("x")?, "y": n("y")?, "pg": pg, "sel": sel }))
}

pub fn emit_cursor(app: &AppHandle, chat_id: &str, board_id: &str, person: &str, name: &str, kind: &str, cursor: Value) {
    let mut v = cursor;
    if let Some(o) = v.as_object_mut() {
        o.insert("chatId".into(), json!(chat_id));
        o.insert("boardId".into(), json!(board_id));
        o.insert("id".into(), json!(person));
        o.insert("name".into(), json!(name));
        o.insert("kind".into(), json!(kind));
    }
    let _ = app.emit("board-cursor", v);
}

fn not_a_board() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "this invite is for a chat, not a board" }))).into_response()
}

/// A card of the owner's own: a chat card, a goal frame (its lead and sub-agents' chats), a picture an agent made in a
/// chat, put beside its card (`from`, The Grid step 5), or a widget (step 7: a list of the owner's chats, what needs them,
/// their spend, a goal's progress; its filter can name a project or words), or a window (a tab of the owner's: a terminal, a
/// browser, files, a goal, a file's path), or an automation frame (step 8: its steps, prompts and runs), or a meeting notebook's card (a recording, its transcript and
/// its write-up): what it shows is the owner's.
pub fn is_card(i: &Value) -> bool { i["t"] == "chat" || i["t"] == "goal" || i["t"] == "widget" || i["t"] == "window" || i["t"] == "auto" || i["t"] == "notebook" || (i["t"] == "image" && i.get("from").is_some_and(|f| !f.is_null())) }

/// A chat card a frame's rule placed (The Grid, step 6, crate::grid): anyone but the owner gets none of these, not even a
/// box, since boxes coming and going in a "running now" frame would say when the owner's chats run.
pub fn ruled(i: &Value) -> bool { i["t"] == "chat" && i.get("rf").is_some_and(|f| !f.is_null()) }

/// An item nobody but the owner gets at all: a card a rule placed, or a kind this app doesn't know (a newer app's, come by
/// sync), which may hold what is private. The kinds that go as they are were there from the start; a new one is a card
/// above, or is added to them on purpose.
pub fn hidden(i: &Value) -> bool {
    ruled(i) || !(is_card(i) || i["t"].as_str().is_some_and(|t| crate::commands::boards::FIRST_KINDS.contains(&t)))
}

/// What of a drawing goes to others; any other field stays the owner's: a PDF's path, the rule a frame follows (it names a
/// project, and the chats it placed), and what a newer app may have put there. scripts/board-guest-fields.test.mjs holds
/// this to the fields in src/lib/types.ts.
const FIELDS: &[&str] = &[
    "t", "u", "id", "g", "pg", "at", "d", "lk", "ln", "x", "y", "w", "h", "x1", "y1", "x2", "y2", "c", "s", "size", "o", "rot", "k", "p", "e", "nib",
    "n", "he", "hs", "hz", "a", "b", "cn", "ap", "bp", "af", "bf", "hatch", "r", "rr", "f", "dash", "pts", "cv", "calc", "font", "al", "bg",
    "src", "cr", "fx", "fy", "pn", "off", "ar", "br", "kind", "fns", "x0", "y0", "deg", "dim", "z0", "z1", "az", "el", "rule",
];

/// An item as anyone but the owner gets it: only the fields that may be seen, a chat's card as an empty box, and none at
/// all for what is `hidden`.
pub fn for_others(i: &Value) -> Option<Value> {
    if hidden(i) { return None; }
    if is_card(i) { return Some(private_card(i)); }
    let mut i = i.clone();
    if let Some(o) = i.as_object_mut() { o.retain(|k, _| FIELDS.contains(&k.as_str())); }
    Some(i)
}

/// A chat card or a goal frame as anyone but the board's owner gets it: an empty box, "Private chat", where it is and how big.
/// No chat or goal id, name, state or cost: nothing of a chat reaches a guest, a public link, a joined app or the board's
/// shared chat by way of a board.
pub fn private_card(i: &Value) -> Value {
    let mut o = serde_json::Map::new();
    o.insert("t".into(), json!("chat"));
    o.insert("chat".into(), json!(""));
    for k in ["x", "y", "w", "h", "u", "pg", "g", "lk"] {
        if let Some(v) = i.get(k).filter(|v| !v.is_null()) { o.insert(k.into(), v.clone()); }
    }
    // The board's own short name for it, which arrows tie to (so a guest's save keeps them tied); never one that could say which chat.
    let named = |c: &str| !c.is_empty() && i["id"].as_str().is_some_and(|id| id.contains(c));
    if let Some(id) = i["id"].as_str().filter(|id| id.len() <= 16 && !named(i["chat"].as_str().unwrap_or("")) && !named(i["goal"].as_str().unwrap_or("")) && !named(i["trigger"].as_str().unwrap_or("")) && !named(i["notebook"].as_str().unwrap_or(""))) {
        o.insert("id".into(), json!(id));
    }
    Value::Object(o)
}

/// The board as a guest sees it: no project, recording, notebook, the paths
/// of PDF files on the host's computer, or anything of a chat on it.
pub fn guest_board_view(b: &crate::commands::boards::Board) -> Value {
    let items: Vec<Value> = b
        .items
        .as_ref()
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(for_others).collect())
        .unwrap_or_default();
    json!({
        "id": b.id, "title": b.title, "updatedAt": b.updated_at, "paper": b.paper, "paperColor": b.paper_color,
        "unit": b.unit, "scale": b.scale, "pages": b.pages, "items": items,
    })
}

/// A guest's save may not carry a picture over the guest limit that the board did not already hold
/// (as a picture, by `u`, same bytes): new pictures go through `board_image`, which checks size and type.
pub fn oversize_new_picture(current: &Value, incoming: &[Value]) -> bool {
    let held: HashMap<&str, &str> = current.as_array().map(|a| a.iter().filter(|i| i["t"] == "image").filter_map(|i| Some((i.get("u")?.as_str()?, i.get("src")?.as_str()?))).collect()).unwrap_or_default();
    incoming.iter().any(|i| {
        let Some(src) = i["src"].as_str().filter(|_| i["t"] == "image") else { return false };
        src.split_once(',').map_or(src.len(), |x| x.1.len()) > MAX_GUEST_IMAGE / 3 * 4 + 4 && i["u"].as_str().and_then(|u| held.get(u)) != Some(&src)
    })
}

/// Whether a picture given as a file is of a type `board_image` takes, by what it says and by its first bytes.
fn takes_picture(src: &str) -> bool {
    use base64::Engine;
    let Some((mime, data)) = src.strip_prefix("data:").and_then(|s| s.split_once(";base64,")) else { return false };
    matches!(mime, "image/png" | "image/jpeg" | "image/gif" | "image/webp")
        && base64::engine::general_purpose::STANDARD.decode(data.get(..24).unwrap_or(data)).is_ok_and(|b| image_mime(&b).is_some())
}

/// A guest's save may carry the pictures the board already shows, whatever their type; a new one is of a type `board_image` takes.
pub fn odd_new_picture(current: &Value, incoming: &[Value]) -> bool {
    let held: HashSet<&str> = current.as_array().into_iter().flatten().filter(|i| i["t"] == "image").filter_map(|i| i["src"].as_str()).collect();
    incoming.iter().filter(|i| i["t"] == "image").filter_map(|i| i["src"].as_str()).any(|src| {
        !held.contains(src) && !takes_picture(src) && url::Url::parse(src).is_ok_and(|u| u.scheme() == "data")
    })
}

/// What a guest saves keeps what of the host's items they were never shown (by `u`: a PDF's path, a frame's rule, a field
/// this app doesn't know), and none of the guest's own: the host's Everything reads the file a path names, and a guest's
/// frame never fills with the host's chats.
/// A chat card keeps the chat the host gave it (by `u`): a guest may move, size or delete the box they see, never add one
/// or point one at a chat. A card the guest couldn't name (no `u`), and what they were not shown at all, stays.
pub fn keep_hidden(current: &Value, incoming: &mut Vec<Value>) {
    let held: HashMap<&str, &Value> = current.as_array().map(|a| a.iter().filter_map(|i| Some((i.get("u")?.as_str()?, i))).collect()).unwrap_or_default();
    let cards: HashMap<&str, &Value> = current
        .as_array()
        .map(|a| a.iter().filter(|i| is_card(i) && !ruled(i)).filter_map(|i| Some((i.get("u")?.as_str()?, i))).collect())
        .unwrap_or_default();
    incoming.retain_mut(|it| {
        if it["t"] != "chat" { return it["t"].as_str().is_some_and(|t| crate::commands::boards::FIRST_KINDS.contains(&t)); } // a guest only ever sees a goal, a widget, a window or an automation as a box, and no kind we don't know
        let Some(held) = it["u"].as_str().and_then(|u| cards.get(u)).copied() else { return false };
        let mut kept = private_card(it); // where the guest put it, and nothing else of theirs
        match held.get("id") { Some(id) => kept["id"] = id.clone(), None => { if let Some(o) = kept.as_object_mut() { o.remove("id"); } } } // the host's name for it, which arrows tie to
        if held["t"] == "goal" {
            if let Some(o) = kept.as_object_mut() { o.remove("chat"); o.insert("t".into(), json!("goal")); }
            kept["goal"] = held["goal"].clone();
        } else if held["t"] == "image" || held["t"] == "widget" || held["t"] == "window" || held["t"] == "auto" || held["t"] == "notebook" { // an agent's picture, a widget, a window or a notebook: the host's, where the guest put the box
            let mut pic = held.clone();
            for k in ["x", "y", "w", "h", "pg", "g", "lk"] {
                match kept.get(k) { Some(v) => pic[k] = v.clone(), None => { if let Some(o) = pic.as_object_mut() { o.remove(k); } } }
            }
            kept = pic;
        } else {
            kept["chat"] = held["chat"].clone();
        }
        *it = kept;
        true
    });
    for it in incoming.iter_mut() {
        let Some(o) = it.as_object_mut() else { continue };
        o.retain(|k, _| FIELDS.contains(&k.as_str()));
        let Some(was) = o.get("u").and_then(Value::as_str).and_then(|u| held.get(u)).filter(|h| h.get("t") == o.get("t")).and_then(|h| h.as_object()) else { continue };
        for (k, v) in was.iter().filter(|(k, _)| !FIELDS.contains(&k.as_str())) { o.insert(k.clone(), v.clone()); }
        // The cards a rule placed go by the frame's name for itself.
        if was.contains_key("fill") { if let Some(id) = was.get("id") { o.insert("id".into(), id.clone()); } }
    }
    if let Some(a) = current.as_array() {
        incoming.extend(a.iter().filter(|i| hidden(i) || (is_card(i) && i.get("u").is_none())).cloned());
    }
}

/// A picture a guest gives as an address, not as a file, would tell that address where the host is the moment the board
/// drew it: marked, so it waits for a press (`lib/webPictures`). One the board already held as a picture stays as it was.
pub(crate) fn hold_web_pictures(current: &Value, incoming: &mut [Value]) {
    let held: HashSet<(&str, &str)> = current.as_array().into_iter().flatten().filter(|i| i["t"] == "image").filter_map(|i| Some((i["u"].as_str()?, i["src"].as_str()?))).collect();
    for it in incoming.iter_mut().filter(|i| i["t"] == "image") {
        let Some(src) = it["src"].as_str() else { continue };
        if !src.starts_with("data:image/") && !src.starts_with("blob:") && !it["u"].as_str().is_some_and(|u| held.contains(&(u, src))) {
            it["ask"] = json!(true);
        }
    }
}

/// Where a board guest shows they are also a guest of chats: those chats' own guest tokens, with commas between.
/// A header, so they stay out of addresses and logs.
const CHATS_HEADER: &str = "x-guest-chats";
const MAX_CHATS: usize = 50;

/// The boxes on the board this guest may open, `{the box's u: its chat's id}`. A board's guest is no chat's guest, so
/// each chat asks for its own token, by the rule its own routes use (`let_in`), and is then read on those routes with
/// it. Beside the items, never in them: the boxes, a guest's save and a joined app's copy stay as they were.
async fn open_cards(db: &SqlitePool, ctx: &GuestCtx, items: Option<&Value>, tokens: &str) -> Value {
    let mut open = HashSet::new();
    for t in tokens.split(',').take(MAX_CHATS) {
        if let Some(c) = let_in(db, t.trim(), ctx.public_only).await.ok().filter(|c| c.board_id.is_none()) {
            open.insert(c.chat_id);
        }
    }
    let cards = items.and_then(Value::as_array).into_iter().flatten().filter(|i| i["t"] == "chat" && !ruled(i));
    let mine = cards.filter_map(|i| Some((i["u"].as_str()?.to_string(), json!(open.get(i["chat"].as_str()?)?))));
    Value::Object(mine.collect())
}

/// `GET /api/guest/board`: the shared board, who's here, and which of its boxes are chats this guest may open.
pub async fn board(State(db): State<SqlitePool>, Extension(ctx): Extension<GuestCtx>, headers: header::HeaderMap) -> Result<Response, ApiError> {
    let Some(id) = ctx.board_id.as_deref() else { return Ok(not_a_board()) };
    let b = crate::commands::boards::get(&db, id).await?;
    let title: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1").bind(&ctx.chat_id).fetch_one(&db).await.map_err(AppError::from)?;
    let mut v = guest_view(&db, &ctx, &title).await?;
    v["board"] = guest_board_view(&b);
    let tokens = headers.get(CHATS_HEADER).and_then(|h| h.to_str().ok()).unwrap_or_default();
    v["openChats"] = open_cards(&db, &ctx, b.items.as_ref(), tokens).await;
    Ok(Json(v).into_response())
}

#[derive(Deserialize)]
pub struct BoardSave {
    items: Vec<Value>,
    #[serde(default)]
    pages: Option<Value>,
    #[serde(rename = "baseRev")]
    base_rev: i64,
    /// The item kinds past the first twelve the guest's app knows (`["chat"]`): one that leaves a kind out keeps those items.
    #[serde(default)]
    knows: Option<Value>,
}

/// `PUT /api/guest/board {items, pages?, baseRev, knows?}`: a guest's merged board.
/// 409 when someone saved since `baseRev`: read it again, merge, save again.
pub async fn board_save(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>, Json(body): Json<BoardSave>) -> Result<Response, ApiError> {
    let Some(id) = ctx.board_id.clone() else { return Ok(not_a_board()) };
    if !ctx.guest.can_edit {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": VIEW_ONLY }))).into_response());
    }
    let current = crate::commands::boards::get(&st.db, &id).await?;
    // A picture the host changed or took off meanwhile is no new one of the guest's: they merge first.
    if body.base_rev != current.updated_at {
        return Err(AppError::Conflict(crate::commands::boards::STALE.into()).into());
    }
    let mut items = body.items;
    let text = serde_json::to_string(&items).map_err(AppError::from)?;
    if crate::commands::boards::names_another_boards_picture(&st.db, &id, &text).await? {
        return refuse(StatusCode::BAD_REQUEST, "a picture in this save is not on this board: send it through the picture route");
    }
    if text.contains("\"blob:") {
        items = serde_json::from_str(&crate::commands::boards::inflate(&st.db, &id, text).await?).map_err(AppError::from)?;
    }
    if oversize_new_picture(current.items.as_ref().unwrap_or(&Value::Null), &items) {
        return refuse(StatusCode::PAYLOAD_TOO_LARGE, "a picture can be at most 4 MB, and a new one goes through the picture route");
    }
    if odd_new_picture(current.items.as_ref().unwrap_or(&Value::Null), &items) {
        return refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE, "a new picture in this save is not a PNG, JPEG, GIF or WebP picture");
    }
    keep_hidden(current.items.as_ref().unwrap_or(&Value::Null), &mut items);
    hold_web_pictures(current.items.as_ref().unwrap_or(&Value::Null), &mut items);
    crate::handover::gate(current.items.as_ref().unwrap_or(&Value::Null), &mut items); // a guest's arrow is a line until the owner connects it
    let mut patch = json!({ "items": items, "baseRev": body.base_rev, "knows": body.knows });
    if let Some(p) = body.pages {
        patch["pages"] = p;
    }
    let b = crate::commands::boards::update(&st.db, &id, &patch).await?;
    crate::commands::boards::announce(&st.app, &id, false, Some(&format!("guest:{}", ctx.guest.id)));
    touch_guest(&st.app, &ctx.chat_id, &ctx.guest, None);
    Ok(Json(json!({ "rev": b.updated_at })).into_response())
}

/// `POST /api/guest/board/cursor {x, y, pg?, sel?}`: where the guest is pointing.
pub async fn board_cursor(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>, Json(body): Json<Value>) -> Result<Response, ApiError> {
    let Some(id) = ctx.board_id.as_deref() else { return Ok(not_a_board()) };
    let Some(c) = cursor_payload(&body) else {
        return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": "a cursor is {x, y, pg?, sel?}" }))).into_response());
    };
    touch_guest(&st.app, &ctx.chat_id, &ctx.guest, None);
    emit_cursor(&st.app, &ctx.chat_id, id, &ctx.guest.id, &ctx.guest.name, "guest", c);
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// What a guest may upload to a board: a picture up to 4 MB. (A PDF is read in the guest's browser; its pages arrive as pictures.)
pub const MAX_GUEST_IMAGE: usize = 4 << 20;

/// The picture's type, from its first bytes (not from what the guest says it is).
pub fn image_mime(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) { Some("image/png") }
    else if b.starts_with(&[0xFF, 0xD8, 0xFF]) { Some("image/jpeg") }
    else if b.starts_with(b"GIF8") { Some("image/gif") }
    else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" { Some("image/webp") }
    else { None }
}

#[derive(Deserialize)]
pub struct UploadQuery {
    pg: Option<String>,
    /// The item's own id when the guest's app already shows it (a joined app: its window merges by `u`).
    u: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
    w: Option<f64>,
    h: Option<f64>,
}

fn refuse(code: StatusCode, why: &str) -> Result<Response, ApiError> {
    Ok((code, Json(json!({ "error": why }))).into_response())
}

/// `POST /api/guest/board/image?pg=&x=&y=&w=&h=`, the picture's bytes as the body: placed on the page as an image item.
/// Pinned to the guest's board; view-only guests are refused; a picture over 4 MB or not a picture is refused.
pub async fn board_image(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>, Query(q): Query<UploadQuery>, body: axum::body::Bytes) -> Result<Response, ApiError> {
    let Some(id) = ctx.board_id.clone() else { return Ok(not_a_board()) };
    if !ctx.guest.can_edit { return refuse(StatusCode::FORBIDDEN, VIEW_ONLY); }
    if body.len() > MAX_GUEST_IMAGE { return refuse(StatusCode::PAYLOAD_TOO_LARGE, "a picture can be at most 4 MB"); }
    let Some(mime) = image_mime(&body) else { return refuse(StatusCode::UNSUPPORTED_MEDIA_TYPE, "that is not a PNG, JPEG, GIF or WebP picture") };
    use base64::Engine;
    let src = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&body));
    let dim = |v: Option<f64>, d: f64| v.filter(|v| v.is_finite()).unwrap_or(d).clamp(8.0, 4000.0);
    let pos = |v: Option<f64>| v.filter(|v| v.is_finite() && v.abs() < 1e7).unwrap_or(0.0);
    let u = q.u.as_deref().filter(|u| (1..=24).contains(&u.len()) && u.chars().all(|c| c.is_ascii_alphanumeric()));
    for _ in 0..6 {
        let b = crate::commands::boards::get(&st.db, &id).await?;
        let mut all: Vec<Value> = b.items.clone().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        if u.is_some_and(|u| all.iter().any(|i| i["u"] == u)) { break; } // sent again, its first answer lost: it is on the board
        let mut it = json!({ "t": "image", "x": pos(q.x), "y": pos(q.y), "w": dim(q.w, 320.0), "h": dim(q.h, 240.0), "src": src });
        if let Some(u) = u { it["u"] = json!(u); }
        let ids = crate::tools::boards::page_ids(&b.pages);
        let at = q.pg.as_deref().and_then(|p| ids.iter().position(|i| i == p)).unwrap_or(0);
        crate::tools::boards::tag_page(std::slice::from_mut(&mut it), &ids, at);
        all.push(it);
        match crate::commands::boards::update(&st.db, &id, &json!({ "items": all, "baseRev": b.updated_at })).await {
            Err(AppError::Conflict(_)) => continue,
            r => { r?; break; }
        }
    }
    crate::commands::boards::announce(&st.app, &id, false, Some(&format!("guest:{}", ctx.guest.id)));
    touch_guest(&st.app, &ctx.chat_id, &ctx.guest, None);
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ─── Guest routes ───────────────────────────────────────────────────────────

/// The chat page runs the app's own files and talks to this app, and that is all: no script of anyone else's, no
/// picture, font or style from elsewhere (it would tell that place the guest's address), no frames.
const GUEST_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self' data:; img-src 'self' data:; connect-src 'self'; \
                         base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// The board page's: the same, but its styles are written in the page itself, and a picture being added is a blob.
const GUEST_BOARD_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self' data:; img-src 'self' data: blob:; \
                               connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

const NOT_OPEN: &str = r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Not shared</title>
<style>:root{color-scheme:light dark}body{max-width:24rem;margin:18vh auto 0;padding:0 1.25rem;font:1rem/1.55 system-ui,sans-serif}h1{font-size:1.3rem;margin:0 0 .4rem}p{margin:0;opacity:.75}</style>
<h1>Nothing is shared here now</h1><p>The host has stopped sharing. Ask them for a new link.</p></html>"#;

type Public = Option<Extension<crate::remote::funnel::PublicListener>>;

/// A guest page of the app's own build, served whatever `apiServeUi` says. Its scripts come from `/assets/`, which is
/// open only while something is shared (`network_asset`, `public_asset`), so without a share it is a plain page that says so.
async fn guest_page(st: ApiState, public: bool, file: &'static str, csp: &'static str) -> Response {
    let open = if public { crate::remote::funnel::any_public() } else { any_active(&st.db).await };
    if !open {
        let head = [(header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'"), (header::CACHE_CONTROL, "no-store")];
        return (StatusCode::NOT_FOUND, head, Html(NOT_OPEN)).into_response();
    }
    let mut res = crate::remote::local::asset(State(st), Default::default(), axum::http::Uri::from_static(file)).await;
    res.headers_mut().insert(header::REFERRER_POLICY, header::HeaderValue::from_static("no-referrer"));
    if res.status().is_success() {
        res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static(csp));
    }
    res
}

/// Is any chat or board shared now?
pub async fn any_active(db: &SqlitePool) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT 1 FROM chat_shares WHERE ended_at IS NULL LIMIT 1").fetch_optional(db).await.ok().flatten().is_some()
}

/// `GET /guest`: a shared chat's page (src/guest/chat.tsx).
pub async fn page(State(st): State<ApiState>, public: Public) -> Response {
    guest_page(st, public.is_some(), "/guest-chat.html", GUEST_CSP).await
}

/// `GET /guest/board`: the shared board's page (it draws with the board's painter).
pub async fn board_page(State(st): State<ApiState>, public: Public) -> Response {
    guest_page(st, public.is_some(), "/guest-board.html", GUEST_BOARD_CSP).await
}

#[derive(Deserialize)]
pub struct JoinBody {
    #[serde(default)]
    code: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    icon: Option<String>,
}

/// `POST /api/guest/join`, unauthenticated like pairing: what keeps it honest
/// is the code (about 60 bits, expiring, replaced on a removal).
pub async fn join_route(State(st): State<ApiState>, public: Option<Extension<crate::remote::funnel::PublicListener>>, Json(body): Json<JoinBody>) -> Result<Response, ApiError> {
    let (token, guest, share) = join(&st.db, &body.code, &body.name, body.icon.as_deref(), public.is_some()).await?;
    touch_guest(&st.app, &share.chat_id, &guest, Some(false));
    Ok((StatusCode::CREATED, Json(json!({ "token": token, "guestId": guest.id, "name": guest.name, "icon": guest.icon, "chatId": share.chat_id, "boardId": share.board_id }))).into_response())
}

/// Every other guest route: a live guest token (a header, or `?token=` as guest
/// pages up to 0.23.14 open the event stream), and the chat not locked since it was shared.
pub async fn guest_mw(State(db): State<SqlitePool>, mut req: axum::extract::Request, next: Next) -> Response {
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
    let public_only = req.extensions().get::<crate::remote::funnel::PublicListener>().is_some();
    let ctx = match let_in(&db, &token, public_only).await {
        Ok(ctx) => ctx,
        Err((code, why)) => return (code, Json(json!({ "error": why }))).into_response(),
    };
    if ctx.guest.last_seen_at.map_or(true, |t| now_ts() - t > 60_000) {
        let _ = sqlx::query("UPDATE chat_guests SET last_seen_at = ?2 WHERE id = ?1").bind(&ctx.guest.id).bind(now_ts()).execute(&db).await;
    }
    req.extensions_mut().insert(ctx);
    next.run(req).await
}

async fn guest_view(db: &SqlitePool, ctx: &GuestCtx, title: &str) -> AppResult<Value> {
    let day = today();
    let spent = spent_today(ctx.guest.spent_day.as_deref(), ctx.guest.spent_micros, &day);
    let together = share_spent(db, &ctx.guest.share_id, &day).await?;
    // Only whether each sum lacks a price, never whose.
    let no_price = unpriced(db, &ctx.guest.share_id, &day).await?;
    Ok(json!({
        "chat": { "id": ctx.chat_id, "title": title },
        "me": { "id": ctx.guest.id, "name": ctx.guest.name, "icon": ctx.guest.icon, "canEdit": ctx.guest.can_edit },
        "boardId": ctx.board_id,
        "spentUsd": spent as f64 / 1e6,
        "capUsd": ctx.cap_micros as f64 / 1e6,
        "togetherUsd": together as f64 / 1e6,
        "capped": over_cap(together, ctx.cap_micros),
        "unpriced": no_price.contains(&ctx.guest.id),
        "togetherUnpriced": !no_price.is_empty(),
        "people": people(&ctx.chat_id),
    }))
}

pub async fn me(State(db): State<SqlitePool>, State(running): State<ActiveStreams>, Extension(ctx): Extension<GuestCtx>) -> Result<Response, ApiError> {
    let title: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1").bind(&ctx.chat_id).fetch_one(&db).await.map_err(AppError::from)?;
    let mut v = guest_view(&db, &ctx, &title).await?;
    v["ownKey"] = json!(own_key_now(&db, &ctx.chat_id, &ctx.guest.id).await.is_some());
    // The page re-reads this after a dropped stream: a missed "done" must not leave it believing the agent is still answering.
    v["busy"] = json!(running.read().await.contains_key(&ctx.chat_id));
    // Only that the chat's token limit stopped it: no count and no limit, which are the host's.
    v["limited"] = json!(crate::commands::messages::resume::limit_stop(&db, &ctx.chat_id).await.0.is_some());
    match key_target(&db, &ctx.chat_id).await {
        Ok((_, name, host)) => v["keyFor"] = json!({ "provider": name, "host": host }),
        Err(why) => v["keyWhy"] = json!(why),
    }
    v["theme"] = guest_theme(&db).await;
    Ok(Json(v).into_response())
}

#[derive(Deserialize)]
pub struct MeBody {
    name: String,
    #[serde(default)]
    icon: Option<String>,
}

/// `PATCH /api/guest/me {name, icon?}`: what I'm called from now on. Messages already sent keep the name they were sent under.
pub async fn set_me(State(st): State<ApiState>, Extension(mut ctx): Extension<GuestCtx>, Json(body): Json<MeBody>) -> Result<Response, ApiError> {
    ctx.guest.name = clean_name(&body.name)?;
    ctx.guest.icon = clean_icon(body.icon.as_deref());
    sqlx::query("UPDATE chat_guests SET name = ?2, icon = ?3 WHERE id = ?1")
        .bind(&ctx.guest.id)
        .bind(&ctx.guest.name)
        .bind(&ctx.guest.icon)
        .execute(&st.db)
        .await
        .map_err(AppError::from)?;
    touch_guest(&st.app, &ctx.chat_id, &ctx.guest, None);
    Ok(Json(json!({ "id": ctx.guest.id, "name": ctx.guest.name, "icon": ctx.guest.icon })).into_response())
}

/// A guest by the name and icon they have now: a stream outlives a change of them.
async fn guest_now(db: &SqlitePool, g: &Guest) -> Guest {
    let row = sqlx::query_as::<_, Guest>(&format!("SELECT {GUEST_COLS} FROM chat_guests WHERE id = ?1")).bind(&g.id).fetch_optional(db).await;
    row.ok().flatten().unwrap_or_else(|| g.clone())
}

/// What of the host's theme a guest's page wears: the mode, the colours, the backdrop and the glass, each only if it
/// is valid. Never the host's own stylesheet, fonts (they come from another site) or anything else a theme holds.
const GUEST_THEME: [&str; 12] = [
    "mode", "accent", "colorsDark", "colorsLight", "backdrop", "backdropFrom", "backdropTo", "backdropAngle", "glassEnabled", "glassStyle",
    "glassStrength", "shadowsEnabled",
];

fn theme_for_guests(stored: Option<&str>) -> Value {
    let mut theme = crate::theme::resolve(stored);
    if let Some(o) = theme.as_object_mut() {
        o.retain(|k, v| {
            let one = serde_json::Map::from_iter([(k.clone(), v.clone())]);
            GUEST_THEME.contains(&k.as_str()) && crate::theme::validate_patch(&one).is_ok()
        });
    }
    theme
}

async fn guest_theme(db: &SqlitePool) -> Value {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'theme'").fetch_optional(db).await.ok().flatten();
    theme_for_guests(raw.as_deref())
}

pub async fn messages(State(db): State<SqlitePool>, Extension(ctx): Extension<GuestCtx>) -> Result<Response, ApiError> {
    let rows = sqlx::query_as::<_, Message>(
        "SELECT id, chat_id, role, content, tool_calls, tool_call_id, NULL AS reasoning, zone_id, active_zone_id, edited, created_at, consult_id, agents_asked, author, author_id, author_icon
           FROM messages WHERE chat_id = ?1 AND zone_id IS NULL AND role IN ('user', 'assistant') ORDER BY created_at ASC",
    )
    .bind(&ctx.chat_id)
    .fetch_all(&db)
    .await
    .map_err(AppError::from)?;
    let mut rows = json!(rows);
    let shown = shown_steps(&db, &ctx).await;
    rows.as_array_mut().into_iter().flatten().for_each(|m| guest_message(m, &shown));
    Ok(Json(rows).into_response())
}

/// A chat message as a guest gets it, read or streamed: the text their page draws. The host's hidden
/// parts (a skill's instructions, an attached file's text), tool arguments and reasoning stay here. `steps` names the
/// tools it used, of those in `shown`: what the live stream already tells (`tool_call_start`), so a later join sees it too.
fn guest_message(m: &mut Value, shown: &HashSet<String>) {
    let calls: Vec<Value> = m["toolCalls"].as_str().and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default();
    m["steps"] = calls.iter().filter_map(|c| c.pointer("/function/name")?.as_str()).filter(|n| shown.contains(*n)).collect();
    m["toolCalls"] = Value::Null;
    m["reasoning"] = Value::Null;
    // What the host's memory holds is nobody else's: not even how many were used.
    if let Some(o) = m.as_object_mut() {
        o.remove("recalledMemories");
    }
    let answer = m["role"] == "assistant";
    if let Some(Value::Array(mut parts)) = m["content"].as_str().and_then(|c| serde_json::from_str(c).ok()) {
        // Plain text that happens to be a JSON list is no list of parts.
        if parts.iter().any(|p| p["type"].is_string()) {
            parts.retain(|p| p["type"] == "text");
            if answer {
                for p in &mut parts {
                    p["text"] = strip_thinking_blocks(p["text"].as_str().unwrap_or_default()).into();
                }
            }
            m["content"] = json!(Value::Array(parts).to_string());
            return;
        }
    }
    if let Some(text) = m["content"].as_str().filter(|_| answer).map(strip_thinking_blocks) {
        m["content"] = text.into();
    }
}

/// The answer being streamed to one guest: its text so far, and how much of what they may see has gone out. Some models
/// think aloud in the answer itself (`<think>`), and that stays here like any other thinking. `None` when the start was
/// not seen (they came in half way, or events were lost), since it may be in the middle of a thought: the page gets that
/// answer whole when it is saved.
#[derive(Default)]
struct Words(Option<(String, usize)>);

impl Words {
    fn pass(&mut self, payload: String) -> Option<String> {
        let Ok(mut v) = serde_json::from_str::<Value>(&payload) else { return Some(payload) };
        match v.pointer("/event/type").and_then(Value::as_str) {
            Some("assistant_start") => self.0 = Some(Default::default()),
            Some("token") => {
                let (text, sent) = self.0.as_mut()?;
                text.push_str(v["event"]["delta"].as_str().unwrap_or_default());
                let may_see = strip_thinking_so_far(text);
                let more = may_see.get(*sent..).filter(|m| !m.is_empty())?.to_string();
                *sent = may_see.len();
                v["event"]["delta"] = more.into();
                return Some(v.to_string());
            }
            _ => {}
        }
        Some(payload)
    }
}

#[derive(Deserialize)]
pub struct SayBody {
    #[serde(default)]
    text: String,
}

/// Why a guest's message can't be sent now, if it can't.
pub fn refuse_send(text: &str, spent_micros: i64, cap_micros: i64, busy: bool, board: bool) -> Option<(StatusCode, String)> {
    let t = text.trim();
    if t.is_empty() {
        return Some((StatusCode::BAD_REQUEST, "type a message first".into()));
    }
    if t.chars().count() > MAX_TEXT {
        return Some((StatusCode::BAD_REQUEST, format!("that message is too long for a shared {} (at most {MAX_TEXT} characters)", shared(board))));
    }
    // `/research`, `/agents compete` and the like start runs with the host's tools.
    if t.starts_with('/') {
        return Some((StatusCode::BAD_REQUEST, "commands starting with / are for the host; write it as a normal message".into()));
    }
    if over_cap(spent_micros, cap_micros) {
        return Some((StatusCode::PAYMENT_REQUIRED, cap_message(cap_micros, board)));
    }
    if busy {
        return Some((StatusCode::CONFLICT, "the agent is still answering; send yours when it's done".into()));
    }
    None
}

/// Chats a guest's turn has been accepted for and not yet finished. `active_streams` only fills once the spawned turn
/// starts, so two guests posting together both passed the busy check (both got 202) and one message was lost.
static ACCEPTED: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);

struct Accepted(String);
impl Accepted {
    fn claim(chat_id: &str) -> Option<Accepted> {
        ACCEPTED.lock().unwrap().get_or_insert_default().insert(chat_id.to_string()).then(|| Accepted(chat_id.to_string()))
    }
}
impl Drop for Accepted {
    fn drop(&mut self) { if let Some(s) = ACCEPTED.lock().unwrap().as_mut() { s.remove(&self.0); } }
}

/// Messages a guest may send in a minute, and pages they may have open at once.
const SAYS_PER_MINUTE: u32 = 20;
const OPEN_PAGES: u32 = 10;

/// Whether a guest has sent more than their share of messages in this `minute`.
fn too_many(guest_id: &str, minute: i64) -> bool {
    static SAID: Mutex<(i64, Option<HashMap<String, u32>>)> = Mutex::new((0, None));
    let mut said = SAID.lock().unwrap();
    if said.0 != minute {
        *said = (minute, None);
    }
    let n = said.1.get_or_insert_default().entry(guest_id.to_string()).or_default();
    *n += 1;
    *n > SAYS_PER_MINUTE
}

/// One open event stream of a guest's, counted while it is held.
struct OpenPage(String);
static OPEN: std::sync::LazyLock<Mutex<HashMap<String, u32>>> = std::sync::LazyLock::new(Default::default);
impl OpenPage {
    fn claim(guest_id: &str) -> Option<OpenPage> {
        let mut open = OPEN.lock().unwrap();
        let n = open.entry(guest_id.to_string()).or_default();
        (*n < OPEN_PAGES).then(|| {
            *n += 1;
            OpenPage(guest_id.to_string())
        })
    }
}
impl Drop for OpenPage {
    fn drop(&mut self) {
        let mut open = OPEN.lock().unwrap();
        if let Some(n) = open.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                open.remove(&self.0);
            }
        }
    }
}

pub async fn say(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>, Json(body): Json<SayBody>) -> Result<Response, ApiError> {
    let spent = share_spent(&st.db, &ctx.guest.share_id, &today()).await?;
    let claim = Accepted::claim(&ctx.chat_id);
    let busy = claim.is_none() || st.active_streams.read().await.contains_key(&ctx.chat_id);
    if !ctx.guest.can_edit {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": VIEW_ONLY }))).into_response());
    }
    if too_many(&ctx.guest.id, now_ts() / 60_000) {
        return Ok((StatusCode::TOO_MANY_REQUESTS, Json(json!({ "error": "that's a lot of messages at once: wait a minute, then send it again" }))).into_response());
    }
    // On their own key the host's cap doesn't apply (`charge` books nothing on it).
    let own_key = own_key_now(&st.db, &ctx.chat_id, &ctx.guest.id).await;
    let cap = if own_key.is_some() { i64::MAX } else { ctx.cap_micros };
    if let Some((code, why)) = refuse_send(&body.text, spent, cap, busy, ctx.board_id.is_some()) {
        return Ok((code, Json(json!({ "error": why }))).into_response());
    }
    touch_guest(&st.app, &ctx.chat_id, &ctx.guest, Some(false));
    let engine = st.engine();
    let sink = StreamSink::tauri(st.app.clone());
    let ov = TurnOverride {
        guest: Some(GuestRef { id: ctx.guest.id.clone(), name: ctx.guest.name.clone(), icon: ctx.guest.icon.clone(), own_key }),
        ..TurnOverride::default()
    };
    let chat_id = ctx.chat_id.clone();
    let guest_id = ctx.guest.id.clone();
    let mut parts = vec![InputPart::Text { text: body.text.trim().to_string() }];
    // Asked from a shared board: the agent reads the board as it is now, before the question (it has no board tools here).
    if let Some(b) = ctx.board_id.as_deref() {
        if let Ok(board) = crate::commands::boards::get(&st.db, b).await {
            parts.insert(0, InputPart::HiddenText { text: crate::handover::board_material(&crate::tools::boards::read_text_for(&chat_id, &board)) });
        }
    }
    tokio::spawn(async move {
        let _claim = claim; // held until the turn ends
        let turn = run_send_entry(&engine, &sink, &chat_id, parts, ov);
        tokio::pin!(turn);
        // Once the guest may no longer read the chat (removed, sharing stopped, locked), their turn stops too; not a turn
        // of the host's that was waiting behind it.
        let ended = loop {
            tokio::select! {
                done = &mut turn => break done,
                _ = tokio::time::sleep(std::time::Duration::from_secs(2)) => {
                    if turn_guest(&chat_id).as_deref() == Some(guest_id.as_str()) && !still_in(&engine.db, &ctx).await {
                        if let Some(stop) = engine.active_streams.read().await.get(&chat_id) {
                            stop.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                }
            }
        };
        if let Err(e) = ended {
            let mut e = e.to_string();
            scrub_key_of(&guest_id, &mut e);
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
    touch_guest(&st.app, &ctx.chat_id, &ctx.guest, Some(body.typing));
    StatusCode::NO_CONTENT
}

/// The stream events the guest pages draw (src/guest/chat.tsx, src/lib/hostAsk.ts). Everything else about the
/// host's turn stays here: their queued and held messages, approvals, questions, tool results.
const GUEST_STREAM: [&str; 9] =
    ["user_message_saved", "assistant_start", "token", "tool_call_start", "assistant_saved", "answer_removed", "done", "cancelled", "error"];

/// Is this bus event about the guest's chat? Only its own turn, title and room.
fn for_chat(name: &str, payload: &str, chat_id: &str, board_id: Option<&str>) -> bool {
    let v = serde_json::from_str::<Value>(payload).ok();
    let field = |k: &str| v.as_ref().and_then(|v| v.get(k)).and_then(Value::as_str);
    match name {
        "stream" => {
            field("chatId") == Some(chat_id)
                && field("perspectiveZoneId").is_none()
                && v.as_ref().and_then(|v| v.pointer("/event/type")).and_then(Value::as_str).is_some_and(|t| GUEST_STREAM.contains(&t))
        }
        "share-presence" | "chat-title-updated" | "board-cursor" => field("chatId") == Some(chat_id),
        // A shared board's own saves, by anyone; never another board's.
        "boards-changed" => board_id.is_some() && field("id") == board_id,
        _ => false,
    }
}

/// An event's payload as it goes to the guest; none for a step they are not told of.
fn guest_payload(payload: String, shown: &HashSet<String>) -> Option<String> {
    match serde_json::from_str::<Value>(&payload) {
        Ok(mut v) if v.pointer("/event/message/content").is_some() => {
            guest_message(&mut v["event"]["message"], shown);
            Some(v.to_string())
        }
        // A provider's error can name the host's account, address or files: the guest only learns that it failed.
        // What became of a guest's own key, and that the share's day is spent, is for them to know.
        Ok(mut v) if v.pointer("/event/type").is_some_and(|t| t == "error") => {
            let say = v.pointer("/event/message").and_then(Value::as_str).filter(|m| m.ends_with(KEY_HINT) || m.ends_with(CAP_HINT)).unwrap_or_default().to_string();
            v["event"] = json!({ "type": "error", "message": say });
            Some(v.to_string())
        }
        Ok(v) if v.pointer("/event/type").is_some_and(|t| t == "tool_call_start") => {
            v.pointer("/event/name").and_then(Value::as_str).is_some_and(|n| shown.contains(n)).then_some(payload)
        }
        _ => Some(payload),
    }
}

#[derive(Deserialize)]
pub struct EventsQuery {
    #[allow(dead_code)]
    token: Option<String>,
}

/// `GET /api/guest/events`: the guest's chat live, and who's here. The guest
/// is "here" while it is open; it ends when they are removed or sharing stops.
pub async fn events(State(st): State<ApiState>, Extension(ctx): Extension<GuestCtx>, Query(_q): Query<EventsQuery>) -> Response {
    struct Leave(AppHandle, String, String);
    impl Drop for Leave {
        fn drop(&mut self) {
            leave(&self.0, &self.1, &self.2);
        }
    }
    let Some(open) = OpenPage::claim(&ctx.guest.id) else {
        return (StatusCode::TOO_MANY_REQUESTS, Json(json!({ "error": "this chat is open in too many tabs: close one" }))).into_response();
    };
    let rx = st.events.subscribe();
    let here = Leave(st.app.clone(), ctx.chat_id.clone(), ctx.guest.id.clone());
    touch_guest(&st.app, &ctx.chat_id, &ctx.guest, None);
    let shown = shown_steps(&st.db, &ctx).await;
    guest_stream(st.db, ctx, rx, shown, move |g| {
        let _held = &open; // counted until the stream ends
        touch_guest(&here.0, &here.1, g, None)
    })
}

/// What of the app's events goes to one guest. Each is sent only if they may still read the chat at that moment, so
/// nothing follows the end of a share, a lock or a deletion, however the end was made. `here` is told every few seconds.
fn guest_stream(db: SqlitePool, ctx: GuestCtx, mut rx: tokio::sync::broadcast::Receiver<crate::api::events::BusEvent>, shown: HashSet<String>, here: impl Fn(&Guest) + Send + 'static) -> Response {
    let mut words = Words::default();
    let mut deleted = DELETED.subscribe();
    let mut rewritten = REWRITTEN.subscribe();
    let stream = async_stream::stream! {
        yield Ok::<Event, std::convert::Infallible>(Event::default().event("ready").data(json!({ "people": people(&ctx.chat_id) }).to_string()));
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(5));
        // Windows counts sleep: without this, waking runs one tick for every five seconds slept.
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                ev = rx.recv() => match ev {
                    Ok(ev) => {
                        // The host changed how the app looks: the page follows.
                        let theme = ev.name == "settings-updated" && serde_json::from_str::<Value>(&ev.payload).is_ok_and(|v| v["key"] == "theme");
                        let theirs = for_chat(ev.name, &ev.payload, &ctx.chat_id, ctx.board_id.as_deref());
                        // Locking emits chats-changed: the guest must be out at once, not at the next tick.
                        if (theirs || theme || ev.name == "chats-changed") && !still_in(&db, &ctx).await {
                            yield Ok(Event::default().event("ended").data("{}"));
                            break;
                        }
                        if theme {
                            yield Ok(Event::default().event("theme").data(guest_theme(&db).await.to_string()));
                        }
                        if theirs {
                            if let Some(p) = words.pass(ev.payload).and_then(|p| guest_payload(p, &shown)) {
                                yield Ok(Event::default().event(ev.name).data(p));
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        words = Words::default();
                        yield Ok(Event::default().event("lagged").data(json!({ "missed": n }).to_string()));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
                Ok(()) = deleted.changed() => {
                    if !still_in(&db, &ctx).await {
                        yield Ok(Event::default().event("ended").data("{}"));
                        break;
                    }
                }
                // Fallen behind counts as theirs. The page reads everything again, as after any gap.
                id = rewritten.recv() => if id.map_or(true, |id| id == ctx.chat_id) {
                    yield Ok(Event::default().event("lagged").data("{}"));
                },
                _ = tick.tick() => {
                    if !still_in(&db, &ctx).await {
                        yield Ok(Event::default().event("ended").data("{}"));
                        break;
                    }
                    // Keeps the guest "here" while the page is open.
                    let who = guest_now(&db, &ctx.guest).await;
                    here(&who);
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
        for bad in ["run_command", "execute_code", "read", "write", "edit", "glob", "grep", "save_memory", "read_memory", "board_read", "app_read", "app_control", "browser_open", "browser_show", "smart_fetch", "gmail_create_draft", "github_comment", "github_add_label", "gmail_read_message"] {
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
        let first = Accepted::claim("c-claim");
        assert!(first.is_some() && Accepted::claim("c-claim").is_none(), "a second guest message waits while one is accepted");
        drop(first);
        assert!(Accepted::claim("c-claim").is_some(), "free again when the turn ends");
        assert!(refuse_send("hi", 0, 1_000_000, false, false).is_none());
        let (code, why) = refuse_send("hi", 1_000_000, 1_000_000, false, false).unwrap();
        assert_eq!(code, StatusCode::PAYMENT_REQUIRED);
        assert!(why.starts_with("This shared chat has reached today's limit of $1.00"), "{why}");
        let (_, why) = refuse_send("hi", 1_000_000, 1_000_000, false, true).unwrap();
        assert!(why.starts_with("This shared board has reached today's limit of $1.00") && why.ends_with(CAP_HINT), "{why}");
        assert_eq!(refuse_send("/agents compete do it", 0, 1_000_000, false, false).unwrap().0, StatusCode::BAD_REQUEST);
        assert_eq!(refuse_send("  ", 0, 1_000_000, false, false).unwrap().0, StatusCode::BAD_REQUEST);
        assert_eq!(refuse_send("hi", 0, 1_000_000, true, false).unwrap().0, StatusCode::CONFLICT);
        assert_eq!(refuse_send(&"x".repeat(MAX_TEXT + 1), 0, 1_000_000, false, false).unwrap().0, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn charging_adds_up_within_a_day_and_starts_again_the_next() {
        let db = db().await;
        let share = start(&db, "c", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &share.code, "Sam", None, false).await.unwrap();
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
    async fn a_guest_page_is_told_which_sums_lack_a_price_and_only_for_that_day() {
        let db = db().await;
        let share = start(&db, "c", Some(1.0), None).await.unwrap();
        let (token, a, _) = join(&db, &share.code, "A \"na\".b", None, false).await.unwrap();
        let (_, b, _) = join(&db, &share.code, "Bo", None, false).await.unwrap();
        add_spend(&db, &a.id, 0, &today()).await.unwrap();
        add_spend(&db, &b.id, 0, &today()).await.unwrap();
        note_unpriced(&db, &b.id, "2026-01-01").await.unwrap();
        let ctx = authenticate(&db, &token).await.unwrap();
        let v = guest_view(&db, &ctx, "t").await.unwrap();
        assert_eq!((v["unpriced"].as_bool(), v["togetherUnpriced"].as_bool()), (Some(false), Some(false)));
        assert_eq!(status(&db, "c").await.unwrap()["unpriced"], false);
        note_unpriced(&db, &b.id, &today()).await.unwrap();
        let v = guest_view(&db, &ctx, "t").await.unwrap();
        assert_eq!((v["unpriced"].as_bool(), v["togetherUnpriced"].as_bool()), (Some(false), Some(true)));
        assert_eq!(status(&db, "c").await.unwrap()["unpriced"], true, "the host's own panel says it of the sum too");
        note_unpriced(&db, &a.id, &today()).await.unwrap();
        assert_eq!(unpriced(&db, &share.id, &today()).await.unwrap().len(), 2, "one guest's note keeps another's");
        // Days gone by are dropped; a note written just after midnight is not, by a request from just before it.
        note_unpriced(&db, &b.id, "2999-01-01").await.unwrap();
        note_unpriced(&db, &a.id, "2998-12-31").await.unwrap();
        let kept: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'guestUnpriced'").fetch_one(&db).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), json!({ &a.id: "2998-12-31", &b.id: "2999-01-01" }));
        note_unpriced(&db, "x", "2999-01-01").await.unwrap();
        let kept: String = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'guestUnpriced'").fetch_one(&db).await.unwrap();
        assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), json!({ "x": "2999-01-01", &b.id: "2999-01-01" }));
    }

    #[tokio::test]
    async fn a_model_on_the_hosts_own_computer_is_free_for_guests() {
        let db = db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-home', 't', 0, 0)").execute(&db).await.unwrap();
        for (id, url) in [("home", "http://127.0.0.1:1234/v1"), ("lan", "http://192.168.1.20:8000/v1"), ("away", "https://api.example.com/v1")] {
            sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES (?1, ?1, ?2, 0)").bind(id).bind(url).execute(&db).await.unwrap();
        }
        let share = start(&db, "c-home", Some(1.0), None).await.unwrap();
        let (token, g, _) = join(&db, &share.code, "Sam", None, false).await.unwrap();
        let ctx = authenticate(&db, &token).await.unwrap();
        let _turn = GuestTurn::enter("c-home", Some(&GuestRef { id: g.id.clone(), name: g.name.clone(), icon: None, own_key: None }));
        for (provider, unpriced) in [("home", false), ("lan", false), ("away", true)] {
            charge(&db, "c-home", provider, "m", 10, 0, (0, 0), 10, None).await;
            let v = guest_view(&db, &ctx, "t").await.unwrap();
            assert_eq!((v["spentUsd"].as_f64(), v["unpriced"].as_bool()), (Some(0.0), Some(unpriced)), "{provider}");
        }
    }

    #[tokio::test]
    async fn one_daily_limit_holds_for_the_whole_share_however_often_a_guest_joins() {
        let db = db().await;
        let share = start(&db, "c", Some(1.0), None).await.unwrap();
        let (_, a, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        add_spend(&db, &a.id, 600_000, &today()).await.unwrap();
        let code = remove_guest(&db, "c", &a.id).await.unwrap().code;
        let (_, b, _) = join(&db, &code, "Ana", None, false).await.unwrap();
        assert_eq!(share_spent(&db, &b.share_id, &today()).await.unwrap(), 600_000, "a new name is no fresh allowance");
        add_spend(&db, &b.id, 400_000, &today()).await.unwrap();
        let (_, c, _) = join(&db, &code, "Cas", None, false).await.unwrap();
        let spent = share_spent(&db, &c.share_id, &today()).await.unwrap();
        assert_eq!(refuse_send("hi", spent, share.daily_cap_micros, false, false).unwrap().0, StatusCode::PAYMENT_REQUIRED);
        assert_eq!(share_spent(&db, &c.share_id, "2000-01-01").await.unwrap(), 0, "each day starts afresh");
        let host = status(&db, "c").await.unwrap();
        assert_eq!((host["spentUsd"].as_f64(), host["capped"].as_bool()), (Some(1.0), Some(true)));
    }

    /// One question can take hundreds of steps, so the limit is asked at each.
    #[tokio::test]
    async fn a_guests_running_turn_stops_at_the_limit_and_the_guest_is_told_why() {
        let db = db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-cap', 't', 0, 0)").execute(&db).await.unwrap();
        let share = start(&db, "c-cap", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        let mut who = GuestRef { id: g.id.clone(), name: g.name.clone(), icon: None, own_key: None };
        let turn = GuestTurn::enter("c-cap", Some(&who));
        charge(&db, "c-cap", "p", "m", 0, 0, (0, 0), 0, Some(0.99)).await;
        assert_eq!(turn_over_cap(&db, "c-cap").await, None, "there is still some left");
        charge(&db, "c-cap", "p", "m", 0, 0, (0, 0), 0, Some(0.01)).await;
        let why = turn_over_cap(&db, "c-cap").await.expect("the next step is not taken");
        let sent = guest_payload(json!({ "chatId": "c-cap", "event": { "type": "error", "message": why } }).to_string(), &HashSet::new()).unwrap();
        assert!(sent.contains("today's limit of $1.00"), "{sent}");
        drop(turn);
        assert_eq!(turn_over_cap(&db, "c-cap").await, None, "the host's own turn goes on");
        who.own_key = Some("p".into());
        let _turn = GuestTurn::enter("c-cap", Some(&who));
        assert_eq!(turn_over_cap(&db, "c-cap").await, None, "and so does one the guest pays");
    }

    #[tokio::test]
    async fn an_old_guests_question_answered_again_counts_toward_the_share_in_force_now() {
        let db = db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-old', 't', 0, 0)").execute(&db).await.unwrap();
        let first = start(&db, "c-old", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &first.code, "Ana", None, false).await.unwrap();
        end(&db, "c-old").await.unwrap();
        let now = start(&db, "c-old", Some(1.0), None).await.unwrap();
        // One with an id from the share before, one from before ids were kept.
        for (n, id) in [(1, Some(g.id.clone())), (2, None)] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, author, author_id, created_at) VALUES (?1, 'c-old', 'user', '[]', 'Ana', ?2, ?1)")
                .bind(n).bind(id).execute(&db).await.unwrap();
            let who = asked_again(&db, "c-old").await.unwrap().unwrap();
            let _turn = GuestTurn::enter("c-old", Some(&who));
            for _ in 0..2 {
                charge(&db, "c-old", "p", "m", 0, 0, (0, 0), 0, Some(0.25)).await;
            }
            assert_eq!(share_spent(&db, &now.id, &today()).await.unwrap(), n * 500_000);
        }
        assert!(asked_again(&db, "c-old").await.is_err(), "and so the limit holds");
        assert!(guests(&db, &now.id).await.unwrap().is_empty(), "nobody has joined this share");
        assert_eq!(share_spent(&db, &first.id, &today()).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn a_guests_reply_cut_off_before_its_usage_came_still_counts() {
        use crate::llm::{tokens::{record_request, RequestMeasure}, types::Usage};
        let db = db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-cut', 't', 0, 0)").execute(&db).await.unwrap();
        let share = start(&db, "c-cut", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        let spent = || async { share_spent(&db, &share.id, &today()).await.unwrap() };
        let _turn = GuestTurn::enter("c-cut", Some(&GuestRef { id: g.id.clone(), name: g.name.clone(), icon: None, own_key: None }));
        let cut = RequestMeasure { input_tokens: 1000, output_tokens: 1000, ..Default::default() };
        // The provider says what it charges: here 0.10 for 1000 tokens, once.
        let whole = Usage { prompt_tokens: 900, completion_tokens: 100, cost: Some(0.1), ..Default::default() };
        record_request(&db, "c-cut", "p", "says", &cut, Some(&whole)).await;
        assert_eq!(spent().await, 100_000);
        record_request(&db, "c-cut", "p", "says", &cut, None).await;
        assert_eq!(spent().await, 300_000, "2000 tokens at what the model usually costs");
        // The host has set the price: what was written before the cut is priced as output.
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"modelPrices\":{\"set\":{\"input\":10,\"output\":100}}}')").execute(&db).await.unwrap();
        record_request(&db, "c-cut", "p", "set", &cut, None).await;
        assert_eq!(spent().await, 300_000 + 10_000 + 100_000);
    }

    /// Recalled before the chat was shared, say: a guest reading it, or the board's chat, is not told.
    #[tokio::test]
    async fn a_guest_reading_a_chat_is_not_told_which_memories_an_answer_used() {
        let db = db().await;
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at, recalled_memories) VALUES ('a', 'c', 'assistant', '[]', 1, '[\"mem1\"]')").execute(&db).await.unwrap();
        let share = start(&db, "c", Some(1.0), None).await.unwrap();
        let (token, _, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        let ctx = authenticate(&db, &token).await.unwrap();
        let got = messages(State(db.clone()), Extension(ctx)).await.unwrap_or_else(|_| panic!("read"));
        let body = axum::body::to_bytes(got.into_body(), 100_000).await.unwrap();
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("\"id\":\"a\"") && !body.contains("mem1") && !body.contains("recalledMemories"), "{body}");
    }

    #[tokio::test]
    async fn what_the_host_adds_to_a_guests_answer_leaves_the_question_the_guests() {
        let db = db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-steer', 't', 0, 0)").execute(&db).await.unwrap();
        let share = start(&db, "c-steer", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        let said = |id: &'static str, at: i64, guest: Option<String>| {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, author, author_id, created_at) VALUES (?1, 'c-steer', 'user', '[]', ?2, ?3, ?4)")
                .bind(id).bind(guest.as_ref().map(|_| "Ana")).bind(guest).bind(at).execute(&db)
        };
        said("m1", 1, Some(g.id.clone())).await.unwrap();
        let turn = GuestTurn::enter("c-steer", asked_again(&db, "c-steer").await.unwrap().as_ref());
        said("m2", 2, None).await.unwrap();
        note_steer(&db, "c-steer", "m2").await;
        drop(turn);
        assert_eq!(asked_again(&db, "c-steer").await.unwrap().unwrap().id, g.id, "answered again, it is still Ana's question");
        said("m3", 3, None).await.unwrap();
        note_steer(&db, "c-steer", "m3").await; // into a turn of the host's own
        assert!(asked_again(&db, "c-steer").await.unwrap().is_none());
        // A note that names no message says nothing about the others.
        sqlx::query("DELETE FROM messages WHERE id = 'm3'").execute(&db).await.unwrap();
        crate::events::record(&db, "c-steer", None, None, "guest_steer", "", None).await;
        assert_eq!(asked_again(&db, "c-steer").await.unwrap().expect("still Ana's").id, g.id);
        // Edited, it is a question of the host's own from then on.
        sqlx::query("UPDATE messages SET edited = 1 WHERE id = 'm2'").execute(&db).await.unwrap();
        assert!(asked_again(&db, "c-steer").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn answering_a_guests_question_again_is_the_guests_turn_and_counts_toward_the_limit() {
        let db = db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-again', 't', 0, 0)").execute(&db).await.unwrap();
        let share = start(&db, "c-again", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        let said = |id: &'static str, at: i64, guest: Option<String>| {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, author, author_id, created_at) VALUES (?1, 'c-again', 'user', '[]', ?2, ?3, ?4)")
                .bind(id).bind(guest.as_ref().map(|_| "Ana")).bind(guest).bind(at).execute(&db)
        };
        said("m1", 1, None).await.unwrap();
        assert!(asked_again(&db, "c-again").await.unwrap().is_none(), "the host's own question");
        said("m2", 2, Some(g.id.clone())).await.unwrap();
        remove_guest(&db, "c-again", &g.id).await.unwrap();
        let who = asked_again(&db, "c-again").await.unwrap().expect("a removed guest's question is still a guest's");
        assert_eq!((who.id.as_str(), who.name.as_str(), who.own_key.as_deref()), (g.id.as_str(), "Ana", None));
        let turn = GuestTurn::enter("c-again", Some(&who));
        charge(&db, "c-again", "p", "m", 0, 0, (0, 0), 0, Some(1.0)).await;
        drop(turn);
        assert_eq!(asked_again(&db, "c-again").await.unwrap_err().to_string(), cap_message(1_000_000, false));
        said("m3", 3, None).await.unwrap();
        assert!(asked_again(&db, "c-again").await.unwrap().is_none(), "the limit is the guests', not the host's");
        end(&db, "c-again").await.unwrap();
        sqlx::query("DELETE FROM messages WHERE id = 'm3'").execute(&db).await.unwrap();
        assert_eq!(asked_again(&db, "c-again").await.unwrap().expect("sharing stopped: still a guest's question, with no limit left to hold it").id, g.id);
    }

    #[test]
    fn a_web_picture_from_a_guest_waits_for_the_host_and_the_mark_cannot_be_taken_off() {
        let web = |u: &str, at: &str| json!({ "t": "image", "u": u, "x": 0, "y": 0, "w": 9, "h": 9, "src": at });
        let current = json!([web("mine", "https://a.example/1.png")]);
        let save = |current: &Value, mut items: Vec<Value>| {
            keep_hidden(current, &mut items);
            hold_web_pictures(current, &mut items);
            Value::Array(items)
        };
        let saved = save(&current, vec![web("mine", "https://a.example/1.png"), web("new", "https://b.example/2.png"), web("local", "http://127.0.0.1:1/x"), web("file", "data:image/png;base64,AA")]);
        let marks: Vec<bool> = saved.as_array().unwrap().iter().map(|i| i["ask"] == true).collect();
        assert_eq!(marks, [false, true, true, false]);
        let mut again = web("new", "https://b.example/2.png");
        again["ask"] = json!(false);
        assert_eq!(save(&saved, vec![again])[0]["ask"], true, "kept through the guest's next save");
        assert_eq!(save(&current, vec![web("mine", "https://b.example/3.png")])[0]["ask"], true, "the host's picture pointed elsewhere");
        let mut words = web("new", "https://b.example/2.png");
        words["t"] = json!("text");
        let as_words = save(&saved, vec![words]);
        assert_eq!(save(&as_words, vec![web("new", "https://b.example/2.png")])[0]["ask"], true, "saved as another kind first");
    }

    #[test]
    fn a_guest_sends_so_many_messages_a_minute_and_opens_so_many_pages() {
        assert!((0..SAYS_PER_MINUTE).all(|_| !too_many("busy", 5)) && too_many("busy", 5));
        assert!(!too_many("calm", 5) && !too_many("busy", 6), "each guest for themselves, each minute afresh");
        let mut open: Vec<_> = (0..OPEN_PAGES).map(|_| OpenPage::claim("tabs").unwrap()).collect();
        assert!(OpenPage::claim("tabs").is_none());
        open.pop();
        assert!(OpenPage::claim("tabs").is_some());
    }

    #[tokio::test]
    async fn charge_counts_only_while_a_guests_turn_is_held() {
        let db = db().await;
        let share = start(&db, "c", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &share.code, "Sam", None, false).await.unwrap();
        charge(&db, "c", "p", "m", 10, 0, (0, 0), 10, Some(0.25)).await;
        assert_eq!(guests(&db, &share.id).await.unwrap()[0].spent_micros, 0, "the host's own turn");
        let turn = GuestTurn::enter("c", Some(&GuestRef { id: g.id.clone(), name: g.name.clone(), icon: None, own_key: None }));
        charge(&db, "c", "p", "m", 10, 0, (0, 0), 10, Some(0.25)).await;
        drop(turn);
        charge(&db, "c", "p", "m", 10, 0, (0, 0), 10, Some(0.25)).await;
        assert_eq!(guests(&db, &share.id).await.unwrap()[0].spent_micros, 250_000);
    }

    #[tokio::test]
    async fn a_guests_own_key_goes_only_to_its_provider_skips_the_cap_and_is_forgotten() {
        assert!(valid_key("sk-abc").is_err() && valid_key("sk-has space-123").is_err() && valid_key(&"k".repeat(600)).is_err());
        assert_eq!(valid_key("  sk-proj-0123456789 ").unwrap(), "sk-proj-0123456789");
        assert_eq!(key_host("https://api.openai.com/v1").unwrap(), "api.openai.com");
        assert_eq!(key_host("http://127.0.0.1:8801/v1").unwrap(), "127.0.0.1");
        assert!(key_host("http://192.168.1.3:8000/v1").is_err(), "plain http on the network");
        assert!(key_host("cli://claude").is_err());

        let db = db().await;
        sqlx::query("INSERT INTO providers (id, name, base_url, api_key, default_model, created_at) VALUES ('p', 'Mock', 'http://127.0.0.1:8801/v1', 'host-key', 'm', 0)")
            .execute(&db).await.unwrap();
        let (provider, name, host) = key_target(&db, "other").await.unwrap();
        assert_eq!((provider.id.as_str(), name.as_str(), host.as_str()), ("p", "Mock", "127.0.0.1"));
        sqlx::query("UPDATE chats SET smart_routing = 1 WHERE id = 'c'").execute(&db).await.unwrap();
        assert!(key_target(&db, "c").await.is_err(), "a Smart chat may pick another provider next time");
        let share = start(&db, "other", Some(1.0), None).await.unwrap();
        let (_, g, _) = join(&db, &share.code, "Kim", None, false).await.unwrap();
        assert!(join(&db, &share.code, "Web", None, true).await.is_err(), "a network-only share's code doesn't work on the public link");
        let mut other = provider.clone();
        other.id = "q".into();
        let mut moved = provider.clone();
        moved.base_url = "https://elsewhere.example/v1".into();

        assert_eq!(own_key_now(&db, "other", &g.id).await, None);
        GUEST_KEYS.lock().unwrap().insert(g.id.clone(), GuestKey { provider_id: "p".into(), base_url: provider.base_url.clone(), key: "sk-guest-secret-1".into() });
        let own_key = own_key_now(&db, "other", &g.id).await;
        assert_eq!(own_key.as_deref(), Some("p"));
        let key = |p| key_for("other", p).unwrap();
        assert_eq!(key(&provider).as_deref(), Some("host-key"), "outside the guest's turn");
        let mut who = GuestRef { id: g.id.clone(), name: g.name.clone(), icon: None, own_key: None };
        let turn = GuestTurn::enter("other", Some(&who));
        assert_eq!(key(&provider).as_deref(), Some("host-key"), "a turn the limit counts is the host's to pay");
        drop(turn);
        who.own_key = own_key;
        let turn = GuestTurn::enter("other", Some(&who));
        assert_eq!(key(&provider).as_deref(), Some("sk-guest-secret-1"));
        for elsewhere in [&other, &moved] {
            let why = key_for("other", elsewhere).unwrap_err().to_string(); // another provider, or the same one moved: neither key goes to it
            assert!(why.starts_with("Kim's own API key isn't for the provider this chat uses now.") && !why.contains("host-key"), "{why}");
            let sent = guest_payload(json!({ "chatId": "other", "event": { "type": "error", "message": why } }).to_string(), &HashSet::new()).unwrap();
            assert!(sent.contains("Kim's own API key"), "the guest is told: {sent}");
        }
        charge(&db, "other", "p", "m", 10, 0, (0, 0), 10, Some(0.5)).await;
        assert_eq!(guests(&db, &share.id).await.unwrap()[0].spent_micros, 0, "their own key: the host isn't charged");
        charge(&db, "other", "q", "m", 10, 0, (0, 0), 10, Some(0.5)).await;
        assert_eq!(guests(&db, &share.id).await.unwrap()[0].spent_micros, 500_000, "anything on the host's key counts");
        let mut err = "401: Incorrect API key provided: sk-guest-secret-1".to_string();
        scrub_key("other", &mut err);
        assert_eq!(err, "401: Incorrect API key provided: [your key]");
        drop(turn);
        sqlx::query("UPDATE providers SET base_url = 'http://127.0.0.1:9999/v1' WHERE id = 'p'").execute(&db).await.unwrap();
        assert_eq!(own_key_now(&db, "other", &g.id).await, None, "the chat runs elsewhere now: the host pays again, and the limit counts");

        let kept = |id: &str| GUEST_KEYS.lock().unwrap().contains_key(id);
        remove_guest(&db, "other", &g.id).await.unwrap();
        assert!(!kept(&g.id), "removed: forgotten");
        let again = active(&db, "other").await.unwrap().unwrap();
        let (_, h, _) = join(&db, &again.code, "Lee", None, false).await.unwrap();
        GUEST_KEYS.lock().unwrap().insert(h.id.clone(), GuestKey { provider_id: "p".into(), base_url: provider.base_url.clone(), key: "sk-guest-secret-2".into() });
        end(&db, "other").await.unwrap();
        assert!(!kept(&h.id), "sharing stopped: forgotten");
    }

    #[tokio::test]
    async fn a_guest_token_reaches_only_its_chat_and_dies_on_removal_or_end() {
        let db = db().await;
        let share = start(&db, "c", None, None).await.unwrap();
        assert_eq!(share.daily_cap_micros, 1_000_000, "the default cap");
        let (token, g, _) = join(&db, &share.code.to_lowercase().replace('-', " "), " Sam ", None, false).await.unwrap();
        assert_eq!(g.name, "Sam");
        let ctx = authenticate(&db, &token).await.unwrap();
        assert_eq!(ctx.chat_id, "c");
        // Not a device token: the app's own auth never accepts it.
        assert!(crate::remote::devices::authenticate(&db, &token).await.is_none());
        assert!(authenticate(&db, "forged").await.is_none());

        let (token2, g2, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        let after = remove_guest(&db, "c", &g.id).await.unwrap();
        assert!(authenticate(&db, &token).await.is_none(), "removed");
        assert!(authenticate(&db, &token2).await.is_some(), "the other guest stays");
        assert_ne!(after.code, share.code, "the removed guest's link is dead");
        assert!(join(&db, &share.code, "Sam again", None, false).await.is_err());
        assert!(guest_live(&db, &g2.id).await);

        end(&db, "c").await.unwrap();
        assert!(authenticate(&db, &token2).await.is_none(), "sharing stopped");
        assert!(join(&db, &after.code, "Late", None, false).await.is_err());
        assert!(!is_shared(&db, "c").await);
    }

    #[tokio::test]
    async fn an_agent_never_raises_a_guests_cap() {
        let db = db().await;
        assert!(agent_cap(&db, "c", Some(1.0)).await.is_ok() && agent_cap(&db, "c", Some(1.5)).await.is_err(), "the default, before a share");
        start(&db, "c", Some(3.0), None).await.unwrap();
        assert!(agent_cap(&db, "c", Some(3.0)).await.is_ok() && agent_cap(&db, "c", None).await.is_ok());
        assert!(agent_cap(&db, "c", Some(3.01)).await.unwrap_err().to_string().contains("$3 a day"));
    }

    #[tokio::test]
    async fn a_new_code_for_an_expired_link_works() {
        let db = db().await;
        start(&db, "c", None, Some(1)).await.unwrap();
        sqlx::query("UPDATE chat_shares SET expires_at = 1").execute(&db).await.unwrap();
        let fresh = update(&db, "c", None, None, true).await.unwrap();
        assert!(join(&db, &fresh.code, "Sam", None, false).await.is_ok(), "{}", fresh.expires_at);
        // A live link's time is left alone.
        assert_eq!(update(&db, "c", None, None, true).await.unwrap().expires_at, fresh.expires_at);
    }

    #[tokio::test]
    async fn removing_a_guest_from_a_lapsed_link_leaves_it_lapsed() {
        let db = db().await;
        let share = start(&db, "c", None, Some(1)).await.unwrap();
        let (_, guest, _) = join(&db, &share.code, "Sam", None, false).await.unwrap();
        sqlx::query("UPDATE chat_shares SET expires_at = 1").execute(&db).await.unwrap();
        let after = remove_guest(&db, "c", &guest.id).await.unwrap();
        assert_ne!(after.code, share.code);
        assert_eq!(after.expires_at, 1, "only New link gives the link time again");
        assert!(join(&db, &after.code, "Ana", None, false).await.is_err());
    }

    #[tokio::test]
    async fn an_expired_invite_is_refused_and_a_locked_chat_cant_be_shared() {
        let db = db().await;
        let share = start(&db, "c", None, Some(1)).await.unwrap();
        sqlx::query("UPDATE chat_shares SET expires_at = 1").execute(&db).await.unwrap();
        assert!(join(&db, &share.code, "Sam", None, false).await.is_err());
        // Starting again on a live share keeps the one share and its code.
        let again = start(&db, "c", Some(2.5), Some(2)).await.unwrap();
        assert_eq!((again.id.as_str(), again.daily_cap_micros), (share.id.as_str(), 2_500_000));
        assert!(join(&db, &again.code, "Sam", None, false).await.is_ok());
        assert!(start(&db, "nope", None, None).await.is_err());
        assert!(start(&db, "c", Some(-1.0), None).await.is_err());
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_chat_id, status, created_at, updated_at) VALUES ('g', 'G', 'd', '/x', 'main', 'goal/g', 'other', 'running', 0, 0)").execute(&db).await.unwrap();
        assert!(start(&db, "other", None, None).await.is_err(), "a running goal's lead keeps its tools");
        sqlx::query("UPDATE goals SET status = 'done'").execute(&db).await.unwrap();
        assert!(start(&db, "other", None, None).await.is_ok(), "a finished goal's chat can be shown");
    }

    #[test]
    fn the_model_hears_who_said_it() {
        let c = with_author(r#"[{"type":"text","text":"hello"}]"#, "Sam");
        assert!(c.contains("[Sam, a guest in this shared chat]: hello"), "{c}");
        assert_eq!(with_author("not json", "Sam"), "not json");
    }

    #[test]
    fn a_guest_never_sees_what_the_host_queued_or_holds() {
        use crate::commands::messages::StreamPayload as P;
        let sent = |e: P| for_chat("stream", &json!({ "chatId": "c", "event": e }).to_string(), "c", None);
        assert!(!sent(P::PendingQueued { id: "p".into(), text: "draft".into(), mode: crate::commands::pending::Mode::Next, pick: Default::default() }));
        assert!(!sent(P::PendingHeld { items: vec![] }));
        assert!(!sent(P::PendingCleared { ids: vec!["p".into()] }));
        // What the pages draw, by the names the engine really sends.
        for e in [P::AssistantStart { message_id: "m".into(), draft: false }, P::Token { delta: "x".into(), at: 0 },
                  P::ToolCallStart { index: 0, id: "t".into(), name: "read".into() }, P::AnswerRemoved { ids: vec!["m".into()] }, P::Done, P::Cancelled, P::Error { message: "x".into() }] {
            assert!(sent(e.clone()), "{e:?}");
        }
    }

    #[test]
    fn a_guest_gets_a_messages_text_and_not_its_hidden_parts_arguments_or_reasoning() {
        let content = r#"[{"type":"text","text":"Hi"},{"type":"hidden_text","text":"[file .env]"},{"type":"image_url","image_url":{"url":"data:x"}}]"#;
        let shown = guest_tool_set(&json!({}), "{}");
        let call = |name: &str, args: &str| json!({ "id": "t", "type": "function", "function": { "name": name, "arguments": args } });
        let calls = json!([call("smart_search", "{\"q\":\"private question\"}"), call("read", "{\"path\":\"/Users/me/.env\"}"), call("mcp__3f9a01bc__payroll", "{}")]).to_string();
        let sent = json!({ "chatId": "c", "event": { "type": "assistant_saved", "message": {
            "id": "m", "role": "assistant", "content": content, "toolCalls": calls, "reasoning": "thinking it over", "recalledMemories": "[\"mem1\"]" } } });
        let got: Value = serde_json::from_str(&guest_payload(sent.to_string(), &shown).unwrap()).unwrap();
        let m = &got["event"]["message"];
        assert!(m.get("recalledMemories").is_none(), "what was recalled is the host's: {m}");
        assert_eq!(serde_json::from_str::<Value>(m["content"].as_str().unwrap()).unwrap(), json!([{ "type": "text", "text": "Hi" }]));
        assert!(m["toolCalls"].is_null() && m["reasoning"].is_null() && m["id"] == "m", "{m}");
        // The steps the share lets the agent take are named, and only named; the host's own tools are not even that.
        assert_eq!(m["steps"], json!(["smart_search"]));
        for secret in ["private question", ".env", "payroll", "thinking it over"] {
            assert!(!got.to_string().contains(secret), "{secret} reached a guest");
        }
        for plain in ["just text", "[1, 2]", r#"{"a":1}"#] {
            let mut m = json!({ "content": plain });
            guest_message(&mut m, &shown);
            assert_eq!(m["content"], plain);
        }
        // The raw stream's other events go out as they are, and no zone's side answer does.
        // The host's limits and amounts: neither the token-limit event nor an automation's line reaches a guest.
        for event in [r#"{"type":"spend_limit","spent":120,"cap":100,"midTurn":false}"#, r#"{"type":"notice","text":"Stopped: the automation reached its daily limit of $2.00"}"#] {
            assert!(!for_chat("stream", &format!(r#"{{"chatId":"c","event":{event}}}"#), "c", None), "{event}");
        }
        let token = r#"{"chatId":"c","event":{"type":"token","delta":"Hi"}}"#;
        assert_eq!(guest_payload(token.into(), &shown).as_deref(), Some(token));
        let start = |name: &str| json!({ "chatId": "c", "event": { "type": "tool_call_start", "index": 0, "id": "t", "name": name } }).to_string();
        assert!(guest_payload(start("smart_search"), &shown).is_some() && guest_payload(start("read"), &shown).is_none());
        let failed = json!({ "chatId": "c", "event": { "type": "error", "message": "401 for org-abc at /Users/me", "detail": "sk-1" } }).to_string();
        let told: Value = serde_json::from_str(&guest_payload(failed, &shown).unwrap()).unwrap();
        assert_eq!(told, json!({ "chatId": "c", "event": { "type": "error", "message": "" } }));
        // Narrowed by the host's setting, so is what they are told.
        assert!(guest_payload(start("smart_search"), &guest_tool_set(&json!({ "guestTools": ["render_chart"] }), "{}")).is_none());
        assert!(!for_chat("stream", r#"{"chatId":"c","perspectiveZoneId":"z","event":{"type":"token","delta":"Hi"}}"#, "c", None));
    }

    #[test]
    fn thinking_written_into_an_answer_stays_with_the_host() {
        let ev = |t: &str, d: &str| json!({ "chatId": "c", "event": { "type": t, "delta": d } }).to_string();
        let said = |words: &mut Words, parts: &[&str]| -> String {
            parts.iter().filter_map(|d| words.pass(ev("token", d))).map(|p| serde_json::from_str::<Value>(&p).unwrap()["event"]["delta"].as_str().unwrap().to_string()).collect()
        };
        let mut w = Words::default();
        assert_eq!(said(&mut w, &["secret</think>", "Hi"]), "", "came in half way through a thought");
        w.pass(ev("assistant_start", ""));
        assert_eq!(said(&mut w, &["Well <", "th", "ink>sec", "ret</thi", "nk>the é", " wind < 5 <b> fine"]), "Well the é wind < 5 <b> fine");
        w.pass(ev("assistant_start", ""));
        assert_eq!(said(&mut w, &["<thinking>secret"]), "");
        for content in ["<think>secret</think>Hi".to_string(), json!([{ "type": "text", "text": "<think>secret</think>Hi" }]).to_string()] {
            let mut m = json!({ "role": "assistant", "content": content });
            guest_message(&mut m, &HashSet::new());
            let c = m["content"].as_str().unwrap();
            assert!(!c.contains("secret") && c.contains("Hi"), "{c}");
            m = json!({ "role": "user", "content": "how does <think> work?" });
            guest_message(&mut m, &HashSet::new());
            assert_eq!(m["content"], "how does <think> work?");
        }
    }

    #[test]
    fn a_guest_gets_the_hosts_colours_and_nothing_else_of_the_theme() {
        let stored = json!({ "mode": "light", "accent": "#c0622a", "colorsLight": { "bg": "#f5f2ec" }, "backdropFrom": "url(https://x.example/a.png)",
            "colorsDark": { "bg": "red;background:url(https://x.example/b.png)" }, "customCss": "body{--note:'private'}", "customCssEnabled": true, "somethingNew": "/Users/me" });
        let t = theme_for_guests(Some(&stored.to_string()));
        assert_eq!((&t["mode"], &t["accent"], &t["colorsLight"]["bg"]), (&json!("light"), &json!("#c0622a"), &json!("#f5f2ec")));
        assert!(!t.to_string().contains("url(") && !t.to_string().contains("private") && !t.to_string().contains("/Users"), "{t}");
        assert!(t.as_object().unwrap().keys().all(|k| GUEST_THEME.contains(&k.as_str())), "{t}");
        assert_eq!(theme_for_guests(None)["mode"], "dark");
    }

    #[test]
    fn a_guest_cannot_pass_for_someone_else_or_send_a_picture_as_an_icon() {
        assert_eq!(clean_name("  Ana\u{202E}\u{200B} Lee\n").unwrap(), "Ana Lee");
        for bad in ["", "  ", "Host", " hOsT ", "H\u{200B}ost", "[Host]", "Agent", "you", "\u{200D}"] {
            assert!(clean_name(bad).is_err(), "{bad:?}");
        }
        for fine in ["\u{1F680}", "李", "Hosta", "<b>Ana</b>"] {
            assert_eq!(clean_name(fine).unwrap(), fine);
        }
        assert_eq!(clean_name(&"x".repeat(90)).unwrap().len(), 40);
        assert_eq!(clean_icon(Some("cat")).as_deref(), Some("cat"));
        for bad in ["", "https://x.example/a.png", "<svg onload=1>", "Cat", "a-very-long-name-for-an-icon"] {
            assert_eq!(clean_icon(Some(bad)), None, "{bad}");
        }
    }

    #[test]
    fn the_chat_page_may_run_and_load_only_the_apps_own_files() {
        for part in ["default-src 'none'", "script-src 'self';", "style-src 'self';", "img-src 'self' data:;", "connect-src 'self';", "frame-ancestors 'none'"] {
            assert!(GUEST_CSP.contains(part), "{part}");
        }
        // The board page too: only its own inline styles are let through, never a script or another server.
        for part in ["default-src 'none'", "script-src 'self';", "connect-src 'self';", "frame-ancestors 'none'"] {
            assert!(GUEST_BOARD_CSP.contains(part), "{part}");
        }
        assert!(!GUEST_BOARD_CSP.contains("http"));
        assert!(!GUEST_CSP.contains("unsafe") && !GUEST_CSP.contains("http") && !NOT_OPEN.contains("<script"));
    }

    #[test]
    fn a_guest_stream_carries_only_its_own_chat() {
        assert!(for_chat("stream", r#"{"chatId":"c","event":{"type":"token","delta":"Hi"}}"#, "c", None));
        assert!(!for_chat("stream", r#"{"chatId":"other","event":{"type":"token","delta":"Hi"}}"#, "c", None));
        assert!(!for_chat("settings-updated", r#"{"chatId":"c"}"#, "c", None));
        assert!(!for_chat("chats-changed", r#"{}"#, "c", None));
        // A board guest: that board's saves and cursors, never another board's, and none for a chat guest.
        assert!(for_chat("boards-changed", r#"{"id":"b","deleted":false}"#, "c", Some("b")));
        assert!(!for_chat("boards-changed", r#"{"id":"b2","deleted":false}"#, "c", Some("b")));
        assert!(!for_chat("boards-changed", r#"{"id":"b"}"#, "c", None));
        assert!(for_chat("board-cursor", r#"{"chatId":"c","boardId":"b","x":1,"y":2}"#, "c", Some("b")));
        assert!(!for_chat("board-cursor", r#"{"chatId":"c2","boardId":"b2","x":1,"y":2}"#, "c", Some("b")));
    }

    async fn board_db() -> SqlitePool {
        let db = db().await;
        sqlx::query(r##"INSERT INTO boards (id, title, items, created_at, updated_at) VALUES ('b', 'Plan', '[{"t":"note","x":0,"y":0,"w":10,"h":10,"s":"a","bg":"#ff0"},{"t":"image","x":0,"y":0,"w":1,"h":1,"src":"data:,","pdf":"/Users/me/secret.pdf","pn":1}]', 0, 5)"##)
            .execute(&db).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('private', 'Mine', 0, 0)").execute(&db).await.unwrap();
        db
    }

    #[tokio::test]
    async fn sharing_a_board_makes_a_room_chat_gives_items_ids_and_pins_guests_to_it() {
        let db = board_db().await;
        let share = start_board(&db, "b", Some(0.5), None).await.unwrap();
        assert_eq!(share.board_id.as_deref(), Some("b"));
        assert_ne!(share.chat_id, "c");
        assert!(status(&db, &share.chat_id).await.unwrap()["guestTools"].as_array().unwrap().contains(&json!("board_write")), "a guest can set it off, so the host is told");
        let board = crate::commands::boards::get(&db, "b").await.unwrap();
        let items = board.items.unwrap();
        assert!(items.as_array().unwrap().iter().all(|i| i["u"].as_str().is_some_and(|u| u.len() == 12)), "{items}");
        assert!(board.updated_at > 5);
        // The same share on a second start; the same room chat after stopping and sharing again.
        assert_eq!(start_board(&db, "b", None, None).await.unwrap().id, share.id);
        let (token, g, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        let ctx = authenticate(&db, &token).await.unwrap();
        assert_eq!((ctx.chat_id.as_str(), ctx.board_id.as_deref()), (share.chat_id.as_str(), Some("b")));
        assert!(ctx.guest.can_edit);
        assert!(crate::remote::devices::authenticate(&db, &token).await.is_none(), "never an app token");
        assert!(board_shared(&db, "b").await && !board_shared(&db, "private").await);
        // View-only, then removed: the token dies and the link changes.
        set_access(&db, &share.chat_id, &g.id, false).await.unwrap();
        assert!(!authenticate(&db, &token).await.unwrap().guest.can_edit);
        assert!(set_access(&db, "c", &g.id, true).await.is_err(), "not this chat's guest");
        let after = remove_guest(&db, &share.chat_id, &g.id).await.unwrap();
        assert!(authenticate(&db, &token).await.is_none());
        assert!(join(&db, &share.code, "Ana again", None, false).await.is_err());
        end(&db, &share.chat_id).await.unwrap();
        assert!(!board_shared(&db, "b").await);
        assert!(join(&db, &after.code, "Late", None, false).await.is_err());
        let again = start_board(&db, "b", None, None).await.unwrap();
        assert_eq!(again.chat_id, share.chat_id, "the room chat is used again");
        assert_ne!(again.id, share.id);
    }

    #[tokio::test]
    async fn a_board_share_is_never_half_made() {
        let db = board_db().await;
        // As the app stopping between two writes would leave it: nothing can be written after the share is.
        sqlx::query("CREATE TRIGGER stop BEFORE UPDATE OF board_id ON chat_shares BEGIN SELECT RAISE(ABORT, 'stopped here'); END").execute(&db).await.unwrap();
        let share = start_board(&db, "b", None, None).await;
        let loose: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_shares WHERE board_id IS NULL").fetch_one(&db).await.unwrap();
        assert_eq!(loose, 0, "a chat share with no board was left behind");
        assert_eq!(share.unwrap().board_id.as_deref(), Some("b"));
    }

    #[tokio::test]
    async fn what_is_drawn_while_a_share_starts_stays() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let b = crate::commands::boards::create(&db, &json!({ "title": "B" })).await.unwrap();
        let (lines, share) = crate::commands::boards::drawn_during(&db, &b.id, start_board(&db, &b.id, None, None)).await;
        assert!(share.is_ok());
        assert_eq!(lines.len(), 40);
    }

    #[tokio::test]
    async fn a_shared_board_holds_what_an_older_app_can_keep_a_copy_of() {
        let db = board_db().await;
        let note = |mb: usize| json!([{ "t": "note", "s": "a".repeat(mb << 20) }]);
        let put = |id: &'static str, mb: usize| { let (db, b) = (db.clone(), json!({ "items": note(mb) })); async move { crate::commands::boards::update(&db, id, &b).await } };
        put("private", 12).await.unwrap();
        let e = start_board(&db, "private", None, None).await.unwrap_err().to_string();
        assert!(e.contains("12.0 MB") && e.contains("holds 8 MB"), "{e}");
        assert!(!board_shared(&db, "private").await);
        start_board(&db, "b", None, None).await.unwrap();
        put("b", 7).await.unwrap();
        assert!(put("b", 9).await.unwrap_err().to_string().contains("shared board"));
        // Over already (it came in by a sync): it can still be made smaller.
        sqlx::query("UPDATE boards SET items = ?1 WHERE id = 'b'").bind(note(12).to_string()).execute(&db).await.unwrap();
        put("b", 11).await.unwrap();
        assert!(put("b", 12).await.is_err());
    }

    #[tokio::test]
    async fn deleting_a_shared_board_deletes_its_room_chat_and_shares() {
        let db = board_db().await;
        let share = start_board(&db, "b", None, None).await.unwrap();
        let (_t, _g, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        crate::commands::boards::delete(&db, "b").await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats WHERE id = ?1").bind(&share.chat_id).fetch_one(&db).await.unwrap();
        assert_eq!(n, 0, "the '· shared board' chat goes with the board");
        let g: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_guests").fetch_one(&db).await.unwrap();
        assert_eq!(g, 0);
        let c: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats WHERE id = 'c'").fetch_one(&db).await.unwrap();
        assert_eq!(c, 1, "other chats stay");
    }

    #[tokio::test]
    async fn a_save_from_a_stale_read_is_refused_and_a_shared_boards_new_items_get_ids() {
        let db = board_db().await;
        start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        let mut items: Vec<Value> = serde_json::from_value(b.items.clone().unwrap()).unwrap();
        items.push(json!({"t":"text","x":1,"y":1,"s":"new","c":"ink","size":16}));
        let saved = crate::commands::boards::update(&db, "b", &json!({ "items": items, "baseRev": b.updated_at })).await.unwrap();
        assert!(saved.updated_at > b.updated_at);
        assert!(saved.items.unwrap()[2]["u"].is_string(), "filled in on a shared board");
        // The same base again: someone saved since, so it is refused rather than winning.
        let err = crate::commands::boards::update(&db, "b", &json!({ "items": [], "baseRev": b.updated_at })).await.unwrap_err();
        assert!(matches!(err, AppError::Conflict(ref m) if m.starts_with("stale:")), "{err}");
        assert_eq!(crate::commands::boards::get(&db, "b").await.unwrap().items.unwrap().as_array().unwrap().len(), 3, "nothing lost");
        // Without baseRev a save is as it always was.
        crate::commands::boards::update(&db, "private", &json!({ "items": [{"t":"text","x":1,"y":1,"s":"x","c":"ink","size":16}] })).await.unwrap();
        let p = crate::commands::boards::get(&db, "private").await.unwrap();
        assert!(p.items.unwrap()[0].get("u").is_none(), "an unshared board's items are left as they are");
    }

    #[tokio::test]
    async fn a_guest_never_sees_the_hosts_pdf_paths_and_saving_keeps_them() {
        let db = board_db().await;
        start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        let view = guest_board_view(&b);
        assert!(!view.to_string().contains("secret.pdf"), "{view}");
        assert!(view.get("projectId").is_none() && view.get("notebookId").is_none());
        let mut back: Vec<Value> = serde_json::from_value(view["items"].clone()).unwrap();
        back.push(json!({"t":"image","u":"planted","src":"data:,","pdf":"/Users/me/.ssh/id_rsa"}));
        back[0]["pdf"] = json!("/etc/passwd");
        keep_hidden(b.items.as_ref().unwrap(), &mut back);
        assert_eq!(back[1]["pdf"], "/Users/me/secret.pdf");
        assert!(back[0].get("pdf").is_none() && back[2].get("pdf").is_none(), "a guest can't point an item at a file of the host's");
    }

    /// A board with a kind and a field from a newer app, come by sync.
    async fn newer_board(db: &SqlitePool) -> crate::commands::boards::Board {
        start_board(db, "b", None, None).await.unwrap();
        let mut items = crate::commands::boards::get(db, "b").await.unwrap().items.unwrap();
        items[0]["about"] = json!("SECRETFIELD");
        let a = items.as_array_mut().unwrap();
        a.push(json!({ "t": "diary", "u": "d1", "id": "dd", "x": 5, "y": 5, "w": 50, "h": 50, "s": "SECRETKIND" }));
        a.push(json!({ "t": "diary", "x": 9, "y": 5, "s": "SECRETNAMELESS" }));
        a.push(json!({ "t": "widget", "kind": "chats", "x": 0, "y": 90, "w": 380, "h": 320, "filter": { "q": "SECRETWORDS" } }));
        sqlx::query("UPDATE boards SET items = ? WHERE id = 'b'").bind(items.to_string()).execute(db).await.unwrap();
        crate::commands::boards::get(db, "b").await.unwrap()
    }

    #[test]
    fn a_notebooks_card_is_a_private_box_to_guests_and_a_guests_save_keeps_it() {
        let held = json!([{ "t": "notebook", "u": "n1", "id": "abc123", "notebook": "SECRETBOOK", "tab": "notes", "keep": { "title": "SECRETTITLE", "summary": "SECRETWORDS" }, "x": 5, "y": 6, "w": 300, "h": 128 }]);
        let mut seen: Vec<Value> = held.as_array().unwrap().iter().filter_map(for_others).collect();
        assert!(seen.len() == 1 && seen[0]["t"] == "chat" && !json!(seen).to_string().contains("SECRET"), "{seen:?}");
        seen[0]["x"] = json!(80);
        seen.push(json!({ "t": "notebook", "u": "zz", "notebook": "SECRETBOOK", "x": 0, "y": 0, "w": 9, "h": 9 }));
        keep_hidden(&held, &mut seen);
        let mut want = held[0].clone();
        want["x"] = json!(80);
        assert_eq!(seen, [want], "moved, whole, and none of the guest's own");
    }

    #[tokio::test]
    async fn a_kind_or_a_field_from_a_newer_app_reaches_nobody_but_the_owner() {
        let db = board_db().await;
        let b = newer_board(&db).await;
        let held = b.items.clone().unwrap();
        assert!(held.to_string().contains("SECRETKIND"), "{held}");
        let (view, copy) = (guest_board_view(&b), crate::remote::joined::clean_items(&held));
        for (to, text) in [("a guest or a public link", view.to_string()), ("a joined app", copy.to_string()), ("the host, from a joined app", crate::remote::joined::without_own_cards(held.clone()).to_string())] {
            assert!(!text.contains("SECRET") && !text.contains("diary") && !text.contains("about") && !text.contains("secret.pdf"), "{to}: {text}");
            assert!(text.contains("\"s\":\"a\""), "the note itself still goes to {to}: {text}");
        }
        assert_eq!(view["items"].as_array().unwrap().len(), 3, "the note, the picture and the widget's box");
    }

    #[tokio::test]
    async fn a_guests_save_keeps_what_a_newer_app_put_there_as_the_owner_has_it() {
        let db = board_db().await;
        let b = newer_board(&db).await;
        let held = b.items.clone().unwrap();
        let seen: Vec<Value> = serde_json::from_value(guest_board_view(&b)["items"].clone()).unwrap();
        let of = |l: &[Value], t: &str| -> Vec<Value> { l.iter().filter(|i| i["t"] == t).cloned().collect() };
        let whole = held.as_array().unwrap();
        // As it was, everything deleted, and one with things of the guest's own: never a loss, never a change by the guest.
        let mut forged = seen.clone();
        forged[0]["x"] = json!(70);
        forged[0]["about"] = json!("theirs");
        forged.push(json!({ "t": "diary", "u": "d1", "s": "theirs" }));
        forged.push(json!({ "t": "diary", "u": "new", "s": "theirs" }));
        forged.push(json!({ "t": "note", "u": "n9", "x": 0, "y": 0, "w": 9, "h": 9, "s": "hi", "bg": "#fff", "about": "theirs" }));
        for mut save in [seen.clone(), vec![], forged.clone()] {
            keep_hidden(&held, &mut save);
            assert_eq!(of(&save, "diary"), of(whole, "diary"));
            assert_eq!(of(&save, "widget"), of(whole, "widget"), "a card with no name of its own, whole");
        }
        keep_hidden(&held, &mut forged);
        assert_eq!((&forged[0]["x"], &forged[0]["about"]), (&json!(70), &json!("SECRETFIELD")), "moved, and the owner's field kept");
        assert!(!json!(forged).to_string().contains("theirs"), "{forged:?}");
        // Through the save itself, and with a guest's app that says it knows the kind.
        let b = crate::commands::boards::update(&db, "b", &json!({ "items": forged, "baseRev": b.updated_at, "knows": ["chat", "diary"] })).await.unwrap();
        assert_eq!(b.items.unwrap().to_string().matches("SECRET").count(), 4);
        // A guest sends the whole list or nothing: a change to it (`itemsDelta`) is no save of theirs.
        assert!(serde_json::from_value::<BoardSave>(json!({ "itemsDelta": [[0, 1]], "itemsOf": 5, "baseRev": 1 })).is_err());
    }

    #[tokio::test]
    async fn a_frame_that_fills_itself_reaches_a_guest_as_a_plain_frame_with_none_of_its_cards_and_never_fills_while_shared() {
        let db = board_db().await;
        let run: HashSet<String> = ["other".to_string()].into();
        crate::grid::fill(&db, &run, "b", &json!({ "rule": "running" })).await.unwrap();
        start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        let held = b.items.clone().unwrap();
        assert!(held.as_array().unwrap().iter().any(|i| i["chat"] == "other" && i["rf"].is_string()), "the owner's board has the rule's card: {held}");
        let view = guest_board_view(&b);
        let mirrored = crate::remote::joined::clean_items(&held);
        for text in [view.to_string(), mirrored.to_string()] {
            assert!(!text.contains("\"other\"") && !text.contains("\"fill\"") && !text.contains("\"had\"") && !text.contains("\"rf\""), "nothing of the rule or its chats: {text}");
            assert!(!text.contains("\"t\":\"chat\""), "not even a box, which would come and go as chats run: {text}");
            assert!(text.contains("Running now"), "the frame itself, as a frame: {text}");
        }
        // A guest moves the frame, and gives a frame of their own a rule and a card a rule's mark.
        let mut items: Vec<Value> = view["items"].as_array().unwrap().clone();
        let f = items.iter().position(|i| i["t"] == "frame").unwrap();
        items[f]["x"] = json!(500);
        items.push(json!({ "t": "frame", "u": "theirs", "id": "z", "x": 0, "y": 900, "w": 900, "h": 400, "fill": { "by": "running" } }));
        items.push(json!({ "t": "note", "u": "n2", "x": 0, "y": 0, "w": 10, "h": 10, "s": "x", "bg": "#fff", "rf": "z" }));
        keep_hidden(&held, &mut items);
        let ruled: Vec<&Value> = items.iter().filter(|i| crate::grid::rule_of(i).is_some()).collect();
        assert_eq!(ruled.len(), 1, "only the host's frame follows a rule: {items:?}");
        assert_eq!(ruled[0]["x"], 500, "where the guest put it");
        assert!(items.iter().any(|i| i["chat"] == "other" && i["rf"].is_string()), "the rule's card, never shown, stays");
        assert!(items.iter().all(|i| i["t"] != "note" || i.get("rf").is_none()));
        // While shared, the board neither fills nor is filled.
        assert!(crate::grid::fill(&db, &run, "b", &json!({ "rule": "running" })).await.is_err());
        assert!(!crate::grid::refill_board(&db, &["c".to_string()].into(), "b").await.unwrap());
        // Nor can an agent in a chat its guests take part in fill a board, even the owner's own.
        let (out, _) = crate::grid::tool(&json!({ "rule": "running", "board_id": "private" }), &db, &run, &share_room(&db).await).await.unwrap();
        assert!(out.contains("error"), "{out}");
        start(&db, "c", None, None).await.unwrap();
        let (out, _) = crate::grid::tool(&json!({ "rule": "grid" }), &db, &run, "c").await.unwrap();
        assert!(out.contains("error"), "{out}");
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM boards WHERE title = 'The Grid'").fetch_one(&db).await.unwrap(), 0);
    }

    async fn share_room(db: &SqlitePool) -> String { active_board(db, "b").await.unwrap().unwrap().chat_id }

    #[tokio::test]
    async fn nothing_of_a_chat_reaches_a_guest_by_way_of_a_board() {
        let db = board_db().await;
        crate::commands::boards::add_card(&db, "b", "other", &json!({ "x": 100, "y": 50 })).await.unwrap();
        start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        let held = b.items.clone().unwrap();
        let card = held.as_array().unwrap().iter().find(|i| i["t"] == "chat").cloned().unwrap();
        assert_eq!(card["chat"], "other");
        let u = card["u"].as_str().unwrap().to_string();
        // What a guest, a public link or a joined app reads: an empty box where the card is, and nothing else of it.
        let view = guest_board_view(&b);
        let text = view.to_string();
        assert!(!text.contains("\"other\"") && !text.contains("Private\""), "no chat id or name: {text}");
        let boxed = view["items"].as_array().unwrap().iter().find(|i| i["t"] == "chat").cloned().unwrap();
        assert_eq!(boxed, json!({ "t": "chat", "chat": "", "x": 100.0, "y": 50.0, "w": 440.0, "h": 320.0, "u": u }));
        // A joined app keeps it as that box too, whatever a host sends.
        let mirrored = crate::remote::joined::clean_items(&held);
        assert!(!mirrored.to_string().contains("\"other\""), "{mirrored}");
        // A guest moves the box, plants a card of their own, and points another box at a chat by an id they guessed.
        let save = |items: Vec<Value>| { let mut v = items; keep_hidden(&held, &mut v); v };
        let mut moved = boxed.clone();
        moved["x"] = json!(300);
        let back = save(vec![moved.clone(), json!({ "t": "chat", "chat": "c", "x": 0, "y": 0, "w": 10, "h": 10, "u": "planted" }), json!({ "t": "chat", "chat": "c", "x": 0, "y": 0, "w": 10, "h": 10 })]);
        assert_eq!(back.len(), 1, "a guest can't add a card: {back:?}");
        assert_eq!((back[0]["chat"].as_str(), back[0]["x"].as_f64()), (Some("other"), Some(300.0)), "it still shows the host's chat, where the guest put it");
        let mut repointed = boxed.clone();
        repointed["chat"] = json!("c");
        assert_eq!(save(vec![repointed])[0]["chat"], "other", "nor change which chat it shows");
        // Saved as board_save saves: a guest's app that knows cards deletes the box; an older one that dropped it keeps it.
        let put = |items: Vec<Value>, knows: Value| { let db = db.clone(); async move {
            let rev = crate::commands::boards::get(&db, "b").await.unwrap().updated_at;
            crate::commands::boards::update(&db, "b", &json!({ "items": items, "baseRev": rev, "knows": knows })).await.unwrap()
        } };
        let notes: Vec<Value> = held.as_array().unwrap().iter().filter(|i| i["t"] != "chat").cloned().collect();
        let kept = put(save(notes.clone()), Value::Null).await;
        assert!(kept.items.unwrap().as_array().unwrap().iter().any(|i| i["chat"] == "other"), "an app before cards can't delete one it never saw");
        let gone = put(save(notes), json!(["chat"])).await;
        assert!(!gone.items.unwrap().to_string().contains("\"other\""), "deleting the box takes the card off");
        assert!(sqlx::query_scalar::<_, i64>("SELECT 1 FROM chats WHERE id = 'other'").fetch_optional(&db).await.unwrap().is_some(), "the chat stays");
    }

    #[tokio::test]
    async fn an_agents_picture_goes_beside_its_card_and_reaches_a_guest_only_as_an_empty_box() {
        let db = board_db().await;
        crate::commands::boards::add_card(&db, "b", "other", &json!({ "x": 100, "y": 50 })).await.unwrap();
        // A 2x1 PNG, as a browser look would hand it back.
        let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGP4z8DwH4QBEfcD/ePF9e8AAAAASUVORK5CYII=";
        assert_eq!(crate::commands::boards::agent_picture(&db, "other", png).await.unwrap(), vec!["b".to_string()]);
        assert!(crate::commands::boards::agent_picture(&db, "other", png).await.unwrap().is_empty(), "the same picture beside the same card goes once");
        assert!(crate::commands::boards::agent_picture(&db, "nobody", png).await.unwrap().is_empty(), "a chat on no board: nowhere");
        start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        let held = b.items.clone().unwrap();
        let pic = held.as_array().unwrap().iter().find(|i| i["t"] == "image" && i["from"] == "other").cloned().expect("on the board");
        assert_eq!((pic["x"].as_f64(), pic["y"].as_f64(), pic["w"].as_f64(), pic["h"].as_f64()), (Some(100.0), Some(50.0 + 320.0 + 24.0), Some(420.0), Some(210.0)), "under the card, its own shape");
        let u = pic["u"].as_str().unwrap().to_string();
        for text in [guest_board_view(&b).to_string(), crate::remote::joined::clean_items(&held).to_string()] {
            assert!(!text.contains("iVBOR") && !text.contains("blob:") && !text.contains("\"other\""), "{text}");
        }
        let boxed = guest_board_view(&b)["items"].as_array().unwrap().iter().find(|i| i["u"] == u.as_str()).cloned().unwrap();
        assert_eq!((boxed["t"].as_str(), boxed["chat"].as_str()), (Some("chat"), Some("")));
        // A guest moves the box: the picture stays the host's, where they put it. A picture of theirs can't claim a chat.
        let mut moved = boxed.clone();
        moved["x"] = json!(700);
        let mut back = vec![moved, json!({ "t": "image", "src": "data:,", "x": 0, "y": 0, "w": 1, "h": 1, "from": "other", "u": "planted" })];
        keep_hidden(&held, &mut back);
        let mine = back.iter().find(|i| i["u"] == u.as_str()).unwrap();
        assert_eq!((mine["t"].as_str(), mine["from"].as_str(), mine["x"].as_f64(), mine["src"] == pic["src"]), (Some("image"), Some("other"), Some(700.0), true));
        assert!(back.iter().find(|i| i["u"] == "planted").unwrap().get("from").is_none());
    }

    #[test]
    fn an_agents_picture_takes_the_first_free_place_under_the_card() {
        let card = [0.0, 0.0, 400.0, 300.0];
        assert_eq!(crate::commands::boards::picture_spot(card, 420.0, 200.0, &[card]), (0.0, 324.0));
        let first = [0.0, 324.0, 420.0, 524.0];
        assert_eq!(crate::commands::boards::picture_spot(card, 420.0, 200.0, &[card, first]), (444.0, 324.0), "beside the one before");
    }

    #[tokio::test]
    async fn a_goal_on_a_board_reaches_a_guest_only_as_an_empty_box() {
        let db = board_db().await;
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_chat_id, created_at, updated_at) VALUES ('g1', 'Secret plan', 'd', '/f', 'main', 'goal/secret', 'other', 0, 0)")
            .execute(&db).await.unwrap();
        crate::goals::apply_plan(&db, "g1", &[json!("Hidden step")]).await.unwrap();
        let out = crate::commands::boards::add_goal(&db, "b", "g1", &json!({ "x": 10, "y": 20 })).await.unwrap();
        assert_eq!((out["item"]["t"].as_str(), out["item"]["goal"].as_str()), (Some("goal"), Some("g1")));
        assert!(crate::commands::boards::add_goal(&db, "b", "nope", &json!({})).await.is_err(), "a goal that isn't there");
        start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        let held = b.items.clone().unwrap();
        let frame = held.as_array().unwrap().iter().find(|i| i["t"] == "goal").cloned().unwrap();
        let u = frame["u"].as_str().unwrap().to_string();
        // Every path that isn't the owner's: the guest's view, a joined app, the board's own chat. No goal id, title or chat.
        for text in [guest_board_view(&b).to_string(), crate::remote::joined::clean_items(&held).to_string()] {
            assert!(!text.contains("g1") && !text.contains("Secret") && !text.contains("\"other\"") && !text.contains("\"goal\""), "{text}");
        }
        let boxed = guest_board_view(&b)["items"].as_array().unwrap().iter().find(|i| i["u"] == u.as_str()).cloned().unwrap();
        assert_eq!((boxed["t"].as_str(), boxed["chat"].as_str()), (Some("chat"), Some("")), "the same box as a chat card");
        // A guest moves the box: it stays the goal, where they put it. A goal they name themselves is dropped.
        let save = |items: Vec<Value>| { let mut v = items; keep_hidden(&held, &mut v); v };
        let mut moved = boxed.clone();
        moved["x"] = json!(400);
        moved["chat"] = json!("c");
        let back = save(vec![moved, json!({ "t": "goal", "goal": "g1", "x": 0, "y": 0, "w": 10, "h": 10, "u": "planted" }), json!({ "t": "goal", "goal": "g1", "x": 0, "y": 0, "w": 10, "h": 10 })]);
        assert_eq!(back.len(), 1, "a guest can't add a goal: {back:?}");
        assert_eq!((back[0]["t"].as_str(), back[0]["goal"].as_str(), back[0]["x"].as_f64(), back[0].get("chat")), (Some("goal"), Some("g1"), Some(400.0), None));
        // The board's own chat and its agent: the goal is a frame of nobody's chats.
        let text = crate::tools::boards::read_text_named(&b, &HashMap::new());
        assert!(!text.contains("Secret") && !text.contains("g1"), "{text}");
    }

    #[tokio::test]
    async fn an_automation_frame_reaches_a_guest_only_as_an_empty_box() {
        let db = board_db().await;
        sqlx::query(r#"INSERT INTO triggers (id, name, kind, prompt, config, steps, created_at, updated_at) VALUES ('t-mail', 'Secret replies', 'imap', 'Answer the boss', '{}', '[{"type":"approval","if":{"type":"contains","text":"x"}}]', 1, 1)"#).execute(&db).await.unwrap();
        let out = crate::commands::boards::add_auto(&db, "b", "t-mail", &json!({ "x": 10, "y": 20 })).await.unwrap();
        // Only which automation and where: what it does stays in the automation. Three steps in a row: on, the run, the tick.
        assert_eq!((out["item"]["trigger"].as_str(), out["item"]["w"].as_f64(), out["item"].get("prompt")), (Some("t-mail"), Some(24.0 + 3.0 * 260.0 + 2.0 * 62.0 + 40.0), None));
        assert!(crate::commands::boards::add_auto(&db, "b", "nope", &json!({})).await.is_err(), "an automation that isn't there");
        start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        let held = b.items.clone().unwrap();
        for text in [guest_board_view(&b).to_string(), crate::remote::joined::clean_items(&held).to_string()] {
            assert!(!text.contains("t-mail") && !text.contains("auto") && !text.contains("Secret"), "{text}");
        }
        let u = held.as_array().unwrap().iter().find(|i| i["t"] == "auto").unwrap()["u"].as_str().unwrap().to_string();
        let boxed = guest_board_view(&b)["items"].as_array().unwrap().iter().find(|i| i["u"] == u.as_str()).cloned().unwrap();
        assert_eq!((boxed["t"].as_str(), boxed["chat"].as_str()), (Some("chat"), Some("")));
        // A guest moves the box: it stays the owner's automation where they put it; one of their own is dropped.
        let mut moved = boxed.clone();
        moved["x"] = json!(300);
        let mut back = vec![moved, json!({ "t": "auto", "trigger": "t-mail", "x": 0, "y": 0, "w": 10, "h": 10, "u": "planted" })];
        keep_hidden(&held, &mut back);
        assert_eq!(back.iter().filter(|i| i["u"] == "planted").count(), 0, "a guest can't add one: {back:?}");
        let mine = back.iter().find(|i| i["u"] == u.as_str()).unwrap();
        assert_eq!((mine["t"].as_str(), mine["trigger"].as_str(), mine["x"].as_f64()), (Some("auto"), Some("t-mail"), Some(300.0)));
        let room = share_room(&db).await;
        let said = crate::tools::boards::read_named_for(&room, &b, &HashMap::new());
        assert!(said.contains("automation frame") && !said.contains("t-mail") && !said.contains("boss"), "{said}");
    }

    #[tokio::test]
    async fn a_window_reaches_a_guest_only_as_an_empty_box() {
        let db = board_db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-term', 'Secret build', 0, 0)").execute(&db).await.unwrap();
        let out = crate::commands::boards::add_window(&db, "b", "@ws:terminals", "c-term", &json!({ "x": 10, "y": 20 })).await.unwrap();
        assert_eq!((out["item"]["tab"].as_str(), out["item"]["chat"].as_str(), out["item"]["w"].as_f64()), (Some("@ws:terminals"), Some("c-term"), Some(560.0)));
        crate::commands::boards::add_window(&db, "b", "/Users/me/secret-plans.md", "", &json!({ "x": 700, "y": 20 })).await.unwrap();
        start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        let held = b.items.clone().unwrap();
        // A guest, a public link, a joined app: an empty box, no tab, chat or path.
        for text in [guest_board_view(&b).to_string(), crate::remote::joined::clean_items(&held).to_string()] {
            assert!(!text.contains("secret") && !text.contains("window") && !text.contains("terminals") && !text.contains("c-term"), "{text}");
        }
        let u = held.as_array().unwrap().iter().find(|i| i["t"] == "window").unwrap()["u"].as_str().unwrap().to_string();
        let boxed = guest_board_view(&b)["items"].as_array().unwrap().iter().find(|i| i["u"] == u.as_str()).cloned().unwrap();
        assert_eq!(boxed, json!({ "t": "chat", "chat": "", "x": 10.0, "y": 20.0, "w": 560.0, "h": 420.0, "u": u }));
        // A guest moves the box: it stays the owner's window where they put it. One of their own is dropped.
        let mut moved = boxed.clone();
        moved["x"] = json!(300);
        let mut back = vec![moved, json!({ "t": "window", "tab": "@ws:browser", "chat": "c-term", "x": 0, "y": 0, "w": 10, "h": 10, "u": "planted" })];
        keep_hidden(&held, &mut back);
        assert_eq!(back.iter().filter(|i| i["u"] == "planted").count(), 0, "a guest can't add a window: {back:?}");
        let mine = back.iter().find(|i| i["u"] == u.as_str()).unwrap();
        assert_eq!((mine["t"].as_str(), mine["tab"].as_str(), mine["x"].as_f64()), (Some("window"), Some("@ws:terminals"), Some(300.0)));
        // The board's own chat can't put one there; its agent reads it as a window, never its tab or chat.
        let room = share_room(&db).await;
        assert!(crate::tools::boards::write_cards_check(&db, &room, &json!({ "windows": [{ "tab": "@ws:files", "chat": "c-term" }] })).await.is_some_and(|e| e.contains("shared board")));
        let said = crate::tools::boards::read_named_for(&room, &b, &HashMap::new());
        assert!(said.contains("terminal window") && !said.contains("c-term") && !said.contains("secret"), "{said}");
    }

    #[tokio::test]
    async fn a_widget_reaches_a_guest_only_as_an_empty_box() {
        let db = board_db().await;
        let out = crate::commands::boards::add_widget(&db, "b", "chats", &json!({ "project": "p-secret", "q": "secret words", "state": "working" }), &json!({ "x": 10, "y": 20 })).await.unwrap();
        assert_eq!((out["item"]["kind"].as_str(), out["item"]["filter"]["q"].as_str(), out["item"]["w"].as_f64()), (Some("chats"), Some("secret words"), Some(380.0)));
        start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        let held = b.items.clone().unwrap();
        let w = held.as_array().unwrap().iter().find(|i| i["t"] == "widget").cloned().unwrap();
        let u = w["u"].as_str().unwrap().to_string();
        // A guest, a public link, a joined app: an empty box, no kind or filter.
        for text in [guest_board_view(&b).to_string(), crate::remote::joined::clean_items(&held).to_string()] {
            assert!(!text.contains("secret") && !text.contains("widget") && !text.contains("working"), "{text}");
        }
        let boxed = guest_board_view(&b)["items"].as_array().unwrap().iter().find(|i| i["u"] == u.as_str()).cloned().unwrap();
        assert_eq!(boxed, json!({ "t": "chat", "chat": "", "x": 10.0, "y": 20.0, "w": 380.0, "h": 460.0, "u": u }));
        // A guest moves the box: it stays the owner's widget, filter and all, where they put it. One of their own is dropped.
        let mut moved = boxed.clone();
        moved["x"] = json!(500);
        let mut back = vec![moved, json!({ "t": "widget", "kind": "chats", "x": 0, "y": 0, "w": 10, "h": 10, "u": "planted" })];
        keep_hidden(&held, &mut back);
        assert_eq!(back.len(), 1, "a guest can't add a widget: {back:?}");
        assert_eq!((back[0]["t"].as_str(), back[0]["filter"]["q"].as_str(), back[0]["x"].as_f64()), (Some("widget"), Some("secret words"), Some(500.0)));
        // The board's own chat can't put one there; its agent reads it as a widget, never its filter.
        let room = share_room(&db).await;
        assert!(crate::tools::boards::write_cards_check(&db, &room, &json!({ "widgets": [{ "kind": "needs" }] })).await.is_some_and(|e| e.contains("shared board")));
        let said = crate::tools::boards::read_named_for(&room, &b, &HashMap::new());
        assert!(said.contains("widget") && !said.contains("secret"), "{said}");
    }

    #[tokio::test]
    async fn the_shared_boards_own_chat_and_its_agent_see_only_private_cards() {
        let db = board_db().await;
        crate::commands::boards::add_card(&db, "b", "other", &json!({})).await.unwrap();
        let share = start_board(&db, "b", None, None).await.unwrap();
        let b = crate::commands::boards::get(&db, "b").await.unwrap();
        // The owner's own agent gets the chat's name and state; the room's gets a private chat, its picture of the board too.
        let mine = crate::tools::boards::card_names(&db, None, "c", &b).await;
        assert!(crate::tools::boards::read_named_for("c", &b, &mine).contains("chat card") && mine["other"].contains("Private"), "{mine:?}");
        let room = crate::tools::boards::card_names(&db, None, &share.chat_id, &b).await;
        assert!(room.is_empty());
        let said = crate::tools::boards::read_named_for(&share.chat_id, &b, &room);
        assert!(said.contains("chat card") && said.contains("a private chat") && !said.contains("other") && !said.contains("Private\""), "{said}");
        // And it can't put a chat on the board for the guests to see.
        let out = crate::tools::boards::write_cards_check(&db, &share.chat_id, &json!({ "cards": [{ "chat": "other" }] })).await;
        assert!(out.is_some_and(|e| e.contains("shared board")));
    }

    #[test]
    fn a_guest_save_cannot_smuggle_in_a_big_new_picture() {
        let big = format!("data:image/png;base64,{}", "A".repeat(MAX_GUEST_IMAGE / 3 * 4 + 8));
        let held = json!([{ "t": "image", "u": "a", "src": big.clone() }]);
        assert!(!oversize_new_picture(&held, &[json!({ "t": "image", "u": "a", "src": big.clone() })]), "the host's own big picture stays");
        assert!(oversize_new_picture(&held, &[json!({ "t": "image", "u": "b", "src": big.clone() })]));
        assert!(oversize_new_picture(&json!([{ "t": "text", "u": "a", "src": big.clone() }]), &[json!({ "t": "image", "u": "a", "src": big.clone() })]), "saved as another kind first");
        assert!(oversize_new_picture(&json!([]), &[json!({ "t": "image", "src": big })]));
        assert!(!oversize_new_picture(&json!([]), &[json!({ "t": "image", "u": "s", "src": "data:image/png;base64,AAAA" })]));
    }

    #[test]
    fn a_guest_save_takes_the_pictures_the_upload_takes_and_leaves_the_hosts_as_they_are() {
        use base64::Engine;
        let of = |mime: &str, b: &[u8]| format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(b));
        let pic = |u: &str, src: &str| json!({ "t": "image", "u": u, "src": src });
        let (png, svg) = (of("image/png", b"\x89PNG\r\n\x1a\n and the rest of it"), of("image/svg+xml", b"<svg xmlns='http://www.w3.org/2000/svg'/>"));
        let host = json!([pic("logo", &svg), { "t": "image", "src": "data:image/bmp;base64,Qk0=" }, { "t": "text", "u": "words", "src": "data:image/svg+xml,<svg/>" }]);
        for ok in [png.as_str(), &of("image/jpeg", b"\xFF\xD8\xFF\xE0 jpeg"), &of("image/gif", b"GIF89a"), &of("image/webp", b"RIFF\0\0\0\0WEBPVP8 "), &svg, "data:image/bmp;base64,Qk0=", "https://a.example/1.svg"] {
            assert!(!odd_new_picture(&host, &[pic("logo", &svg), pic("new", ok)]), "{ok}");
        }
        for odd in [of("image/svg+xml", b"<svg/>"), of("image/png", b"<svg xmlns='http://www.w3.org/2000/svg'/>"), of("image/svg+xml", b"\x89PNG\r\n\x1a\n"), "data:image/svg+xml,<svg/>".into(), svg.replacen("data", "DATA", 1), format!(" {}", of("image/bmp", b"BM"))] {
            assert!(odd_new_picture(&host, &[pic("logo", &odd)]), "{odd}");
        }
    }

    #[test]
    fn a_picture_is_known_by_its_bytes_and_a_guest_cant_name_a_host_file() {
        assert_eq!(image_mime(&[0x89, b'P', b'N', b'G', 0, 0]), Some("image/png"));
        assert_eq!(image_mime(b"<svg onload=alert(1)>"), None);
        assert_eq!(image_mime(b"%PDF-1.4"), None);
        let current = json!([{ "t": "image", "u": "a", "pdf": "/Users/host/x.pdf" }]);
        let mut incoming = vec![json!({ "t": "image", "u": "a" }), json!({ "t": "image", "u": "b", "pdf": "/etc/hosts" })];
        keep_hidden(&current, &mut incoming);
        assert_eq!(incoming[0]["pdf"], "/Users/host/x.pdf", "the host's own path is kept");
        assert!(incoming[1].get("pdf").is_none(), "a guest's invented path is dropped");
    }

    #[test]
    fn ids_are_filled_and_a_pasted_twin_gets_its_own() {
        let mut v = vec![json!({"t":"note","u":"a"}), json!({"t":"note","u":"a"}), json!({"t":"text"})];
        assert!(with_ids(&mut v));
        assert_eq!(v[0]["u"], "a");
        assert!(v[1]["u"] != "a" && v[2]["u"].is_string() && v[1]["u"] != v[2]["u"]);
        assert!(!with_ids(&mut v), "nothing to do the second time");
    }

    #[test]
    fn a_cursor_is_checked_before_anyone_is_told() {
        let c = cursor_payload(&json!({"x": 1.5, "y": -2, "pg": "p2", "sel": ["a", "b"]})).unwrap();
        assert_eq!(c, json!({"x": 1.5, "y": -2.0, "pg": "p2", "sel": ["a", "b"]}));
        assert_eq!(cursor_payload(&json!({"x": 1, "y": 2})).unwrap()["sel"], json!([]));
        assert!(cursor_payload(&json!({"x": "1", "y": 2})).is_none());
        assert!(cursor_payload(&json!({"x": 1, "y": 2, "sel": "a"})).is_none());
        assert!(cursor_payload(&json!({"x": 1, "y": 2, "sel": [1]})).is_none());
        assert!(cursor_payload(&json!({"x": 1e9, "y": 2})).is_none());
    }

    #[test]
    fn codes_are_grouped_and_typed_forms_normalize() {
        let c = new_code();
        assert_eq!(c.len(), 14);
        assert_eq!(normalize_code(&c.to_lowercase().replace('-', "")), c);
    }

    // ─── Shared chats on a shared board (T142) ──────────────────────────────
    //
    // These act as a guest: the real guest routes behind the real guest check, and every byte that comes back.

    #[derive(Clone)]
    struct Srv {
        db: SqlitePool,
        running: ActiveStreams,
        bus: tokio::sync::broadcast::Sender<crate::api::events::BusEvent>,
    }
    impl axum::extract::FromRef<Srv> for SqlitePool {
        fn from_ref(s: &Srv) -> Self { s.db.clone() }
    }
    impl axum::extract::FromRef<Srv> for ActiveStreams {
        fn from_ref(s: &Srv) -> Self { s.running.clone() }
    }

    /// `/api/guest/events` without the window it tells who's here.
    async fn events_alone(State(s): State<Srv>, Extension(ctx): Extension<GuestCtx>) -> Response {
        let shown = shown_steps(&s.db, &ctx).await;
        guest_stream(s.db, ctx, s.bus.subscribe(), shown, |_| {})
    }

    impl Srv {
        fn new(db: SqlitePool) -> Srv {
            Srv { db, running: Default::default(), bus: tokio::sync::broadcast::channel(256).0 }
        }

        async fn ask(&self, public: bool, method: &str, path: &str, token: &str, chats: &str) -> Response {
            use axum::routing::get;
            use tower::ServiceExt;
            let app = axum::Router::new()
                .route("/api/guest/me", get(me))
                .route("/api/guest/messages", get(messages))
                .route("/api/guest/board", get(board))
                .route("/api/guest/events", get(events_alone))
                .route_layer(axum::middleware::from_fn_with_state(self.db.clone(), guest_mw))
                .with_state(self.clone());
            let mut rq = axum::extract::Request::builder().method(method).uri(path).header("authorization", format!("Bearer {token}"));
            if !chats.is_empty() { rq = rq.header(CHATS_HEADER, chats); }
            let mut rq = rq.body(axum::body::Body::empty()).unwrap();
            if public { rq.extensions_mut().insert(crate::remote::funnel::PublicListener); }
            app.oneshot(rq).await.unwrap()
        }

        /// The whole answer as it leaves: status, headers, body.
        async fn raw(&self, public: bool, path: &str, token: &str, chats: &str) -> String {
            let r = self.ask(public, "GET", path, token, chats).await;
            let head = format!("{} {:?}\n", r.status().as_u16(), r.headers());
            head + &String::from_utf8(axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap().to_vec()).unwrap()
        }

        /// The board as this guest reads it.
        async fn board(&self, token: &str, chats: &str) -> Value {
            let raw = self.raw(false, "/api/guest/board", token, chats).await;
            assert!(raw.starts_with("200 "), "{raw}");
            serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap()
        }

        async fn listen(&self, public: bool, token: &str) -> Ear {
            let r = self.ask(public, "GET", "/api/guest/events", token, "").await;
            assert_eq!(r.status(), 200);
            let mut ear = Ear(r.into_body().into_data_stream());
            assert!(ear.hears().await.contains("ready"));
            ear
        }

        fn emit(&self, name: &'static str, payload: Value) {
            let _ = self.bus.send(crate::api::events::BusEvent { name, payload: payload.to_string() });
        }

        /// Everything the app says about a chat while it answers, and when it changes.
        fn turn_in(&self, chat: &str, words: &str) {
            for ev in [
                json!({ "type": "assistant_start" }),
                json!({ "type": "token", "delta": words }),
                json!({ "type": "tool_call_start", "name": "bash", "args": words }),
                json!({ "type": "assistant_saved", "message": { "id": "m", "role": "assistant", "content": words, "reasoning": words } }),
                json!({ "type": "error", "message": words }),
                json!({ "type": "done" }),
            ] {
                self.emit("stream", json!({ "chatId": chat, "event": ev }));
            }
            self.emit("chat-title-updated", json!({ "chatId": chat, "title": words }));
            self.emit("share-presence", json!({ "chatId": chat, "people": [{ "id": "x", "name": words }] }));
            self.emit("tool-approval", json!({ "chatId": chat, "args": words }));
            self.emit("goals-changed", json!({ "chatId": chat, "title": words }));
            self.emit("chats-changed", json!({ "chatId": chat, "title": words }));
        }
    }

    /// An open event stream's bytes.
    struct Ear(axum::body::BodyDataStream);
    impl Ear {
        /// What has come since, until it has been quiet a moment. Well under the 5 s tick, so an end is heard at once or not at all.
        async fn hears(&mut self) -> String {
            let mut got = String::new();
            while let Ok(Some(b)) = tokio::time::timeout(std::time::Duration::from_millis(250), self.0.next()).await {
                got += std::str::from_utf8(&b.unwrap()).unwrap();
            }
            got
        }
    }

    const ID: &str = "chat-zeppelin-id";
    /// The chat's id, title and words, and what its own shared page never shows either.
    const OF_THE_CHAT: [&str; 4] = [ID, "Zeppelin budget", "walrus-question", "walrus-answer"];
    const WITHHELD: [&str; 6] = ["deleted-zone-said", "thought-aloud", "reasoned-privately", "/Users/host/ledger.xls", "tool-found-this", "other-zone-said"];

    fn holds_none(raw: &str, words: &[&str]) {
        for w in words { assert!(!raw.contains(w), "{w} reached the guest: {raw}"); }
    }

    /// A shared board with a card of the chat ID, a card of a private chat, and a goal whose sub-agent's chat is `sub-chat-id`.
    async fn board_with_cards() -> (Srv, String) {
        let db = board_db().await;
        for (id, title) in [(ID, "Zeppelin budget"), ("sub-chat-id", "Subagent errand"), ("lead-chat-id", "Lead errand"), ("quiet-chat-id", "Quiet matters")] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, ?2, 0, 0)").bind(id).bind(title).execute(&db).await.unwrap();
        }
        let calls = r#"[{"id":"t1","type":"function","function":{"name":"bash","arguments":"{\"cmd\":\"cat /Users/host/ledger.xls\"}"}}]"#;
        for (id, role, content, calls, reasoning) in [
            ("m1", "user", "walrus-question", None, None),
            ("m2", "assistant", "<think>thought-aloud</think>walrus-answer", Some(calls), Some("reasoned-privately")),
            ("m3", "tool", "tool-found-this", None, None),
        ] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, reasoning, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)")
                .bind(id).bind(ID).bind(role).bind(content).bind(calls).bind(reasoning).execute(&db).await.unwrap();
        }
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z1', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES ('m4', ?1, 'assistant', 'other-zone-said', 'z1', 1)").bind(ID).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z2', 'Z2', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES ('m5', ?1, 'assistant', 'deleted-zone-said', 'z2', 1)").bind(ID).execute(&db).await.unwrap();
        crate::commands::zones::delete_zone_in(&db, "z2").await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_chat_id, status, created_at, updated_at) VALUES ('goal-id', 'Goal errand', 'd', '/f', 'main', 'goal/x', 'lead-chat-id', 'done', 0, 0)").execute(&db).await.unwrap();
        crate::goals::apply_plan(&db, "goal-id", &[json!("Goal step")]).await.unwrap();
        sqlx::query("UPDATE goal_items SET chat_id = 'sub-chat-id' WHERE goal_id = 'goal-id'").execute(&db).await.unwrap();
        crate::commands::boards::add_card(&db, "b", ID, &json!({ "x": 100, "y": 50 })).await.unwrap();
        crate::commands::boards::add_card(&db, "b", "quiet-chat-id", &json!({ "x": 700, "y": 50 })).await.unwrap();
        crate::commands::boards::add_goal(&db, "b", "goal-id", &json!({ "x": 10, "y": 900 })).await.unwrap();
        crate::commands::boards::add_window(&db, "b", "@ws:terminals", ID, &json!({ "x": 10, "y": 2000 })).await.unwrap();
        let share = start_board(&db, "b", None, None).await.unwrap();
        let (token, _, _) = join(&db, &share.code, "Ana", None, false).await.unwrap();
        (Srv::new(db), token)
    }

    const NOT_SHARED: [&str; 11] = [
        "quiet-chat-id", "Quiet matters", "sub-chat-id", "Subagent errand", "lead-chat-id", "Lead errand", "goal-id", "Goal errand", "Goal step", "terminals", "\"goal\"",
    ];

    /// Every route a guest can read, with this token, and the stream while everything happens in every chat.
    async fn everything(srv: &Srv, token: &str, chats: &str) -> String {
        let mut raw = String::new();
        for path in ["/api/guest/me", "/api/guest/board", "/api/guest/messages", &format!("/api/guest/messages?chatId={ID}&chat={ID}")] {
            // What the test asked with is no leak.
            raw += &srv.raw(false, path, token, chats).await;
        }
        let mut ear = srv.listen(false, token).await;
        srv.turn_in(ID, "Zeppelin budget walrus-answer chat-zeppelin-id");
        srv.turn_in("sub-chat-id", "Subagent errand sub-chat-id");
        srv.turn_in("quiet-chat-id", "Quiet matters");
        srv.emit("boards-changed", json!({ "id": "private", "deleted": false }));
        raw + &ear.hears().await
    }

    async fn chat_guest(srv: &Srv, chat: &str, name: &str) -> (String, Guest) {
        let share = start(&srv.db, chat, None, None).await.unwrap();
        let (token, g, _) = join(&srv.db, &share.code, name, None, false).await.unwrap();
        (token, g)
    }

    fn box_of(items: &Value, x: f64) -> String {
        items.as_array().unwrap().iter().find(|i| i["x"].as_f64() == Some(x)).unwrap()["u"].as_str().unwrap().to_string()
    }

    #[tokio::test]
    async fn a_guest_is_told_the_token_limit_stopped_the_chat_and_none_of_its_numbers() {
        let (srv, _) = board_with_cards().await;
        let (token, _) = chat_guest(&srv, ID, "Bo").await;
        assert!(srv.raw(false, "/api/guest/me", &token, "").await.contains(r#""limited":false"#));
        sqlx::query("UPDATE chats SET spend_limit = 732198465 WHERE id = ?1").bind(ID).execute(&srv.db).await.unwrap();
        crate::events::record(&srv.db, ID, Some("t"), None, "turn_start", "x", None).await;
        crate::events::record(&srv.db, ID, Some("t"), None, "spend_limit", "x", Some(json!({ "spent": 864209753, "cap": 732198465, "midTurn": false }))).await;
        let me = srv.raw(false, "/api/guest/me", &token, "").await;
        assert!(me.contains(r#""limited":true"#), "{me}");
        holds_none(&me, &["732198465", "864209753"]);
    }

    #[tokio::test]
    async fn a_chat_on_a_shared_board_stays_private_until_it_is_shared_too_and_the_guest_is_in_it() {
        let (srv, ana) = board_with_cards().await;
        let rooms: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_shares WHERE board_id IS NULL").fetch_one(&srv.db).await.unwrap();
        assert_eq!(rooms, 0, "sharing a board shares no chat");

        // Not shared, whatever the guest claims: the chat's id guessed, a made-up token, their own board's token, rubbish.
        for claim in ["", ID, "forged", &ana, ",,, ,", &format!("{ID},{ana},x")] {
            let raw = everything(&srv, &ana, claim).await;
            holds_none(&raw, &OF_THE_CHAT);
            holds_none(&raw, &NOT_SHARED);
            assert!(raw.contains(r#""openChats":{}"#), "{raw}");
        }
        let before = srv.raw(false, "/api/guest/board", &ana, "").await;

        // Shared, and Ben is in it: to Ana nothing whatever changes, not one byte, not with its code or its share's id.
        let (ben, _) = chat_guest(&srv, ID, "Ben").await;
        let share = active(&srv.db, ID).await.unwrap().unwrap();
        for claim in ["", ID, &share.code, &share.id] {
            assert_eq!(srv.raw(false, "/api/guest/board", &ana, claim).await, before);
            holds_none(&everything(&srv, &ana, claim).await, &OF_THE_CHAT);
        }

        // Ana joins the chat by its own link: its one box is named, and the rest of the board is as it was.
        let (mine, _) = chat_guest(&srv, ID, "Ana").await;
        let seen = srv.board(&ana, &format!("forged,{mine}")).await;
        let u = box_of(&seen["board"]["items"], 100.0);
        assert_eq!(seen["openChats"], json!({ u: ID }), "not the terminal window about the same chat");
        let plain = srv.board(&ana, "").await;
        assert_eq!(seen["board"], plain["board"], "the boxes are the same boxes");
        let raw = srv.raw(false, "/api/guest/board", &ana, &mine).await;
        holds_none(&raw, &OF_THE_CHAT[1..]);
        holds_none(&raw, &NOT_SHARED);

        // The chat itself comes from its own page's routes, with its own token: the same bytes as Ben's page gets.
        let read = srv.raw(false, "/api/guest/messages", &mine, "").await;
        assert!(read.contains("walrus-question") && read.contains("walrus-answer"), "{read}");
        holds_none(&read, &WITHHELD);
        assert_eq!(read, srv.raw(false, "/api/guest/messages", &ben, "").await);
        // The board's token reads none of it, and the chat's token opens no board.
        holds_none(&srv.raw(false, "/api/guest/messages", &ana, &mine).await, &OF_THE_CHAT);
        assert!(srv.raw(false, "/api/guest/board", &mine, &mine).await.starts_with("404 "));

        // The board's own stream still says nothing of the chat; the chat's own says what its page shows.
        let (mut on_board, mut on_chat) = (srv.listen(false, &ana).await, srv.listen(false, &mine).await);
        srv.turn_in(ID, "walrus-live");
        srv.turn_in("quiet-chat-id", "Quiet matters");
        holds_none(&on_board.hears().await, &["walrus-live", ID]);
        let live = on_chat.hears().await;
        assert!(live.contains("walrus-live") && !live.contains("tool_call_start") && !live.contains("tool-approval") && !live.contains("args"), "{live}");
        holds_none(&live, &NOT_SHARED);

        // The board's agent, which a guest may ask, reads it as a private chat still. A joined app keeps an empty box.
        let b = crate::commands::boards::get(&srv.db, "b").await.unwrap();
        holds_none(&crate::tools::boards::read_text_for(&share_room(&srv.db).await, &b), &OF_THE_CHAT);
        holds_none(&crate::remote::joined::clean_items(&seen["board"]["items"]).to_string(), &OF_THE_CHAT);
    }

    #[tokio::test]
    async fn a_guests_page_reads_again_when_words_already_said_are_edited_or_deleted() {
        let (srv, _) = board_with_cards().await;
        let (mine, _) = chat_guest(&srv, ID, "Ana").await;
        let (other, _) = chat_guest(&srv, "quiet-chat-id", "Ben").await;
        let (mut ana, mut ben) = (srv.listen(false, &mine).await, srv.listen(false, &other).await);
        let id: String = sqlx::query_scalar("SELECT id FROM messages WHERE chat_id = ?1 AND role = 'assistant' LIMIT 1").bind(ID).fetch_one(&srv.db).await.unwrap();
        crate::commands::messages::set_text(&srv.db, ID, &id, "better words".into()).await.unwrap();
        assert!(ana.hears().await.contains("event: lagged"), "edited");
        assert!(srv.raw(false, "/api/guest/messages", &mine, "").await.contains("better words"));
        crate::commands::chats::delete_from(&srv.db, ID, &id).await.unwrap();
        assert!(ana.hears().await.contains("event: lagged"), "deleted");
        assert_eq!(ben.hears().await, "", "another chat's guest is told nothing");
    }

    #[tokio::test]
    async fn ending_removing_locking_or_deleting_closes_the_chat_at_once_for_a_guest_already_in() {
        // Each way out, as its command makes it: what it does to the database, then the event it emits (none, for a deletion).
        for way in ["end", "remove", "lock", "delete"] {
            let (srv, ana) = board_with_cards().await;
            let (mine, me) = chat_guest(&srv, ID, "Ana").await;
            let untouched = srv.board(&ana, "").await;
            assert_eq!(srv.board(&ana, &mine).await["openChats"].as_object().unwrap().len(), 1);
            let mut waiting = srv.listen(false, &mine).await;
            let mut busy = srv.listen(false, &mine).await;
            let mut on_board = srv.listen(false, &ana).await;
            srv.turn_in(ID, "walrus-before");
            assert!(busy.hears().await.contains("walrus-before") && waiting.hears().await.contains("walrus-before"));
            match way {
                "end" => end(&srv.db, ID).await.unwrap(),
                "remove" => { remove_guest(&srv.db, ID, &me.id).await.unwrap(); }
                "lock" => { sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = ?1").bind(ID).execute(&srv.db).await.unwrap(); }
                _ => {
                    sqlx::query("DELETE FROM chats WHERE id = ?1").bind(ID).execute(&srv.db).await.unwrap();
                    crate::commands::chats::after_delete(&srv.db, ID).await;
                    // Told by nothing but the deletion itself.
                    assert!(waiting.hears().await.contains("event: ended"), "a stream with nothing to say ends too");
                }
            }
            // A turn still running says more before anyone is told of the end: none of it goes out.
            srv.turn_in(ID, "walrus-after");
            let said = busy.hears().await;
            assert!(said.contains("event: ended"), "{way}: {said}");
            holds_none(&said, &["walrus-after"]);
            holds_none(&(waiting.hears().await + &on_board.hears().await), &["walrus-after", "walrus-before", ID]);
            // Reads: the box is private again, the chat's own routes refuse.
            assert_eq!(srv.board(&ana, &mine).await, untouched, "{way}");
            for path in ["/api/guest/messages", "/api/guest/me", "/api/guest/events"] {
                let raw = srv.raw(false, path, &mine, "").await;
                assert!(raw.starts_with(if way == "lock" { "423 " } else { "401 " }), "{way}: {raw}");
                holds_none(&raw, &OF_THE_CHAT);
            }
            if way == "end" {
                // Shared again: a new share, and the old token is still no part of it.
                start(&srv.db, ID, None, None).await.unwrap();
                assert_eq!(srv.board(&ana, &mine).await, untouched);
            }
        }
    }

    #[tokio::test]
    async fn a_changed_share_keeps_who_is_in_and_a_board_that_stops_takes_its_boxes_with_it() {
        let (srv, ana) = board_with_cards().await;
        let (mine, _) = chat_guest(&srv, ID, "Ana").await;
        // A new link and a new limit: those already in stay, as on the chat's page.
        update(&srv.db, ID, Some(2.0), Some(1), true).await.unwrap();
        assert_eq!(srv.board(&ana, &mine).await["openChats"].as_object().unwrap().len(), 1);
        // The board's share ends, by its command or by the board's deletion: its guest is out at once; the chat's own share goes on by itself.
        let mut on_board = srv.listen(false, &ana).await;
        crate::commands::boards::delete(&srv.db, "b").await.unwrap();
        srv.emit("boards-changed", json!({ "id": "b", "deleted": true }));
        assert!(on_board.hears().await.contains("event: ended"));
        let raw = srv.raw(false, "/api/guest/board", &ana, &mine).await;
        assert!(raw.starts_with("401 "), "{raw}");
        holds_none(&raw, &OF_THE_CHAT);
        assert!(srv.raw(false, "/api/guest/messages", &mine, "").await.contains("walrus-answer"));

        let (srv, ana) = board_with_cards().await;
        let (mine, _) = chat_guest(&srv, ID, "Ana").await;
        end(&srv.db, &share_room(&srv.db).await).await.unwrap();
        assert!(srv.raw(false, "/api/guest/board", &ana, &mine).await.starts_with("401 "));
    }

    #[tokio::test]
    async fn a_goals_box_stays_shut_even_when_its_sub_agents_chat_is_shared() {
        let (srv, ana) = board_with_cards().await;
        let (sub, _) = chat_guest(&srv, "sub-chat-id", "Ana").await;
        let raw = everything(&srv, &ana, &sub).await;
        assert!(raw.contains(r#""openChats":{}"#), "the goal's box is no box of that chat");
        holds_none(&raw, &NOT_SHARED);
        // With a card of its own, that card opens; the goal's box beside it does not, nor says it is one.
        crate::commands::boards::add_card(&srv.db, "b", "sub-chat-id", &json!({ "x": 5000, "y": 50 })).await.unwrap();
        let v = srv.board(&ana, &sub).await;
        assert_eq!(v["openChats"], json!({ box_of(&v["board"]["items"], 5000.0): "sub-chat-id" }));
        holds_none(&v.to_string(), &["Subagent errand", "lead-chat-id", "Lead errand", "goal-id", "Goal errand", "Goal step", "\"goal\""]);
        // A card a frame's rule placed is not on a guest's board, so it is not named either.
        let mut items = crate::commands::boards::get(&srv.db, "b").await.unwrap().items.unwrap();
        items.as_array_mut().unwrap().iter_mut().filter(|i| i["chat"] == "sub-chat-id").for_each(|i| i["rf"] = json!("f1"));
        sqlx::query("UPDATE boards SET items = ?1 WHERE id = 'b'").bind(items.to_string()).execute(&srv.db).await.unwrap();
        assert_eq!(srv.board(&ana, &sub).await["openChats"], json!({}));
    }

    #[tokio::test]
    async fn another_boards_guest_token_opens_no_box() {
        let (srv, ana) = board_with_cards().await;
        // The room chat of another shared board, put on this one as a card: its guests are that board's, not a chat's.
        let other = start_board(&srv.db, "private", None, None).await.unwrap();
        let (token, _, _) = join(&srv.db, &other.code, "Ana", None, false).await.unwrap();
        crate::commands::boards::add_card(&srv.db, "b", &other.chat_id, &json!({ "x": 5000, "y": 50 })).await.unwrap();
        let raw = srv.raw(false, "/api/guest/board", &ana, &token).await;
        assert!(raw.contains(r#""openChats":{}"#), "{raw}");
        holds_none(&raw, &[&other.chat_id, "Mine"]);
    }

    #[tokio::test]
    async fn over_the_public_link_only_a_public_chat_opens_and_only_while_it_is_public() {
        let (srv, ana) = board_with_cards().await;
        let (mine, _) = chat_guest(&srv, ID, "Ana").await;
        // The set of public chats is the app's own, shared by every test: this chat gets a name of its own in it.
        let id = new_id();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 'Open to all', 0, 0)").bind(&id).execute(&srv.db).await.unwrap();
        crate::commands::boards::add_card(&srv.db, "b", &id, &json!({ "x": 5000, "y": 50 })).await.unwrap();
        let (open, _) = chat_guest(&srv, &id, "Ana").await;
        let room = share_room(&srv.db).await;
        assert!(srv.raw(true, "/api/guest/board", &ana, &open).await.starts_with("401 "), "the board isn't public");
        crate::remote::funnel::mark_public(&room, true);
        let both = format!("{mine},{open}");
        assert!(srv.raw(true, "/api/guest/board", &ana, &both).await.contains(r#""openChats":{}"#), "neither chat is");
        crate::remote::funnel::mark_public(&id, true);
        let raw = srv.raw(true, "/api/guest/board", &ana, &both).await;
        assert!(raw.contains(&id));
        holds_none(&raw, &OF_THE_CHAT);
        // Taken off the public link: whoever came by it is out, on reads and on a stream already open.
        let mut ear = srv.listen(true, &open).await;
        crate::remote::funnel::mark_public(&id, false);
        srv.turn_in(&id, "said-later");
        let said = ear.hears().await;
        assert!(said.contains("event: ended") && !said.contains("said-later"), "{said}");
        assert!(srv.raw(true, "/api/guest/board", &ana, &both).await.contains(r#""openChats":{}"#));
        assert!(srv.raw(true, "/api/guest/messages", &open, "").await.starts_with("401 "));
        crate::remote::funnel::mark_public(&room, false);
    }
}
