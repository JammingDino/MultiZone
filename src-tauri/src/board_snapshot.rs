//! A picture of a board for a model (`board_read` with `view`, `POST /api/boards/:id/snapshot`).
//!
//! The canvas code that paints a board (typeset maths included) lives in the window, so this
//! works as `pdf_bridge` does: emit a request, the window renders it with the same export
//! as "Send to chat", and a command hands the PNG back. Here: which part of the board to frame.

use crate::commands::boards;
use crate::error::{AppError, AppResult};
use crate::tools::boards::{extent, page_ids, page_of};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::LazyLock;
use tauri::{AppHandle, Emitter};
use tokio::sync::{oneshot, Mutex};

const TIMEOUT_SECS: u64 = 30;
pub const DEFAULT_PX: u32 = 1568;
const MIN_PX: u32 = 64;
const MAX_PX: u32 = 4096;
/// Board units of paper kept round chosen items, and round a text match.
const ITEM_MARGIN: f64 = 40.0;
const AROUND_MARGIN: f64 = 80.0;
/// How far past the drawing a rectangle may reach before it is refused as off the board.
const REACH: f64 = 200.0;

/// What to frame. With none of `items`, `around` and `rect`, the whole page.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct View {
    /// 1-based; when absent, the page of the first item or match, else the first.
    pub page: Option<usize>,
    /// `#3` or `3`, the numbers `board_read` prints.
    pub items: Vec<String>,
    pub around: Option<String>,
    /// x, y, width, height in board units.
    pub rect: Option<[f64; 4]>,
    pub max_px: u32,
}

pub fn parse(args: &Value) -> Result<View, String> {
    let page = match args.get("page").filter(|p| !p.is_null()) {
        None => None,
        Some(p) => Some(p.as_u64().filter(|n| *n >= 1).ok_or("page is a whole number, 1 for the first")? as usize),
    };
    let items: Vec<String> = match args.get("items").filter(|p| !p.is_null()) {
        None => vec![],
        Some(v) => v.as_array().ok_or("items is a list like [\"#3\", \"#7\"]")?.iter().map(|i| i.as_str().map(str::to_string).or_else(|| i.as_u64().map(|n| n.to_string())).ok_or("items is a list like [\"#3\", \"#7\"]")).collect::<Result<_, _>>()?,
    };
    let around = args.get("around").and_then(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let rect = match args.get("rect").filter(|p| !p.is_null()) {
        None => None,
        Some(r) => {
            let n = |k: &str| r.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).ok_or(format!("rect needs a number for {k}"));
            let (x, y, w, h) = (n("x")?, n("y")?, n("w")?, n("h")?);
            if w <= 0.0 || h <= 0.0 { return Err("rect needs a width and height above 0".into()); }
            Some([x, y, w, h])
        }
    };
    if [!items.is_empty(), around.is_some(), rect.is_some()].iter().filter(|b| **b).count() > 1 {
        return Err("frame by one of items, around or rect".into());
    }
    let max_px = match args.get("max_px").or_else(|| args.get("maxPx")).filter(|p| !p.is_null()) {
        None => DEFAULT_PX,
        Some(m) => m.as_u64().filter(|n| (MIN_PX as u64..=MAX_PX as u64).contains(n)).ok_or(format!("max_px is between {MIN_PX} and {MAX_PX}"))? as u32,
    };
    Ok(View { page, items, around, rect, max_px })
}

fn pad(r: [f64; 4], m: f64) -> [f64; 4] {
    [r[0] - m, r[1] - m, r[2] + m, r[3] + m]
}

/// The page to draw (0-based) and the area on it, as x, y, width, height; `None` is all of what is there.
/// `items` is every item of the board, so `#n` means what `board_read` says.
pub fn frame(items: &[Value], pages: &Value, v: &View) -> Result<(usize, Option<[f64; 4]>), String> {
    let ids = page_ids(pages);
    let n_pages = ids.len().max(1);
    if v.page.is_some_and(|p| p > n_pages) {
        return Err(format!("page {}: the board has {n_pages}", v.page.unwrap()));
    }
    let on = |i: usize, page: usize| page_of(&items[i], &ids) == page;
    let mut page = v.page.map(|p| p - 1);
    let boxed = |idx: &[usize], m: f64| -> Option<[f64; 4]> {
        let e = extent(&idx.iter().map(|i| items[*i].clone()).collect::<Vec<_>>())?;
        let r = pad(e, m);
        Some([r[0], r[1], r[2] - r[0], r[3] - r[1]])
    };
    if !v.items.is_empty() {
        let mut idx = vec![];
        for s in &v.items {
            let n: usize = s.trim().trim_start_matches('#').parse().map_err(|_| format!("`{s}` is not an item number like #3"))?;
            if n >= items.len() { return Err(format!("no item #{n}: the board has {} (#0 to #{})", items.len(), items.len().saturating_sub(1))); }
            idx.push(n);
        }
        let pg = *page.get_or_insert_with(|| page_of(&items[idx[0]], &ids));
        if let Some(i) = idx.iter().find(|i| !on(**i, pg)) {
            return Err(format!("item #{i} is on page {}, not page {}", page_of(&items[*i], &ids) + 1, pg + 1));
        }
        return Ok((pg, Some(boxed(&idx, ITEM_MARGIN).ok_or("those items have no area to show")?)));
    }
    if let Some(text) = &v.around {
        let t = text.to_lowercase();
        let hit = |i: &usize| items[*i]["s"].as_str().is_some_and(|s| s.to_lowercase().contains(&t)) && extent(std::slice::from_ref(&items[*i])).is_some();
        let found = (0..items.len()).filter(|i| page.map_or(true, |p| on(*i, p))).find(hit).ok_or(format!("no item on the board has the text `{text}`"))?;
        let pg = *page.get_or_insert_with(|| page_of(&items[found], &ids));
        return Ok((pg, boxed(&[found], AROUND_MARGIN)));
    }
    let pg = page.unwrap_or(0);
    let here: Vec<Value> = items.iter().filter(|i| page_of(i, &ids) == pg).cloned().collect();
    let Some(e) = extent(&here) else { return Err(format!("page {} is empty: there is nothing to show", pg + 1)) };
    let Some([x, y, w, h]) = v.rect else { return Ok((pg, None)) };
    // Kept to the drawing and a little more, so a rectangle cannot ask for a million pixels of nothing.
    let lim = pad(e, REACH);
    let (x0, y0, x1, y1) = (x.max(lim[0]), y.max(lim[1]), (x + w).min(lim[2]), (y + h).min(lim[3]));
    if x1 <= x0 || y1 <= y0 {
        return Err(format!("that rectangle is off the board, which covers x {:.0} to {:.0}, y {:.0} to {:.0}", e[0], e[2], e[1], e[3]));
    }
    Ok((pg, Some([x0, y0, x1 - x0, y1 - y0])))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    id: String,
    board_id: String,
    page: usize,
    rect: Option<[f64; 4]>,
    max_px: u32,
}

static PENDING: LazyLock<Mutex<HashMap<String, oneshot::Sender<Result<String, String>>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Ask the window for the picture: `(PNG data URL, one line saying what it shows)`.
/// 409 when no window can render; 400 for a frame that matches nothing.
pub async fn snapshot(app: &AppHandle, db: &SqlitePool, id: &str, v: &View) -> AppResult<(String, String)> {
    let b = boards::get(db, id).await?;
    let items: Vec<Value> = b.items.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
    let (page, rect) = frame(&items, &b.pages, v).map_err(AppError::Invalid)?;
    crate::commands::layout::window_takes_it(app)?;
    let req = Request { id: uuid::Uuid::new_v4().to_string(), board_id: id.to_string(), page, rect, max_px: v.max_px };
    let (tx, rx) = oneshot::channel();
    PENDING.lock().await.insert(req.id.clone(), tx);
    if let Err(e) = app.emit("board-snapshot-request", &req) {
        PENDING.lock().await.remove(&req.id);
        return Err(AppError::Invalid(format!("could not reach the app window: {e}")));
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(TIMEOUT_SECS), rx).await;
    PENDING.lock().await.remove(&req.id);
    let url = match out {
        Ok(Ok(r)) => r.map_err(AppError::Invalid)?,
        Ok(Err(_)) => return Err(AppError::Invalid("the window dropped the request".into())),
        Err(_) => return Err(AppError::Conflict(format!("no window drew the board within {TIMEOUT_SECS}s: open the app window, then ask again"))),
    };
    let n = page_ids(&b.pages).len().max(1);
    let area = rect.map_or("all of it".to_string(), |r| format!("x {:.0} y {:.0}, {:.0} wide, {:.0} high", r[0], r[1], r[2], r[3]));
    Ok((url, format!("Board \"{}\"{} ({area}).", b.title, if n > 1 { format!(", page {} of {n}", page + 1) } else { String::new() })))
}

/// What a model gets: a caption and the picture (the shape `read` uses for an image file).
pub fn as_tool_result(url: &str, caption: &str) -> String {
    json!([{ "type": "text", "text": caption }, { "type": "image_url", "image_url": { "url": url } }]).to_string()
}

const MAX_IMAGE_BYTES: usize = 24 * 1024 * 1024;
fn is_png_data_url(s: &str) -> bool {
    s.len() <= MAX_IMAGE_BYTES && s.strip_prefix("data:image/png;base64,").is_some_and(|b| !b.is_empty())
}

/// The window's answer: a PNG data URL, or why it could not draw.
#[tauri::command(root = "crate")]
pub async fn resolve_board_snapshot(id: String, image: Option<String>, error: Option<String>) -> Result<(), String> {
    // The picture goes to a model as an image URL: only a PNG data URL of sane size, never a link to fetch.
    if let Some(i) = &image {
        if !is_png_data_url(i) { return Err("image is a PNG data URL (data:image/png;base64,…) of at most 24 MB".into()); }
    }
    if let Some(tx) = PENDING.lock().await.remove(&id) {
        let _ = tx.send(match (image, error) {
            (Some(i), _) => Ok(i),
            (None, Some(e)) => Err(e),
            (None, None) => Err("the window drew nothing".into()),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> (Vec<Value>, Value) {
        let items = vec![
            json!({ "t": "note", "x": 0, "y": 0, "w": 100, "h": 50, "s": "Load path" }),
            json!({ "t": "note", "x": 300, "y": 0, "w": 100, "h": 50, "s": "Beam" }),
            json!({ "t": "note", "x": 0, "y": 500, "w": 100, "h": 50, "s": "Second page", "pg": "p2" }),
        ];
        (items, json!([{ "id": "p1", "name": "A" }, { "id": "p2", "name": "B" }]))
    }
    fn v(args: Value) -> View { parse(&args).unwrap() }

    #[test]
    fn items_frame_their_box_with_a_margin_and_pick_their_page() {
        let (items, pages) = board();
        assert_eq!(frame(&items, &pages, &v(json!({ "items": ["#0", "1"] }))).unwrap(), (0, Some([-40.0, -40.0, 480.0, 130.0])));
        assert_eq!(frame(&items, &pages, &v(json!({ "items": ["#2"] }))).unwrap().0, 1);
        assert!(frame(&items, &pages, &v(json!({ "items": ["#0", "#2"] }))).unwrap_err().contains("page 2"));
        assert!(frame(&items, &pages, &v(json!({ "items": ["#9"] }))).unwrap_err().contains("no item #9"));
        assert!(frame(&items, &pages, &v(json!({ "items": ["x"] }))).is_err());
    }

    #[test]
    fn a_text_match_frames_that_item_and_its_page() {
        let (items, pages) = board();
        assert_eq!(frame(&items, &pages, &v(json!({ "around": "load PATH" }))).unwrap(), (0, Some([-80.0, -80.0, 260.0, 210.0])));
        assert_eq!(frame(&items, &pages, &v(json!({ "around": "second" }))).unwrap().0, 1);
        assert!(frame(&items, &pages, &v(json!({ "around": "second", "page": 1 }))).is_err());
    }

    #[test]
    fn a_rectangle_is_clamped_to_the_drawing_and_refused_off_it() {
        let (items, pages) = board();
        assert_eq!(frame(&items, &pages, &v(json!({ "rect": { "x": -5000, "y": 0, "w": 6000, "h": 100 } }))).unwrap().1, Some([-200.0, 0.0, 800.0, 100.0]));
        assert!(frame(&items, &pages, &v(json!({ "rect": { "x": 9000, "y": 0, "w": 10, "h": 10 } }))).unwrap_err().contains("off the board"));
        assert_eq!(frame(&items, &pages, &v(json!({}))).unwrap(), (0, None));
        assert!(frame(&items, &pages, &v(json!({ "page": 3 }))).is_err());
        assert!(frame(&[], &json!([]), &v(json!({}))).unwrap_err().contains("empty"));
    }

    #[test]
    fn only_a_png_data_url_answers_a_picture() {
        assert!(is_png_data_url("data:image/png;base64,iVBOR"));
        for bad in ["https://evil.example/x.png", "data:text/html;base64,PGI+", "data:image/png;base64,", "javascript:1", ""] {
            assert!(!is_png_data_url(bad), "{bad}");
        }
        assert!(!is_png_data_url(&format!("data:image/png;base64,{}", "A".repeat(MAX_IMAGE_BYTES))));
    }

    #[test]
    fn the_input_is_checked() {
        for bad in [json!({ "page": 0 }), json!({ "items": "#1" }), json!({ "rect": { "x": 0, "y": 0, "w": 0, "h": 5 } }), json!({ "rect": { "x": 0 } }), json!({ "max_px": 10 }), json!({ "max_px": 99999 }), json!({ "items": ["#1"], "around": "a" })] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
        assert_eq!(parse(&json!({})).unwrap().max_px, DEFAULT_PX);
        assert_eq!(parse(&json!({ "maxPx": 800, "page": 2 })).unwrap(), View { page: Some(2), max_px: 800, ..View::default() });
    }
}
