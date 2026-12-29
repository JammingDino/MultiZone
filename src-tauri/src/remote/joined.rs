//! Live sharing phase 4 (docs/designs/live-sharing.md): this app as a guest of another
//! MultiZone app's shared board. Only the host's `/api/guest/…` routes are ever called, with
//! the guest token, so the host's guest limits all apply (view-only, link expiry, removal).
//! The local board row is a copy at the host's revision: `commands::boards::get` and `update`
//! read and save through the host while the share is live (the window's `LiveSync` merges as
//! for any shared board), and the copy is read-only once the share has ended.
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use futures_util::{FutureExt, StreamExt};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter};

use crate::error::{AppError, AppResult};

pub const ENDED: &str = "The share has ended: this copy is read-only.";
pub const TOO_BIG: &str = "That picture is over 4 MB, the most the host takes from a guest. Make it smaller and add it again.";
/// How a board too big to read here is said, before the sizes.
const TOO_BIG_BOARD: &str = "This shared board is too big";
/// The most a host's answer may weigh with its pictures, whatever the person allows their own boards.
const MOST: usize = 512 << 20;
const SETTINGS: &str = "A joined board's settings are the host's: change them there.";

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Set at startup: the host's events are relayed into this app's windows.
pub fn set_app(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

#[derive(Debug, PartialEq)]
pub struct Link {
    /// `scheme://host[:port]`: every call goes to `<base>/api/guest/…`.
    pub base: String,
    pub code: String,
}

/// A board's share link, `http(s)://host[:port]/guest/board#CODE`, as the host's address and the code.
pub fn parse_link(s: &str) -> AppResult<Link> {
    let bad = || AppError::Invalid("Paste the board's share link, like http://100.101.102.103:8765/guest/board#ABCD-EFGH-JKMN".into());
    let u = reqwest::Url::parse(s.trim()).map_err(|_| bad())?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() || !u.username().is_empty() || u.password().is_some() {
        return Err(bad());
    }
    match u.path().trim_end_matches('/') {
        "/guest/board" => {}
        "/guest" => return Err(AppError::Invalid("That link is for a shared chat: open it in a browser. The app joins shared boards.".into())),
        _ => return Err(bad()),
    }
    let code = u.fragment().unwrap_or("").trim().to_string();
    if code.is_empty() || code.len() > 64 || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(bad());
    }
    Ok(Link { base: u.origin().ascii_serialization(), code })
}

#[derive(Clone, Debug)]
pub struct Joined {
    pub board_id: String,
    pub base: String,
    pub guest_id: String,
    pub name: String,
    pub chat_id: Option<String>,
    pub ended: bool,
}

/// The board's link to its host, if it is a joined board.
pub async fn get(db: &SqlitePool, board_id: &str) -> Option<Joined> {
    let r: Option<(String, String, String, Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT host, guest_id, name, chat_id, ended_at FROM joined_boards WHERE board_id = ?1")
            .bind(board_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    r.map(|(base, guest_id, name, chat_id, ended)| Joined { board_id: board_id.into(), base, guest_id, name, chat_id, ended: ended.is_some() })
}

/// What the window is told about a joined board (`Board.joined`).
pub fn view(j: &Joined) -> Value {
    json!({ "host": j.base, "name": j.name, "chatId": j.chat_id, "ended": j.ended, "unread": crate::secret_store::is_unread(&key(&j.board_id)), "tooBig": too_big(&j.board_id) })
}

/// The joined board a chat is the local room of: your agent draws there, and only there,
/// with the guest-safe tools (the board's text is someone else's). Still pinned after the share ends.
/// So it is for a whole turn, also when the board is left while it runs.
pub async fn room(db: &SqlitePool, chat_id: &str) -> Option<String> {
    let running = ROOM_TURNS.lock().unwrap_or_else(|e| e.into_inner()).get(chat_id).cloned();
    if running.is_some() { return running; }
    room_now(db, chat_id).await.ok().flatten()
}

async fn room_now(db: &SqlitePool, chat_id: &str) -> AppResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT board_id FROM joined_boards WHERE chat_id = ?1").bind(chat_id).fetch_optional(db).await?)
}

/// The rooms answering now, each with its board.
static ROOM_TURNS: std::sync::LazyLock<Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

/// Marks a chat's turn as one in a joined board's room while it is held.
#[derive(Debug)]
pub struct RoomTurn(String);

impl RoomTurn {
    /// `None` in any other chat. An error where that can't be told: such a turn doesn't begin.
    pub async fn enter(db: &SqlitePool, chat_id: &str) -> AppResult<Option<RoomTurn>> {
        let Some(board) = room_now(db, chat_id).await? else { return Ok(None) };
        ROOM_TURNS.lock().unwrap_or_else(|e| e.into_inner()).insert(chat_id.to_string(), board);
        Ok(Some(RoomTurn(chat_id.to_string())))
    }
}

impl Drop for RoomTurn {
    fn drop(&mut self) {
        ROOM_TURNS.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

fn key(board_id: &str) -> String {
    format!("joined-board:{board_id}")
}

fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    // No overall timeout here: the event stream stays open; each plain call sets its own.
    // No redirects: a host answers for itself, and never sends this app to another address on its own network.
    C.get_or_init(|| reqwest::Client::builder().connect_timeout(Duration::from_secs(5)).redirect(reqwest::redirect::Policy::none()).build().unwrap_or_default())
}

/// The host's answer, read no further than the biggest board could be (`None`: it can't be read).
async fn answer(mut r: reqwest::Response) -> AppResult<Option<Value>> {
    let most = crate::api::board_body().min(MOST);
    let Ok((body, more)) = crate::tools::web_util::read_up_to(&mut r, most).await else { return Ok(None) };
    if more {
        return Err(AppError::Invalid(format!("{TOO_BIG_BOARD}: over {} MB with its pictures. Ask its host to make it smaller.", most >> 20)));
    }
    let Ok(text) = String::from_utf8(body) else { return Ok(None) };
    // Before it is taken apart: that takes many times the room of its text. (A little over: `fit` says to the byte.)
    fits(crate::commands::boards::stored_len(&text).saturating_sub(1 << 20))?;
    Ok(serde_json::from_str(&text).ok())
}

/// Whether a board of so many bytes, its pictures not counted, is one the person's own limit has room for.
fn fits(bytes: usize) -> AppResult<()> {
    let most = crate::commands::boards::max_bytes();
    if bytes <= most { return Ok(()); }
    Err(AppError::Invalid(format!("{TOO_BIG_BOARD}: {:.1} MB, and your boards hold up to {} MB. Raise that in Settings → Boards, or ask its host to make it smaller.", bytes as f64 / 1048576.0, most >> 20)))
}

/// The boards the host made too big to read here, with what is said of it.
static TOO_BIG_NOW: std::sync::LazyLock<Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

fn too_big(board_id: &str) -> Option<String> {
    TOO_BIG_NOW.lock().unwrap_or_else(|e| e.into_inner()).get(board_id).cloned()
}

fn unreachable(base: &str) -> AppError {
    AppError::Other(format!("Couldn't reach the host at {base}: edits wait until it is back."))
}

/// The host's own words, cut short (what a host sends is untrusted).
fn host_error(v: &Value, status: reqwest::StatusCode) -> AppError {
    AppError::Invalid(v["error"].as_str().map(|e| e.chars().take(300).collect()).unwrap_or_else(|| format!("The host answered {status}")))
}

/// One call to a guest route of the host. 401 means the share ended or we were removed.
async fn call(db: &SqlitePool, j: &Joined, method: reqwest::Method, path: &str, body: Option<Value>) -> AppResult<Value> {
    call_with(db, j, method, path, |rq| match body {
        Some(b) => rq.json(&b),
        None => rq,
    })
    .await
}

async fn call_with(db: &SqlitePool, j: &Joined, method: reqwest::Method, path: &str, with: impl FnOnce(reqwest::RequestBuilder) -> reqwest::RequestBuilder) -> AppResult<Value> {
    debug_assert!(path.starts_with("/api/guest/"));
    if j.ended {
        return Err(AppError::Invalid(ENDED.into()));
    }
    let Some(token) = crate::secret_store::get(db, &key(&j.board_id)).await? else {
        end(db, &j.board_id).await; // no token to speak with: read-only, said plainly
        return Err(AppError::Invalid(ENDED.into()));
    };
    let rq = with(http().request(method, format!("{}{path}", j.base)).bearer_auth(token).timeout(Duration::from_secs(30)));
    let r = rq.send().await.map_err(|_| unreachable(&j.base))?;
    let status = r.status();
    let v = answer(r).await?.unwrap_or(Value::Null);
    match status.as_u16() {
        200..=299 => Ok(v),
        401 => {
            end(db, &j.board_id).await;
            Err(AppError::Invalid(ENDED.into()))
        }
        // On the message route a 409 is "the agent is still answering", in the host's own words, not a stale board.
        409 if path != "/api/guest/messages" => Err(AppError::Conflict(crate::commands::boards::STALE.into())),
        _ => Err(host_error(&v, status)),
    }
}

/// The share is over: the copy turns read-only and the token is forgotten.
pub async fn end(db: &SqlitePool, board_id: &str) {
    let _ = sqlx::query("UPDATE joined_boards SET ended_at = COALESCE(ended_at, ?2) WHERE board_id = ?1")
        .bind(board_id)
        .bind(crate::commands::now_ts())
        .execute(db)
        .await;
    let _ = crate::secret_store::delete(db, &key(board_id)).await;
}

/// Leaving: the token goes (the board row, and with it the join, is deleted by the caller).
pub async fn forget(db: &SqlitePool, board_id: &str) {
    TOO_BIG_NOW.lock().unwrap_or_else(|e| e.into_inner()).remove(board_id);
    let _ = crate::secret_store::delete(db, &key(board_id)).await;
}

/// What the host sent, as items fit to keep: checked like any save, no `pdf` path
/// (this app's Everything reads the file a path names), a chat card only as the empty box it is to a guest, and a
/// picture from the web waits for a press.
pub fn clean_items(items: &Value) -> Value {
    let mut items: Vec<Value> = items.as_array().into_iter().flatten().filter_map(for_the_copy).collect();
    crate::remote::share::hold_web_pictures(&Value::Null, &mut items);
    Value::Array(items)
}

/// `share::for_others`, keeping a notebook's id: a host on 0.23.10 doesn't put it back on a save, and its next redraw
/// would draw the pages a second time. Not for guests.
fn for_the_copy(i: &Value) -> Option<Value> {
    let mut o = crate::remote::share::for_others(i)?;
    if let Some(nb) = i.get("nb") { o["nb"] = nb.clone(); }
    Some(o)
}

/// The items and pages as the copy keeps them, if they are no more than the person lets a board of their own be.
fn fit(items: &Value, pages: Option<&Value>) -> AppResult<(String, Option<String>)> {
    let items = crate::commands::boards::items_text_over(&clean_items(items), usize::MAX)?;
    fits(crate::commands::boards::stored_len(&items))?;
    let (n, most) = (pages.and_then(Value::as_array).map_or(0, Vec::len), crate::commands::boards::max_pages());
    if n > most {
        return Err(AppError::Invalid(format!("{TOO_BIG_BOARD}: {n} pages, and your boards hold up to {most}. Raise that in Settings → Boards, or ask its host to make it smaller.")));
    }
    let pages = match pages {
        Some(p) => crate::commands::boards::pages_text(&json!({ "pages": p }), usize::MAX)?,
        None => None,
    };
    Ok((items, pages))
}

/// Write the local copy at the host's revision (no version kept, no event: the caller says).
async fn mirror(db: &SqlitePool, board_id: &str, items: &Value, pages: Option<&Value>, title: Option<&str>, rev: i64) -> AppResult<()> {
    keep(db, board_id, fit(items, pages)?, title, rev).await
}

async fn keep(db: &SqlitePool, board_id: &str, (items, pages): (String, Option<String>), title: Option<&str>, rev: i64) -> AppResult<()> {
    let title = title.map(str::trim).filter(|t| !t.is_empty()).map(|t| t.chars().take(200).collect::<String>());
    sqlx::query("UPDATE boards SET items = ?2, pages = COALESCE(?3, pages), title = COALESCE(?4, title), updated_at = ?5,
         drawn_at = CASE WHEN items = ?2 AND pages = COALESCE(?3, pages) THEN COALESCE(drawn_at, updated_at) END WHERE id = ?1")
        .bind(board_id)
        .bind(items)
        .bind(pages)
        .bind(title)
        .bind(rev)
        .execute(db)
        .await?;
    Ok(())
}

/// Read the host's board into the local copy.
pub async fn fetch(db: &SqlitePool, j: &Joined) -> AppResult<()> {
    ensure_relay(db, j);
    let done = fetch_now(db, j).await;
    let mut big = TOO_BIG_NOW.lock().unwrap_or_else(|e| e.into_inner());
    match &done {
        Ok(()) => { big.remove(&j.board_id); }
        Err(AppError::Invalid(why)) if why.starts_with(TOO_BIG_BOARD) => { big.insert(j.board_id.clone(), why.clone()); }
        Err(_) => {}
    }
    drop(big);
    done
}

async fn fetch_now(db: &SqlitePool, j: &Joined) -> AppResult<()> {
    let v = call(db, j, reqwest::Method::GET, "/api/guest/board", None).await?;
    let b = &v["board"];
    let rev = b["updatedAt"].as_i64().ok_or_else(|| AppError::Invalid("The host sent no board".into()))?;
    mirror(db, &j.board_id, &b["items"], b.get("pages").filter(|p| p.is_array()), b["title"].as_str(), rev).await
}

/// A save of the joined board (`commands::boards::update`): items and pages go to the host,
/// naming the revision they were made from; 409 (someone saved first) comes back as `Conflict`.
pub async fn save(db: &SqlitePool, j: &Joined, body: &Value) -> AppResult<()> {
    if j.ended {
        return Err(AppError::Invalid(ENDED.into()));
    }
    if body.get("items").is_none() && body.get("pages").is_none() {
        return Err(AppError::Invalid(SETTINGS.into()));
    }
    // The copy is not the host's board as it is: a save from it would be refused as stale for ever.
    if too_big(&j.board_id).is_some() {
        fetch(db, j).await?;
    }
    let (items, pages, rev): (String, String, i64) =
        sqlx::query_as("SELECT items, pages, updated_at FROM boards WHERE id = ?1").bind(&j.board_id).fetch_one(db).await?;
    let items = without_own_cards(body.get("items").cloned().unwrap_or_else(|| serde_json::from_str(&items).unwrap_or(json!([]))));
    let pages = body.get("pages").cloned().unwrap_or_else(|| serde_json::from_str(&pages).unwrap_or(json!([])));
    let base = body.get("baseRev").and_then(Value::as_i64).unwrap_or(rev);
    // A new picture (or PDF page) goes through the host's picture route, under its 4 MB guest limit, never in the save.
    let have: Value = serde_json::from_str(&sqlx::query_scalar::<_, String>("SELECT items FROM boards WHERE id = ?1").bind(&j.board_id).fetch_one(db).await?).unwrap_or(json!([]));
    let fresh = new_pictures(&have, items.as_array().map(Vec::as_slice).unwrap_or(&[]));
    if !fresh.is_empty() {
        for it in &fresh {
            upload_picture(db, j, it).await?;
        }
        fetch(db, j).await?; // the host's board now has them, under the same `u`: the window merges and saves again
        return Err(AppError::Conflict(crate::commands::boards::STALE.into()));
    }
    let copy = fit(&items, Some(&pages))?; // before the host has it
    let v = call(db, j, reqwest::Method::PUT, "/api/guest/board", Some(json!({ "items": items, "pages": pages, "baseRev": base, "knows": body.get("knows") }))).await?;
    let rev = v["rev"].as_i64().ok_or_else(|| AppError::Invalid("The host sent no revision".into()))?;
    keep(db, &j.board_id, copy, None, rev).await
}

/// A joined board's items without this app's own cards (a chat card, a goal, a widget, a window): the host keeps none of
/// them from a guest (share.rs keep_hidden), and their chat, goal, filter or tab would have gone to it on the way. The
/// host's own cards are here as empty private boxes, which stay. The rest goes as it would to anyone (share.rs for_others).
pub fn without_own_cards(items: Value) -> Value {
    match items {
        Value::Array(a) => Value::Array(a.iter().filter(|i| !crate::remote::share::is_card(i) || (i["t"] == "chat" && i["chat"] == "")).filter_map(for_the_copy).collect()),
        v => v,
    }
}

/// Pictures in a save the host does not have yet (by `u`): picture items carrying their bytes inline.
pub fn new_pictures(have: &Value, items: &[Value]) -> Vec<Value> {
    let known: HashSet<&str> = have.as_array().map(|a| a.iter().filter_map(|i| i["u"].as_str()).collect()).unwrap_or_default();
    items
        .iter()
        .filter(|i| i["t"] == "image" && i["src"].as_str().is_some_and(|s| s.starts_with("data:")) && !i["u"].as_str().is_some_and(|u| known.contains(u)))
        .cloned()
        .collect()
}

/// The bytes of a `data:…;base64,…` picture, refused over the host's guest limit before anything is sent.
pub fn picture_bytes(src: &str) -> AppResult<Vec<u8>> {
    use base64::Engine;
    let b64 = src.split_once(";base64,").map(|x| x.1).ok_or_else(|| AppError::Invalid("That picture can't be sent to the host.".into()))?;
    // 4 MB of bytes is at most this much text: refuse before decoding.
    if b64.len() > crate::remote::share::MAX_GUEST_IMAGE / 3 * 4 + 4 {
        return Err(AppError::Invalid(TOO_BIG.into()));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| AppError::Invalid("That picture can't be sent to the host.".into()))?;
    if bytes.len() > crate::remote::share::MAX_GUEST_IMAGE {
        return Err(AppError::Invalid(TOO_BIG.into()));
    }
    Ok(bytes)
}

async fn upload_picture(db: &SqlitePool, j: &Joined, it: &Value) -> AppResult<()> {
    let bytes = picture_bytes(it["src"].as_str().unwrap_or_default())?;
    let mut q: Vec<(&str, String)> = ["x", "y", "w", "h"].iter().filter_map(|k| Some((*k, it[*k].as_f64()?.to_string()))).collect();
    for k in ["u", "pg"] {
        if let Some(v) = it[k].as_str() {
            q.push((k, v.to_string()));
        }
    }
    call_with(db, j, reqwest::Method::POST, "/api/guest/board/image", |rq| rq.query(&q).body(bytes)).await.map(|_| ())
}

/// This app's cursor (or its agent's) on the host's board.
pub async fn cursor(db: &SqlitePool, j: &Joined, c: Value) -> AppResult<()> {
    call(db, j, reqwest::Method::POST, "/api/guest/board/cursor", Some(c)).await.map(|_| ())
}

/// The joins and questions no answer came to, each with the key it went out under.
static UNHEARD: std::sync::LazyLock<Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

/// The key `what` goes out under: the one it had when it is sent again after no answer came, so the host doesn't do it twice.
fn once_key(what: &str) -> String {
    UNHEARD.lock().unwrap_or_else(|e| e.into_inner()).entry(what.to_string()).or_insert_with(crate::commands::new_id).clone()
}

/// An answer came: the next one like it is another.
fn heard(key: &str) {
    UNHEARD.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, k| k != key);
}

/// A question for the host's agent, through the guest message route: the host's room chat, its models,
/// its guest limits. A refusal (402 cap, 403 view-only, 409 still answering, 400) is the host's own plain words.
pub async fn ask(db: &SqlitePool, j: &Joined, text: &str) -> AppResult<()> {
    let key = once_key(&format!("{} {text}", j.board_id));
    let done = call_with(db, j, reqwest::Method::POST, "/api/guest/messages", |rq| rq.header(crate::api::ONCE_KEY, &key).json(&json!({ "text": text }))).await;
    if !matches!(done, Err(AppError::Other(_))) { heard(&key); }
    done.map(|_| ())
}

/// The host's room chat as this guest sees it (what a re-read after a dropped stream needs).
pub async fn host_chat(db: &SqlitePool, j: &Joined) -> AppResult<Value> {
    let me = call(db, j, reqwest::Method::GET, "/api/guest/me", None).await?;
    let msgs = call(db, j, reqwest::Method::GET, "/api/guest/messages", None).await?;
    Ok(json!({ "busy": me["busy"], "spentUsd": me["spentUsd"], "capUsd": me["capUsd"], "capped": me["capped"], "limited": me["limited"], "canEdit": me["me"]["canEdit"], "messages": msgs }))
}

/// Join a shared board from its link: a guest of the host, a local copy, and a local chat
/// where this app's own agent answers and draws. → `{boardId, chatId}`
pub async fn join(db: &SqlitePool, link: &str, name: &str) -> AppResult<Value> {
    let l = parse_link(link)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Invalid("Give your name: the others see it beside your cursor.".into()));
    }
    let once = once_key(&format!("{} {} {name}", l.base, l.code));
    let r = http()
        .post(format!("{}/api/guest/join", l.base))
        .header(crate::api::ONCE_KEY, &once)
        .json(&json!({ "code": l.code, "name": name }))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| unreachable(&l.base))?;
    let status = r.status();
    let v = match answer(r).await? {
        Some(v) => v,
        None if status.is_success() => return Err(unreachable(&l.base)),
        None => Value::Null,
    };
    if !status.is_success() {
        heard(&once);
        return Err(host_error(&v, status));
    }
    let (Some(token), Some(guest_id)) = (v["token"].as_str(), v["guestId"].as_str()) else { return Err(host_error(&v, status)) };
    if v["boardId"].as_str().is_none() {
        return Err(AppError::Invalid("That link is for a shared chat: open it in a browser. The app joins shared boards.".into()));
    }
    let r = http().get(format!("{}/api/guest/board", l.base)).bearer_auth(token).timeout(Duration::from_secs(10)).send().await.map_err(|_| unreachable(&l.base))?;
    let status = r.status();
    let v2 = answer(r).await?.unwrap_or(Value::Null);
    if !status.is_success() {
        heard(&once);
        return Err(host_error(&v2, status));
    }
    let b = &v2["board"];
    let rev = b["updatedAt"].as_i64().ok_or_else(|| AppError::Invalid("The host sent no board".into()))?;
    let copy = fit(&b["items"], b.get("pages").filter(|p| p.is_array()))?; // before anything is made for it
    let title = b["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).unwrap_or("Shared board").chars().take(200).collect::<String>();
    let board = crate::commands::boards::create(db, &json!({ "title": title })).await?.id;
    let mut chat = None;
    let kept = async {
        crate::secret_store::set(db, &key(&board), token).await?;
        // The zone a new chat gets in the window (Settings' default zone), as a shared board's room chat does.
        let zone: Option<String> = sqlx::query_scalar("SELECT z.id FROM settings s JOIN zones z ON z.id = s.value WHERE s.key = 'default_zone_id'").fetch_optional(db).await?;
        let chat = chat.insert(crate::commands::chats::insert_titled_chat(db, zone, None, Some(&format!("{title} · joined board"))).await?.id);
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, chat_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
            .bind(&board)
            .bind(&l.base)
            .bind(guest_id)
            .bind(v["name"].as_str().unwrap_or(name).chars().take(200).collect::<String>())
            .bind(&*chat)
            .bind(crate::commands::now_ts())
            .execute(db)
            .await?;
        keep(db, &board, copy, None, rev).await
    }
    .await;
    if let Err(e) = kept {
        // Not joined after all: no empty board, chat or token stays behind for each try.
        forget(db, &board).await;
        let _ = crate::commands::boards::delete(db, &board).await;
        if let Some(chat) = &chat {
            let _ = crate::commands::chats::delete_row(db, chat).await;
            crate::commands::chats::after_delete(db, chat).await;
        }
        return Err(e);
    }
    heard(&once); // not before: tried again after a board that never came or couldn't be kept, it is the same guest
    if let Some(j) = get(db, &board).await {
        ensure_relay(db, &j);
    }
    Ok(json!({ "boardId": board, "chatId": chat }))
}

fn relays() -> &'static Mutex<HashSet<String>> {
    static R: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// A stream silent for this long is dead (the computer slept, the network changed): the host says something every few seconds.
const QUIET: Duration = Duration::from_secs(crate::api::events::KEEPALIVE_SECS * 6);

const MAX_EVENT: usize = 16 << 20;

/// Keep one relay of the host's event stream running per live joined board, opened again when it drops: a board
/// that is only being looked at reads nothing by itself.
pub fn ensure_relay(db: &SqlitePool, j: &Joined) {
    let Some(app) = APP.get().cloned() else { return };
    if j.ended || !relays().lock().map(|mut r| r.insert(j.board_id.clone())).unwrap_or(false) {
        return;
    }
    let (db, id) = (db.clone(), j.board_id.clone());
    tauri::async_runtime::spawn(async move {
        if let Ok(Some(token)) = crate::secret_store::get(&db, &key(&id)).await {
            follow(&db, &id, &token, &|ev, v| drop(app.emit(ev, v))).await;
        }
        if let Ok(mut r) = relays().lock() {
            r.remove(&id);
        }
    });
}

/// Follow the host's stream, opened again when it drops, until the board is left or the share is over.
/// Every `boards-changed` has the board read and written whole: the first goes on at once, those that come fast after it as one.
async fn follow(db: &SqlitePool, id: &str, token: &str, tell: &(dyn Fn(&str, Value) + Sync)) {
    let changes = tokio::sync::Notify::new();
    let changed = || tell("boards-changed", json!({ "id": id, "deleted": false, "source": "host" }));
    let (cursors, moved, reread) = (Mutex::new(std::collections::HashMap::new()), tokio::sync::Notify::new(), tokio::sync::Notify::new());
    let heard = |ev: &str, v: Value| match ev {
        "boards-changed" => changes.notify_one(),
        // Each person's newest. More people than that are not on a board.
        "board-cursor" => {
            let (who, mut c) = (v["id"].as_str().unwrap_or("").to_string(), cursors.lock().unwrap_or_else(|e| e.into_inner()));
            if c.len() < MOST_CURSORS || c.contains_key(&who) { c.insert(who, v); }
            moved.notify_one();
        }
        "host-ask" if v["ready"] == true => reread.notify_one(),
        _ => tell(ev, v),
    };
    let stream = async {
        let (mut again, mut wait) = (false, 5);
        while let Some(j) = get(db, id).await.filter(|j| !j.ended) {
            let was_open = relay(db, &j, token, QUIET, again, &heard).await;
            (again, wait) = (true, if was_open { 5 } else { (wait * 2).min(60) });
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
    };
    let paced = async {
        loop {
            changes.notified().await;
            changed();
            tokio::time::sleep(CHANGES_APART).await;
            tokio::time::sleep(rest(db, id).await).await;
        }
    };
    let pointers = async {
        loop {
            moved.notified().await;
            let now = std::mem::take(&mut *cursors.lock().unwrap_or_else(|e| e.into_inner()));
            now.into_values().for_each(|v| tell("board-cursor", v));
            tokio::time::sleep(CURSORS_APART).await;
        }
    };
    let rereads = async {
        loop {
            reread.notified().await;
            tell("host-ask", json!({ "boardId": id, "ready": true }));
            tokio::time::sleep(REREADS_APART).await;
        }
    };
    tokio::select! { _ = stream => {}, () = paced => {}, () = pointers => {}, () = rereads => {} }
    if changes.notified().now_or_never().is_some() {
        changed(); // the last word, that the share is over, was still waiting its turn
    }
}

/// The least time between two reads of a joined board that keeps changing.
const CHANGES_APART: Duration = Duration::from_millis(250);
/// The least time between two looks at the others' cursors (a host sends some 12 a second for each), and how many go on at once.
const CURSORS_APART: Duration = Duration::from_millis(50);
const MOST_CURSORS: usize = 64;
/// The least time between two times the panel is told to read the host's chat again.
const REREADS_APART: Duration = Duration::from_secs(2);
/// The most a cursor weighs (`share::cursor_payload`: 200 selected items of 40 letters), and an event of the host's agent's answer.
const MAX_CURSOR: usize = 16 << 10;
const MAX_ASK: usize = 1 << 20;
/// What is taken from a host in a quarter of a second, each event counted as a kilobyte more: some 900, many times a fast answer's.
const PER_BEAT: usize = 1 << 20;

/// What a heavy board waits longer, so that following it writes no more than some 16 MB a second; one too big to read, half a minute.
async fn rest(db: &SqlitePool, id: &str) -> Duration {
    if too_big(id).is_some() { return Duration::from_secs(30); }
    let bytes: i64 = sqlx::query_scalar("SELECT octet_length(items) FROM boards WHERE id = ?1").bind(id).fetch_optional(db).await.ok().flatten().unwrap_or(0);
    Duration::from_millis(bytes.max(0) as u64 / 16_000).saturating_sub(CHANGES_APART)
}

/// One server-sent event block → (event name, data).
pub fn sse_block(block: &str) -> (String, String) {
    let (mut ev, mut data) = ("message".to_string(), Vec::new());
    for l in block.lines() {
        if let Some(x) = l.strip_prefix("event:") {
            ev = x.trim().to_string();
        } else if let Some(x) = l.strip_prefix("data:") {
            data.push(x.strip_prefix(' ').unwrap_or(x));
        }
    }
    (ev, data.join("\n"))
}

/// What a host event becomes in this app: `Some((event, payload))` to emit, with the board's local id.
/// Our own saves and cursor come back from the host too; they are dropped.
pub fn relayed(j: &Joined, ev: &str, data: &str) -> Option<(&'static str, Value)> {
    if ev == "board-cursor" && data.len() > MAX_CURSOR { return None; }
    if ev == "stream" && data.len() > MAX_ASK { return Some(("host-ask", too_long(j, data))); }
    // Not an object: nothing to write the board's id into.
    let v: Value = serde_json::from_str(data).ok().filter(Value::is_object).unwrap_or(json!({}));
    match ev {
        "boards-changed" if v["source"].as_str() != Some(&format!("guest:{}", j.guest_id)) => {
            Some(("boards-changed", json!({ "id": j.board_id, "deleted": false, "source": "host" })))
        }
        "board-cursor" if v["id"].as_str() != Some(&j.guest_id) => {
            let mut c = crate::remote::share::cursor_payload(&v)?;
            let short = |k: &str| v[k].as_str().unwrap_or("").chars().take(64).collect::<String>();
            (c["id"], c["name"], c["boardId"]) = (json!(short("id")), json!(short("name")), json!(j.board_id));
            c["kind"] = json!("peer"); // the window hides its own "host" cursor; here the host is someone else
            Some(("board-cursor", c))
        }
        // The host's agent answering in its room chat (the stream a browser guest's page reads), for the ask panel.
        "stream" if v["perspectiveZoneId"].is_null() => Some(("host-ask", json!({ "boardId": j.board_id, "event": v["event"] }))),
        // The stream (re)connected: the panel re-reads whether the agent is still answering.
        "ready" => Some(("host-ask", json!({ "boardId": j.board_id, "ready": true }))),
        _ => None,
    }
}

/// In place of an event too long for the panel: the end of a turn is still one, for anything else the panel reads the chat again.
/// Only the type is looked at: taken apart whole, it would need many times its own room.
fn too_long(j: &Joined, data: &str) -> Value {
    #[derive(serde::Deserialize)]
    struct Typed<'a> { #[serde(rename = "type", borrow)] kind: std::borrow::Cow<'a, str> }
    #[derive(serde::Deserialize)]
    struct Told<'a> { #[serde(borrow)] event: Typed<'a> }
    let kind = serde_json::from_str::<Told>(data).ok().map(|t| t.event.kind);
    match kind.as_deref() {
        Some(end @ ("done" | "cancelled" | "error")) => json!({ "boardId": j.board_id, "event": { "type": end } }),
        _ => json!({ "boardId": j.board_id, "ready": true }),
    }
}

/// Follow the host's stream until it drops or is `quiet` for that long; whether it was open at all. `again`: one was
/// followed before, so the board is read again for what was missed.
async fn relay(db: &SqlitePool, j: &Joined, token: &str, quiet: Duration, again: bool, tell: &(dyn Fn(&str, Value) + Sync)) -> bool {
    let changed = || tell("boards-changed", json!({ "id": j.board_id, "deleted": false, "source": "host" }));
    let ask = http().get(format!("{}/api/guest/events", j.base)).bearer_auth(token).send();
    let Ok(Ok(r)) = tokio::time::timeout(quiet, ask).await else { return false };
    if r.status() == reqwest::StatusCode::UNAUTHORIZED {
        end(db, &j.board_id).await;
        changed();
        return false;
    }
    if !r.status().is_success() {
        return false;
    }
    if again {
        changed();
    }
    let mut s = r.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    let (mut looked, mut taken) = (0, 0); // how far `buf` has no end of an event; what this beat has had
    while let Ok(Some(Ok(chunk))) = tokio::time::timeout(quiet, s.next()).await {
        // Inside JSON a CR is escaped, so these are only a proxy's line ends.
        buf.extend(chunk.iter().filter(|b| **b != b'\r'));
        // No event is near this long: a host that never ends one would fill the memory.
        if buf.len() > MAX_EVENT {
            return true;
        }
        while let Some(i) = buf[looked..].windows(2).position(|w| w == b"\n\n").map(|i| looked + i) {
            let block = String::from_utf8_lossy(&buf[..i]).into_owned();
            buf.drain(..i + 2);
            looked = 0;
            // Nothing is lost by waiting: the host's words stay in the line until they are read.
            taken += i + 1024;
            if taken > PER_BEAT {
                taken = 0;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            let (ev, data) = sse_block(&block);
            if get(db, &j.board_id).await.is_none() {
                return true; // left: the stream is dropped, so the host sees us go
            }
            if ev == "ended" {
                end(db, &j.board_id).await;
                changed();
                return true;
            }
            if let Some((name, payload)) = relayed(j, &ev, &data) {
                tell(name, payload);
            }
        }
        looked = buf.len().saturating_sub(1);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_to_the_host_carries_none_of_this_apps_own_cards() {
        let items = json!([
            { "t": "note", "x": 0, "y": 0, "w": 1, "h": 1, "s": "a", "bg": "#fff" },
            { "t": "chat", "chat": "", "x": 0, "y": 0, "w": 440, "h": 320, "u": "host-box" },
            { "t": "chat", "chat": "my-chat", "x": 0, "y": 0, "w": 440, "h": 320 },
            { "t": "window", "tab": "@ws:terminals", "chat": "my-chat", "x": 0, "y": 0, "w": 560, "h": 420 },
            { "t": "widget", "kind": "chats", "filter": { "q": "mine" }, "x": 0, "y": 0, "w": 380, "h": 460 },
            { "t": "goal", "goal": "g1", "x": 0, "y": 0, "w": 900, "h": 400 },
        ]);
        let out = without_own_cards(items).to_string();
        assert!(!out.contains("my-chat") && !out.contains("window") && !out.contains("widget") && !out.contains("g1"), "{out}");
        assert!(out.contains("host-box") && out.contains("note"), "{out}");
    }

    fn j() -> Joined {
        Joined { board_id: "local".into(), base: "http://h:8765".into(), guest_id: "g1".into(), name: "Ben".into(), chat_id: Some("c".into()), ended: false }
    }

    #[tokio::test]
    async fn the_hosts_rename_keeps_a_joined_boards_place_and_its_drawing_moves_it_up() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('b', 'B', 0, 5)").execute(&db).await.unwrap();
        let (one, two) = (json!([{ "t": "note", "u": "a", "x": 0, "y": 0, "w": 9, "h": 9, "s": "hi", "bg": "#fff" }]), json!([]));
        for (items, title, rev, drawn) in [(&one, "B", 10, 10), (&one, "Renamed", 20, 10), (&one, "Renamed", 20, 10), (&two, "Renamed", 30, 30)] {
            mirror(&db, "b", items, Some(&json!([])), Some(title), rev).await.unwrap();
            let is: (String, i64, i64) = sqlx::query_as("SELECT title, updated_at, COALESCE(drawn_at, updated_at) FROM boards").fetch_one(&db).await.unwrap();
            assert_eq!(is, (title.to_string(), rev, drawn));
        }
    }

    /// A host on 0.23.10 doesn't put back what a guest's save drops: without `nb` its next notebook redraw draws the pages twice.
    #[test]
    fn a_notebooks_id_stays_in_the_copy_and_goes_back_to_the_host() {
        let items = json!([{ "t": "text", "nb": "n1", "id": "n1-0", "x": 0, "y": 0, "s": "a" }]);
        assert_eq!(clean_items(&items)[0]["nb"], "n1");
        assert_eq!(without_own_cards(items.clone())[0]["nb"], "n1");
        assert!(crate::remote::share::for_others(&items[0]).unwrap().get("nb").is_none(), "guests are not sent it");
    }

    #[test]
    fn a_board_link_parses_and_anything_else_is_refused() {
        assert_eq!(parse_link(" http://100.1.2.3:8765/guest/board#ABCD-EFGH ").unwrap(), Link { base: "http://100.1.2.3:8765".into(), code: "ABCD-EFGH".into() });
        assert_eq!(parse_link("https://me.tail.ts.net:8443/guest/board#X1").unwrap().base, "https://me.tail.ts.net:8443");
        assert!(parse_link("http://h:8765/guest#ABCD").unwrap_err().to_string().contains("browser"));
        for bad in ["http://h:8765/guest/board", "http://h:8765/api/chats#A", "file:///guest/board#A", "http://u:p@h/guest/board#A", "http://h/guest/board#A/../x", "nonsense"] {
            assert!(parse_link(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_new_pictures_go_through_the_picture_route_and_a_big_one_is_refused() {
        use base64::Engine;
        let have = json!([{ "t": "image", "u": "old", "src": "data:image/png;base64,AAAA" }, { "t": "note", "u": "n" }]);
        let items = vec![
            json!({ "t": "image", "u": "old", "src": "data:image/png;base64,AAAA" }),
            json!({ "t": "image", "u": "new", "src": "data:image/png;base64,iVBOR" }),
            json!({ "t": "image", "src": "data:image/png;base64,iVBOR" }),
            json!({ "t": "note", "u": "fresh", "s": "hi" }),
        ];
        let fresh = new_pictures(&have, &items);
        assert_eq!(fresh.len(), 2);
        assert_eq!(fresh[0]["u"], "new");
        let ok = base64::engine::general_purpose::STANDARD.encode([1u8, 2, 3]);
        assert_eq!(picture_bytes(&format!("data:image/png;base64,{ok}")).unwrap(), vec![1, 2, 3]);
        let big = base64::engine::general_purpose::STANDARD.encode(vec![0u8; crate::remote::share::MAX_GUEST_IMAGE + 1]);
        assert!(picture_bytes(&format!("data:image/png;base64,{big}")).unwrap_err().to_string().contains("4 MB"));
        assert!(picture_bytes("data:,hello").is_err());
    }

    /// The computer slept or the network changed: the connection looks open and says nothing. It is given up, and the next one reads what was missed.
    #[tokio::test]
    async fn a_silent_stream_is_given_up_and_the_next_one_reads_the_board_again() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let j = Joined { base: format!("http://{}", l.local_addr().unwrap()), ..j() };
        let silent = || axum::response::Sse::new(futures_util::stream::pending::<Result<axum::response::sse::Event, std::convert::Infallible>>());
        tokio::spawn(async move { axum::serve(l, axum::Router::new().route("/api/guest/events", axum::routing::get(move || async move { silent() }))).await.unwrap() });
        let told = Mutex::new(Vec::new());
        let tell = |ev: &str, v: Value| told.lock().unwrap().push((ev.to_string(), v["id"].clone()));
        for again in [false, true] {
            let open = tokio::time::timeout(Duration::from_secs(20), relay(&db, &j, "tok", Duration::from_millis(300), again, &tell)).await;
            assert!(open.expect("given up"), "it was open");
        }
        assert_eq!(*told.lock().unwrap(), [("boards-changed".to_string(), json!("local"))]);
    }

    /// A proxy between ends lines its own way, an event comes over several data lines, and one is nonsense: the rest arrive.
    #[tokio::test]
    async fn a_stream_reads_a_proxys_line_ends_and_passes_over_a_bad_event() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('local', 'B', 0, 5)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, created_at) VALUES ('local', 'http://h', 'g1', 'Ben', 0)").execute(&db).await.unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let j = Joined { base: format!("http://{}", l.local_addr().unwrap()), ..j() };
        let said = "event: ready\r\ndata: {}\r\n\r\nevent: board-cursor\r\ndata: 7\r\n\r\nevent: board-cursor\r\ndata: <html>\r\n\r\nevent: board-cursor\r\ndata: {\"id\":\"g2\",\r\ndata: \"x\":3,\"y\":4}\r\n\r\n";
        // A byte at a time: a line end can be cut in two.
        let bytes = move || axum::body::Body::from_stream(futures_util::stream::iter(said.bytes().map(|b| Ok::<_, std::convert::Infallible>(vec![b]))));
        tokio::spawn(async move { axum::serve(l, axum::Router::new().route("/api/guest/events", axum::routing::get(move || async move { bytes() }))).await.unwrap() });
        let told = Mutex::new(Vec::new());
        assert!(relay(&db, &j, "tok", QUIET, false, &|ev, v| told.lock().unwrap().push((ev.to_string(), v))).await);
        let told = told.lock().unwrap();
        assert_eq!(told.first().map(|t| &t.1["ready"]), Some(&json!(true)));
        assert_eq!(told.last().map(|t| (t.0.as_str(), &t.1["x"], &t.1["boardId"])), Some(("board-cursor", &json!(3.0), &json!("local"))));
    }

    /// The host did it, and the link dropped before it could say so: pressed again, it goes out under the same key.
    #[tokio::test]
    async fn a_question_or_a_join_sent_again_after_no_answer_is_the_same_one() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let j = Joined { base: format!("http://{}", l.local_addr().unwrap()), board_id: "asked-twice".into(), ..j() };
        crate::secret_store::set(&db, &key(&j.board_id), "tok").await.unwrap();
        let keys = std::sync::Arc::new(Mutex::new(Vec::new()));
        let heard = keys.clone();
        tokio::spawn(async move {
            for n in 0.. {
                let (mut to, _) = l.accept().await.unwrap();
                let (mut said, mut buf) = (String::new(), [0; 4096]);
                while !said.contains("\r\n\r\n") { let n = to.read(&mut buf).await.unwrap(); said += &String::from_utf8_lossy(&buf[..n]); }
                heard.lock().unwrap().push(said.lines().find_map(|l| l.strip_prefix("x-once-key: ").map(str::to_string)));
                if n % 3 == 0 { continue; } // hangs up without a word
                let _ = to.write_all(b"HTTP/1.1 403 Forbidden\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}").await;
            }
        });
        for _ in 0..3 { let _ = ask(&db, &j, "What is this?").await; }
        for _ in 0..3 { let _ = join(&db, &format!("{}/guest/board#ABCD-EFGH-JKMN", j.base), "Ben").await; }
        let keys = keys.lock().unwrap().clone();
        for k in keys.chunks(3) {
            assert!(k[0].is_some() && k[0] == k[1], "{k:?}");
            assert_ne!(k[1], k[2], "answered: the next is another");
        }
        assert_eq!(keys.len(), 6);
    }

    #[tokio::test]
    async fn an_event_without_end_is_given_up() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let j = Joined { base: format!("http://{}", l.local_addr().unwrap()), ..j() };
        let endless = || axum::body::Body::from_stream(futures_util::stream::repeat_with(|| Ok::<_, std::convert::Infallible>(vec![b'x'; 1 << 20])));
        tokio::spawn(async move { axum::serve(l, axum::Router::new().route("/api/guest/events", axum::routing::get(move || async move { endless() }))).await.unwrap() });
        assert!(tokio::time::timeout(Duration::from_secs(60), relay(&db, &j, "tok", QUIET, false, &|_, _| {})).await.expect("given up"));
    }

    #[tokio::test]
    async fn a_join_whose_token_cannot_be_saved_leaves_no_board() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = format!("http://{}/guest/board#ABCD", l.local_addr().unwrap());
        let app = axum::Router::new()
            .route("/api/guest/join", axum::routing::post(|| async { axum::Json(json!({ "token": "t", "guestId": "g", "boardId": "b" })) }))
            .route("/api/guest/board", axum::routing::get(|| async { axum::Json(json!({ "board": { "title": "Plan", "updatedAt": 5, "items": [], "pages": [] } })) }));
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let boards = || async { sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM boards").fetch_one(&db).await.unwrap() };
        join(&db, &link, "Ben").await.unwrap();
        assert_eq!(boards().await, 1);
        sqlx::query("DROP TABLE secrets").execute(&db).await.unwrap(); // what stands in for the keychain here
        assert!(join(&db, &link, "Ben").await.is_err());
        assert_eq!(boards().await, 1);
    }

    #[tokio::test]
    async fn a_join_that_fails_at_the_end_leaves_no_board_chat_or_token_and_tried_again_is_the_same_guest() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = format!("http://{}/guest/board#ABCD", l.local_addr().unwrap());
        let keys = std::sync::Arc::new(Mutex::new(Vec::new()));
        let heard = keys.clone();
        let app = axum::Router::new()
            .route("/api/guest/join", axum::routing::post(move |h: axum::http::HeaderMap| async move {
                heard.lock().unwrap().push(h[crate::api::ONCE_KEY].to_str().unwrap().to_string());
                axum::Json(json!({ "token": "t", "guestId": "g", "boardId": "b" }))
            }))
            .route("/api/guest/board", axum::routing::get(|| async { axum::Json(json!({ "board": { "title": "Plan", "updatedAt": 5, "items": [], "pages": [] } })) }));
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let left = || async { sqlx::query_as::<_, (i64, i64, i64, i64)>("SELECT (SELECT COUNT(*) FROM boards), (SELECT COUNT(*) FROM chats), (SELECT COUNT(*) FROM joined_boards), (SELECT COUNT(*) FROM secrets)").fetch_one(&db).await.unwrap() };
        sqlx::query("CREATE TRIGGER no BEFORE UPDATE OF items ON boards BEGIN SELECT RAISE(ABORT, 'no'); END").execute(&db).await.unwrap();
        for _ in 0..2 {
            assert!(join(&db, &link, "Ben").await.is_err());
            assert_eq!(left().await, (0, 0, 0, 0));
        }
        sqlx::query("DROP TRIGGER no").execute(&db).await.unwrap();
        for _ in 0..2 { join(&db, &link, "Ben").await.unwrap(); }
        assert_eq!(left().await, (2, 2, 2, 2));
        let keys = keys.lock().unwrap();
        assert!(keys[0] == keys[1] && keys[1] == keys[2] && keys[2] != keys[3], "{keys:?}");
    }

    #[tokio::test]
    async fn a_host_cannot_send_this_app_to_another_address() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        let app = axum::Router::new()
            .route("/api/guest/me", axum::routing::get(|| async { axum::response::Redirect::temporary("/elsewhere") }))
            .route("/elsewhere", axum::routing::get(|| async { "reached" }));
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        assert_eq!(http().get(format!("{at}/api/guest/me")).send().await.unwrap().status(), 307);
    }

    #[test]
    fn what_the_host_sends_loses_any_file_path() {
        let v = clean_items(&json!([{ "t": "image", "u": "a", "pdf": "/Users/me/secret.pdf", "src": "data:" }, { "t": "note", "u": "b" }]));
        assert!(v[0].get("pdf").is_none());
        assert_eq!(v[0]["src"], "data:");
        assert_eq!(v[1]["u"], "b");
    }

    #[test]
    fn a_web_picture_on_the_hosts_board_waits_for_a_press_and_the_mark_stays_here() {
        let v = clean_items(&json!([{ "t": "image", "u": "a", "src": "https://a.example/1.png" }, { "t": "image", "u": "b", "src": "data:image/png;base64,AA" }]));
        assert_eq!((&v[0]["ask"], &v[1]["ask"]), (&json!(true), &Value::Null));
        assert!(without_own_cards(v)[0].get("ask").is_none(), "not sent to the host");
    }

    #[test]
    fn host_events_map_to_the_local_board_and_our_own_echo_is_dropped() {
        let j = j();
        let (n, v) = relayed(&j, "boards-changed", r#"{"id":"hostBoard","source":"guest:g2"}"#).unwrap();
        assert_eq!((n, v["id"].as_str()), ("boards-changed", Some("local")));
        assert!(relayed(&j, "boards-changed", r#"{"id":"hostBoard","source":"guest:g1"}"#).is_none());
        let (n, v) = relayed(&j, "board-cursor", r#"{"id":"host","kind":"host","boardId":"hostBoard","name":"Host","x":1,"y":2}"#).unwrap();
        assert_eq!((n, v["boardId"].as_str(), v["kind"].as_str()), ("board-cursor", Some("local"), Some("peer")));
        assert!(relayed(&j, "board-cursor", r#"{"id":"g1","kind":"guest"}"#).is_none());
        // A cursor is a few numbers, a name and what is selected: nothing else of it goes on, and a heavy one not at all.
        let (_, v) = relayed(&j, "board-cursor", &json!({ "id": "g2", "name": "N".repeat(9000), "x": 1, "y": 2, "sel": ["a"], "more": "words" }).to_string()).unwrap();
        assert!(v["name"].as_str().unwrap().len() == 64 && v["sel"][0] == "a" && v.get("more").is_none());
        let most = json!({ "id": "g2", "name": "Bo", "x": 1, "y": 2, "sel": vec!["u".repeat(40); 200] }).to_string();
        assert_eq!(relayed(&j, "board-cursor", &most).unwrap().1["sel"].as_array().unwrap().len(), 200);
        assert!(relayed(&j, "board-cursor", &json!({ "id": "g2", "x": 1, "y": 2, "sel": vec!["u".repeat(40); 2000] }).to_string()).is_none());
        // The host's agent's answer reaches the ask panel; another zone's perspective and unrelated events do not.
        let (n, v) = relayed(&j, "stream", r#"{"chatId":"c","event":{"type":"token","delta":"Hi"}}"#).unwrap();
        assert_eq!((n, v["boardId"].as_str(), v["event"]["delta"].as_str()), ("host-ask", Some("local"), Some("Hi")));
        assert!(relayed(&j, "stream", r#"{"chatId":"c","perspectiveZoneId":"z","event":{"type":"token"}}"#).is_none());
        assert_eq!(relayed(&j, "ready", "{}").unwrap().1["ready"], true);
        assert!(relayed(&j, "share-presence", "{}").is_none());
        assert_eq!(sse_block("event: boards-changed\ndata: {\"a\":1}"), ("boards-changed".into(), "{\"a\":1}".into()));
    }

    #[tokio::test]
    async fn a_joined_board_pins_its_chat_and_turns_read_only_when_the_share_ends() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let b = crate::commands::boards::create(&db, &json!({ "title": "Plan" })).await.unwrap();
        let c = crate::commands::chats::insert_titled_chat(&db, None, None, Some("Plan · joined board")).await.unwrap();
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, chat_id, created_at) VALUES (?1, 'http://127.0.0.1:9', 'g1', 'Ben', ?2, 0)")
            .bind(&b.id).bind(&c.id).execute(&db).await.unwrap();
        // The chat's agent may draw on this board only, with the guest-safe tools.
        assert_eq!(crate::remote::share::room_board(&db, &c.id).await.as_deref(), Some(b.id.as_str()));
        assert_eq!(room(&db, "another").await, None);
        // Settings stay the host's; only its host shares it.
        assert!(crate::commands::boards::update(&db, &b.id, &json!({ "paper": "grid" })).await.unwrap_err().to_string().contains("host"));
        assert!(crate::remote::share::start_board(&db, &b.id, None, None).await.is_err());
        // (Not `end`, which forgets the token in the keychain: the test leaves the keychain alone.)
        sqlx::query("UPDATE joined_boards SET ended_at = 1").execute(&db).await.unwrap();
        let got = crate::commands::boards::get(&db, &b.id).await.unwrap();
        assert_eq!(got.joined.unwrap()["ended"], true);
        assert!(crate::commands::boards::update(&db, &b.id, &json!({ "items": [] })).await.unwrap_err().to_string().contains("ended"));
        // Still pinned after the end, so the agent never writes elsewhere.
        assert_eq!(crate::remote::share::room_board(&db, &c.id).await.as_deref(), Some(b.id.as_str()));
        // Nor is it a command-line agent, live or ended; in a chat of one's own it may be.
        use crate::remote::share::{refuse_cli, CLI_REFUSAL, CLI_REFUSAL_JOINED};
        for ended in [None, Some(1)] {
            sqlx::query("UPDATE joined_boards SET ended_at = ?1").bind(ended).execute(&db).await.unwrap();
            for cli in ["cli://claude", "CLI://Codex/"] {
                assert!(refuse_cli(&db, &c.id, cli).await.unwrap_err().to_string().contains(CLI_REFUSAL_JOINED));
                assert!(refuse_cli(&db, "another", cli).await.is_ok());
            }
            assert!(refuse_cli(&db, &c.id, "http://127.0.0.1:1/v1").await.is_ok());
        }
        crate::commands::chats::insert_titled_chat(&db, None, None, None).await.map(|c| c.id).unwrap();
        crate::remote::share::start(&db, &c.id, Some(1.0), None).await.unwrap();
        assert!(refuse_cli(&db, &c.id, "cli://claude").await.unwrap_err().to_string().contains(CLI_REFUSAL));
    }

    /// A host on this computer that answers `/api/guest/board` with what `board` holds, and 200 to a save.
    async fn host_of(board: std::sync::Arc<Mutex<Value>>) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        let app = axum::Router::new()
            .route("/api/guest/join", axum::routing::post(|| async { axum::Json(json!({ "token": "t", "guestId": "g", "boardId": "b" })) }))
            .route("/api/guest/board", axum::routing::get(move || async move { axum::Json(json!({ "board": *board.lock().unwrap() })) }).put(|| async { axum::Json(json!({ "rev": 99 })) }));
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        at
    }

    #[tokio::test]
    async fn a_board_over_the_persons_own_limit_is_not_joined_or_followed_and_says_so() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let of = |mb: usize, pages: usize, rev: i64| json!({ "title": "T".repeat(5000), "updatedAt": rev,
            "items": [{ "t": "note", "u": "n", "x": 0, "y": 0, "w": 9, "h": 9, "s": "a".repeat(mb << 20), "bg": "#fff" }],
            "pages": (0..pages).map(|n| json!({ "id": format!("p{n}"), "name": "" })).collect::<Vec<_>>() });
        let board = std::sync::Arc::new(Mutex::new(of(25, 1, 5)));
        let link = format!("{}/guest/board#ABCD", host_of(board.clone()).await);
        let made = || async { sqlx::query_as::<_, (i64, i64)>("SELECT (SELECT COUNT(*) FROM boards), (SELECT COUNT(*) FROM chats)").fetch_one(&db).await.unwrap() };
        for (big, says) in [(of(25, 1, 5), "MB, and your boards hold up to 24 MB"), (of(30, 1, 5), "MB, and your boards hold up to 24 MB"), (of(0, 101, 5), "101 pages, and your boards hold up to 100")] {
            *board.lock().unwrap() = big;
            let e = join(&db, &link, "Ben").await.unwrap_err().to_string();
            assert!(e.contains(TOO_BIG_BOARD) && e.contains(says) && e.contains("Settings → Boards"), "{e}");
            assert_eq!(made().await, (0, 0), "nothing is made for it");
        }
        *board.lock().unwrap() = of(1, 1, 6);
        let id = join(&db, &link, "Ben").await.unwrap()["boardId"].as_str().unwrap().to_string();
        let titles: Vec<String> = sqlx::query_scalar("SELECT title FROM boards UNION ALL SELECT title FROM chats").fetch_all(&db).await.unwrap();
        assert!(titles.iter().all(|t| t.chars().count() < 250), "a title no longer than any board's");
        let joined = || async { crate::commands::boards::get(&db, &id).await.unwrap() };
        assert!(joined().await.joined.unwrap()["tooBig"].is_null());
        // It grows past the limit while joined: the copy stays as it was, and says why. A save says so too, and isn't tried for ever as stale.
        *board.lock().unwrap() = of(25, 1, 7);
        let b = joined().await;
        assert!(b.joined.unwrap()["tooBig"].as_str().unwrap().starts_with(TOO_BIG_BOARD));
        assert_eq!((b.updated_at, b.items.unwrap()[0]["s"].as_str().unwrap().len()), (6, 1 << 20));
        assert!(matches!(crate::commands::boards::update(&db, &id, &json!({ "items": [], "baseRev": 6 })).await, Err(AppError::Invalid(m)) if m.starts_with(TOO_BIG_BOARD)));
        // Small enough again.
        *board.lock().unwrap() = of(2, 1, 8);
        let b = joined().await;
        assert!(b.joined.unwrap()["tooBig"].is_null() && b.updated_at == 8);
        // One's own drawing doesn't make it too big either: it isn't sent.
        let e = crate::commands::boards::update(&db, &id, &json!({ "items": of(25, 1, 0)["items"], "baseRev": 8 })).await.unwrap_err().to_string();
        assert!(e.contains(TOO_BIG_BOARD), "{e}");
        assert_eq!(joined().await.updated_at, 8);
    }

    /// A host that sends without end: the newest cursor of each comes at a pace, every word of an answer in its order, and what is
    /// too long for the panel has it read the chat again.
    #[tokio::test]
    async fn cursors_come_at_a_pace_and_an_answer_whole_in_its_order() {
        use axum::response::sse::{Event, Sse};
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('busy', 'B', 0, 5)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, created_at) VALUES ('busy', ?1, 'g', 'Ben', 1)").bind(format!("http://{}", l.local_addr().unwrap())).execute(&db).await.unwrap();
        crate::secret_store::set(&db, &key("busy"), "tok").await.unwrap();
        let events = || {
            let one = |ev: &str, v: Value| Event::default().event(ev).data(v.to_string());
            let said = move |event: Value| one("stream", json!({ "chatId": "c", "event": event }));
            let long = "w".repeat(MAX_ASK);
            let mut l: Vec<Event> = (0..2000).flat_map(|n| [
                one("board-cursor", json!({ "id": format!("g{}", n % 2 + 2), "name": "Bo", "x": n, "y": 0, "sel": [] })),
                said(json!({ "type": "token", "delta": format!("{n} ") })),
            ]).collect();
            l.extend((0..5).map(|_| said(json!({ "type": "assistant_saved", "message": { "id": "a", "role": "assistant", "content": long } }))));
            l.push(said(json!({ "message": long, "type": "error" })));
            let end = async move { tokio::time::sleep(REREADS_APART + Duration::from_millis(500)).await; one("ended", json!({})) };
            Sse::new(futures_util::stream::iter(l).chain(futures_util::stream::once(end)).map(Ok::<_, std::convert::Infallible>))
        };
        tokio::spawn(async move { axum::serve(l, axum::Router::new().route("/api/guest/events", axum::routing::get(move || async move { events() }))).await.unwrap() });
        let told = Mutex::new(Vec::new());
        tokio::time::timeout(Duration::from_secs(30), follow(&db, "busy", "tok", &|ev, v| told.lock().unwrap().push((ev.to_string(), v)))).await.expect("the share is over");
        let told = told.into_inner().unwrap();
        assert!(told.iter().all(|(_, v)| v.to_string().len() < 1000));
        let of = |ev: &str| told.iter().filter(|t| t.0 == ev).map(|t| &t.1).collect::<Vec<_>>();
        let words: String = of("host-ask").iter().filter_map(|v| v["event"]["delta"].as_str()).collect();
        assert_eq!(words, (0..2000).map(|n| format!("{n} ")).collect::<String>(), "the whole answer");
        assert_eq!(of("host-ask").iter().filter(|v| v["event"]["type"] == "error").count(), 1, "its end frees the panel");
        let again = of("host-ask").iter().filter(|v| v["ready"] == true).count();
        assert!((1..=2).contains(&again), "read again, five as one: {again}");
        let cursors = of("board-cursor");
        assert!(cursors.len() < 200, "{}", cursors.len());
        for (who, x) in [("g2", 1998.0), ("g3", 1999.0)] {
            assert_eq!(cursors.iter().rfind(|c| c["id"] == who).unwrap()["x"], x, "the last place is not lost");
        }
    }

    #[tokio::test]
    async fn changes_that_come_fast_are_read_as_one_and_the_first_at_once() {
        use axum::response::sse::{Event, Sse};
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('fast', 'B', 0, 5)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, created_at) VALUES ('fast', ?1, 'g', 'Ben', 1)").bind(format!("http://{}", l.local_addr().unwrap())).execute(&db).await.unwrap();
        crate::secret_store::set(&db, &key("fast"), "tok").await.unwrap();
        // 400 at once, one a second later, and the end with it.
        let events = || {
            let one = || Ok::<_, std::convert::Infallible>(Event::default().event("boards-changed").data("{}"));
            let last = async move { tokio::time::sleep(Duration::from_secs(1)).await; one() };
            Sse::new(futures_util::stream::iter((0..400).map(move |_| one())).chain(futures_util::stream::once(last)).chain(futures_util::stream::iter([Ok(Event::default().event("ended").data("{}"))])))
        };
        tokio::spawn(async move { axum::serve(l, axum::Router::new().route("/api/guest/events", axum::routing::get(move || async move { events() }))).await.unwrap() });
        let (began, told) = (std::time::Instant::now(), Mutex::new(Vec::new()));
        tokio::time::timeout(Duration::from_secs(20), follow(&db, "fast", "tok", &|ev, v| { assert_eq!((ev, &v["id"]), ("boards-changed", &json!("fast"))); told.lock().unwrap().push(began.elapsed()); })).await.expect("the share is over");
        let told = told.into_inner().unwrap();
        assert!((3..=8).contains(&told.len()), "{told:?}");
        assert!(told[0] < Duration::from_millis(200), "the first waits for nothing: {told:?}");
        assert!(told.iter().any(|t| *t >= Duration::from_secs(1)), "and the last is not lost: {told:?}");
        assert!(get(&db, "fast").await.unwrap().ended);
        // A heavy board is read less often.
        assert_eq!(rest(&db, "fast").await, Duration::ZERO);
        sqlx::query("UPDATE boards SET items = ?1").bind("x".repeat(32 << 20)).execute(&db).await.unwrap();
        assert!((1500..2500).contains(&(rest(&db, "fast").await.as_millis() as u64)));
    }

    #[tokio::test]
    async fn an_editable_copy_is_a_plain_board_with_the_content_and_no_paths() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        let b = crate::commands::boards::create(&db, &json!({ "title": "Plan", "items": [{ "t": "note", "x": 1, "y": 2, "w": 10, "h": 10, "s": "hi", "bg": "#fff", "u": "n1" }, { "t": "image", "x": 0, "y": 0, "w": 5, "h": 5, "src": "data:image/png;base64,AAAA", "pdf": "/Users/x/a.pdf" }] })).await.unwrap();
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, created_at) VALUES (?1, 'http://h:1', 'g', 'Ben', 1)").bind(&b.id).execute(&db).await.unwrap();
        crate::secret_store::set(&db, &key(&b.id), "tok").await.unwrap();
        assert!(crate::commands::boards::copy_joined(&db, &b.id).await.is_err(), "a live share is not copied");
        end(&db, &b.id).await;
        let c = crate::commands::boards::copy_joined(&db, &b.id).await.unwrap();
        assert_ne!(c.id, b.id);
        assert_eq!(c.title, "Plan (copy)");
        assert!(get(&db, &c.id).await.is_none(), "not joined");
        assert!(crate::secret_store::get(&db, &key(&c.id)).await.unwrap().is_none(), "no token");
        let items = c.items.unwrap();
        assert_eq!(items[0]["s"], "hi");
        assert_eq!(items[0]["u"], "n1");
        assert!(items[1].get("pdf").is_none());
        assert!(get(&db, &b.id).await.is_some_and(|j| j.ended), "the original stays joined, ended");
    }

    #[tokio::test]
    async fn a_keychain_that_says_no_ends_no_joined_board() {
        use crate::secret_store::fake::{keychain, Mood};
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        let b = crate::commands::boards::create(&db, &json!({ "title": "Plan" })).await.unwrap();
        // Nothing listens there: with the token, the host is only out of reach.
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, created_at) VALUES (?1, 'http://127.0.0.1:1', 'g', 'Ben', 1)").bind(&b.id).execute(&db).await.unwrap();
        for mood in [Mood::Refuses, Mood::Fails, Mood::Hangs] {
            let f = keychain(mood, &[(&key(&b.id), "tok")]);
            for _ in 0..3 {
                let e = fetch(&db, &get(&db, &b.id).await.unwrap()).await.unwrap_err().to_string();
                assert!(!e.contains(ENDED), "{e}");
            }
            let j = get(&db, &b.id).await.unwrap();
            assert!(!j.ended && f.holds(&key(&b.id)).as_deref() == Some("tok"));
            assert_eq!(view(&j)["unread"], mood != Mood::Fails);
            assert_eq!(f.asked(), if mood == Mood::Fails { 3 } else { 1 });
            f.mood(Mood::Refuses);
        }
        // One that really has no token is over, as before.
        keychain(Mood::Opens, &[]);
        assert!(fetch(&db, &get(&db, &b.id).await.unwrap()).await.is_err());
        assert!(get(&db, &b.id).await.unwrap().ended);
    }
}
