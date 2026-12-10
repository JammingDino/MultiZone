//! Boards (Workings phase 1, docs/WORKINGS.md): a drawing canvas that opens as
//! a tab (`board:<id>`). The strokes are one JSON array, saved whole.

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, State};

/// shortcut: a board's strokes are rewritten whole on every save; past ~5 MB
/// that gets slow, so split strokes into rows of their own when boards grow.
const MAX_STROKES_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub id: String,
    pub title: String,
    pub project_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// `plain`, `lined`, `grid` or `dots`.
    pub paper: String,
    /// A CSS colour, or empty for the theme's own.
    pub paper_color: String,
    /// `draw` (one finger draws) or `pan` (one finger pans).
    pub touch: String,
    /// How a pen's pressure maps to width: `light`, `normal` or `firm`.
    pub pressure: String,
    /// What a dimension reads in: `px`, `mm`, `cm` or `in`.
    pub unit: String,
    /// How many `unit`s one board unit is (a drawing scale); 1 for px.
    pub scale: f64,
    /// Left out of lists: only `get` and writes carry items and strokes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Value>,
    /// The stroke items without their `t`, for clients from before items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strokes: Option<Value>,
}

type Row = (String, String, Option<String>, i64, i64, String, String, String, String, String, String, f64);

fn board(r: Row, with_items: bool) -> Board {
    let (id, title, project_id, created_at, updated_at, items, paper, paper_color, touch, pressure, unit, scale) = r;
    let items: Value = serde_json::from_str(&items).unwrap_or_else(|_| json!([]));
    let strokes = items.as_array().map(|a| {
        a.iter()
            .filter(|i| i["t"] == "stroke")
            .map(|i| {
                let mut s = i.clone();
                s.as_object_mut().map(|o| o.remove("t"));
                s
            })
            .collect::<Vec<_>>()
    });
    Board {
        id,
        title,
        project_id,
        created_at,
        updated_at,
        paper,
        paper_color,
        touch,
        pressure,
        unit,
        scale,
        strokes: if with_items { strokes.map(Value::Array) } else { None },
        items: with_items.then_some(items),
    }
}

const COLS: &str = "id, title, project_id, created_at, updated_at, items, paper, paper_color, touch, pressure, unit, unit_scale";

pub async fn list(db: &SqlitePool, project_id: Option<&str>) -> AppResult<Vec<Board>> {
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM boards WHERE ?1 IS NULL OR project_id = ?1 ORDER BY updated_at DESC"
    ))
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|r| board(r, false)).collect())
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Board> {
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM boards WHERE id = ?"))
        .bind(id)
        .fetch_optional(db)
        .await?;
    row.map(|r| board(r, true)).ok_or_else(|| AppError::NotFound(format!("board {id}")))
}

fn clean_title(title: &str) -> AppResult<String> {
    let t = title.trim();
    if t.is_empty() {
        return Err(AppError::Invalid("a board needs a title".into()));
    }
    Ok(t.chars().take(200).collect())
}

fn items_text(items: &Value) -> AppResult<String> {
    if !items.is_array() {
        return Err(AppError::Invalid("items must be an array of {t: stroke|shape|text|note|image, ...}".into()));
    }
    let text = items.to_string();
    if text.len() > MAX_STROKES_BYTES {
        return Err(AppError::Invalid(format!("items are {} bytes; a board holds at most {MAX_STROKES_BYTES}", text.len())));
    }
    Ok(text)
}

/// What a write means for the item list: `items` replaces it; an old client's
/// `strokes` replaces only the stroke items and keeps the rest.
fn merged_items(current: &str, body: &Value) -> AppResult<Option<String>> {
    if let Some(items) = body.get("items") {
        return items_text(items).map(Some);
    }
    let Some(strokes) = body.get("strokes") else { return Ok(None) };
    let Some(strokes) = strokes.as_array() else {
        return Err(AppError::Invalid("strokes must be an array of {c, w, p}".into()));
    };
    let mut all: Vec<Value> = serde_json::from_str::<Vec<Value>>(current).unwrap_or_default();
    all.retain(|i| i["t"] != "stroke");
    all.extend(strokes.iter().cloned().map(|mut s| {
        if let Some(o) = s.as_object_mut() {
            o.insert("t".into(), json!("stroke"));
        }
        s
    }));
    items_text(&Value::Array(all)).map(Some)
}

fn one_of(body: &Value, key: &str, allowed: &[&str]) -> AppResult<Option<String>> {
    match body.get(key).and_then(Value::as_str) {
        None => Ok(None),
        Some(v) if allowed.contains(&v) => Ok(Some(v.to_string())),
        Some(v) => Err(AppError::Invalid(format!("{key} must be one of {}, not {v}", allowed.join(", ")))),
    }
}

const PAPERS: &[&str] = &["plain", "lined", "grid", "dots"];
const TOUCH: &[&str] = &["draw", "pan"];
const PRESSURE: &[&str] = &["light", "normal", "firm"];
const UNITS: &[&str] = &["px", "mm", "cm", "in"];

fn scale_of(body: &Value) -> AppResult<Option<f64>> {
    match body.get("scale") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|s| s.is_finite() && *s > 0.0 && *s < 1e9).map(Some).ok_or_else(|| AppError::Invalid("scale must be a positive number: how many units one board unit is".into())),
    }
}

/// `{title, projectId?, items?, strokes?, paper?, paperColor?, touch?}`.
pub async fn create(db: &SqlitePool, body: &Value) -> AppResult<Board> {
    let title = clean_title(body.get("title").and_then(Value::as_str).unwrap_or(""))?;
    let items = merged_items("[]", body)?.unwrap_or_else(|| "[]".into());
    let paper = one_of(body, "paper", PAPERS)?.unwrap_or_else(|| "plain".into());
    let touch = one_of(body, "touch", TOUCH)?.unwrap_or_else(|| "draw".into());
    let pressure = one_of(body, "pressure", PRESSURE)?.unwrap_or_else(|| "normal".into());
    let colour = body.get("paperColor").and_then(Value::as_str).unwrap_or("").chars().take(64).collect::<String>();
    let unit = one_of(body, "unit", UNITS)?.unwrap_or_else(|| "px".into());
    let scale = scale_of(body)?.unwrap_or(1.0);
    let id = super::new_id();
    let now = super::now_ts();
    sqlx::query("INSERT INTO boards (id, title, project_id, items, paper, paper_color, touch, pressure, unit, unit_scale, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(&title)
        .bind(body.get("projectId").and_then(Value::as_str).filter(|p| !p.is_empty()))
        .bind(&items)
        .bind(&paper)
        .bind(&colour)
        .bind(&touch)
        .bind(&pressure)
        .bind(&unit)
        .bind(scale)
        .bind(now)
        .bind(now)
        .execute(db)
        .await?;
    get(db, &id).await
}

/// Any of `{title, items, strokes, paper, paperColor, touch, pressure, unit, scale}`; what is left out stays.
pub async fn update(db: &SqlitePool, id: &str, body: &Value) -> AppResult<Board> {
    let title = body.get("title").and_then(Value::as_str).map(clean_title).transpose()?;
    let paper = one_of(body, "paper", PAPERS)?;
    let touch = one_of(body, "touch", TOUCH)?;
    let pressure = one_of(body, "pressure", PRESSURE)?;
    let colour = body.get("paperColor").and_then(Value::as_str).map(|c| c.chars().take(64).collect::<String>());
    let unit = one_of(body, "unit", UNITS)?;
    let scale = scale_of(body)?;
    let current: Option<(String,)> = sqlx::query_as("SELECT items FROM boards WHERE id = ?").bind(id).fetch_optional(db).await?;
    let current = current.ok_or_else(|| AppError::NotFound(format!("board {id}")))?.0;
    let items = merged_items(&current, body)?;
    sqlx::query(
        "UPDATE boards SET title = COALESCE(?, title), items = COALESCE(?, items), paper = COALESCE(?, paper), \
         paper_color = COALESCE(?, paper_color), touch = COALESCE(?, touch), pressure = COALESCE(?, pressure), \
         unit = COALESCE(?, unit), unit_scale = COALESCE(?, unit_scale), updated_at = ? WHERE id = ?",
    )
    .bind(title)
    .bind(items)
    .bind(paper)
    .bind(colour)
    .bind(touch)
    .bind(pressure)
    .bind(unit)
    .bind(scale)
    .bind(super::now_ts())
    .bind(id)
    .execute(db)
    .await?;
    get(db, id).await
}

pub async fn delete(db: &SqlitePool, id: &str) -> AppResult<()> {
    let done = sqlx::query("DELETE FROM boards WHERE id = ?").bind(id).execute(db).await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("board {id}")));
    }
    Ok(())
}

/// Tell every window and paired device; `source` says which window saved it, so
/// that one does not reload the strokes it just drew.
pub fn announce(app: &AppHandle, id: &str, deleted: bool, source: Option<&str>) {
    let _ = app.emit("boards-changed", json!({ "id": id, "deleted": deleted, "source": source }));
}

#[tauri::command]
pub async fn list_boards(state: State<'_, AppState>, project_id: Option<String>) -> AppResult<Vec<Board>> {
    list(&state.db, project_id.as_deref()).await
}

#[tauri::command]
pub async fn get_board(state: State<'_, AppState>, board_id: String) -> AppResult<Board> {
    get(&state.db, &board_id).await
}

#[tauri::command]
pub async fn create_board(
    app: AppHandle,
    state: State<'_, AppState>,
    title: String,
    project_id: Option<String>,
) -> AppResult<Board> {
    let b = create(&state.db, &json!({ "title": title, "projectId": project_id })).await?;
    announce(&app, &b.id, false, None);
    Ok(b)
}

#[tauri::command]
pub async fn update_board(
    app: AppHandle,
    state: State<'_, AppState>,
    board_id: String,
    title: Option<String>,
    items: Option<Value>,
    paper: Option<String>,
    paper_color: Option<String>,
    touch: Option<String>,
    pressure: Option<String>,
    unit: Option<String>,
    scale: Option<f64>,
    source: Option<String>,
) -> AppResult<Board> {
    // The same keys the HTTP route takes, so the browser mapping sends one body for both.
    let patch = json!({ "title": title, "items": items, "paper": paper, "paperColor": paper_color, "touch": touch, "pressure": pressure, "unit": unit, "scale": scale });
    let patch = Value::Object(patch.as_object().unwrap().iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect());
    let b = update(&state.db, &board_id, &patch).await?;
    announce(&app, &b.id, false, source.as_deref());
    Ok(b)
}

/// Drop a Mermaid flowchart onto a board as boxes and arrows: `{board, added, notCarriedOver}`.
pub async fn flowchart(db: &SqlitePool, id: &str, mermaid: &str) -> AppResult<Value> {
    let g = crate::tools::boards::parse_mermaid(mermaid).map_err(AppError::Invalid)?;
    if g.nodes.is_empty() {
        return Err(AppError::Invalid("the flowchart has no nodes".into()));
    }
    let (b, added) = crate::tools::boards::add_graph(db, id, &g, &[]).await?;
    Ok(json!({ "board": b, "added": added, "notCarriedOver": g.dropped }))
}

/// Lay out what hangs off item `root` (an id, or an item's number) as a tree: `{board, moved}`.
/// `direction` is `down` (default) or `right`. An item with no id yet is given one.
pub async fn layout_tree(db: &SqlitePool, id: &str, root: &str, direction: &str) -> AppResult<Value> {
    use crate::tools::boards::{new_id, tree_layout};
    if !["down", "right"].contains(&direction) { return Err(AppError::Invalid("direction is down or right".into())); }
    let b = get(db, id).await?;
    let mut items: Vec<Value> = b.items.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let at = items.iter().position(|i| i["id"].as_str() == Some(root))
        .or_else(|| root.trim_start_matches('#').parse::<usize>().ok().filter(|n| *n < items.len()))
        .ok_or_else(|| AppError::Invalid(format!("no item {root} on this board; give an item's id or its number from board_read")))?;
    if items[at]["id"].as_str().is_none() {
        items[at]["id"] = json!(new_id());
    }
    let moved = tree_layout(&mut items, at, direction == "right");
    let b = update(db, id, &json!({ "items": items })).await?;
    Ok(json!({ "board": b, "moved": moved }))
}

const PAGE_W: f64 = 800.0;
const PAGE_GAP: f64 = 40.0;
const PER_ROW: usize = 3;
const MAX_PDF_BYTES: u64 = 80 * 1024 * 1024;

/// Page pictures `(data URL, width, height)` as image items, `PAGE_W` wide, three to a row, below what is on the board.
pub fn page_items(existing: &[Value], pages: &[(String, f64, f64)]) -> Vec<Value> {
    let (ox, oy) = crate::tools::boards::extent(existing).map_or((40.0, 40.0), |e| (e[0], e[3] + 80.0));
    let (mut x, mut y, mut row_h) = (ox, oy, 0.0f64);
    let mut out = vec![];
    for (i, (src, w, h)) in pages.iter().enumerate() {
        if i > 0 && i % PER_ROW == 0 {
            x = ox;
            y += row_h + PAGE_GAP;
            row_h = 0.0;
        }
        let ph = (PAGE_W * if *w > 0.0 { h / w } else { 1.4 }).round();
        out.push(json!({ "t": "image", "x": x, "y": y, "w": PAGE_W, "h": ph, "src": src }));
        row_h = row_h.max(ph);
        x += PAGE_W + PAGE_GAP;
    }
    out
}

fn pdf_path(path: &str) -> AppResult<()> {
    if !std::path::Path::new(path).is_absolute() || !path.to_lowercase().ends_with(".pdf") {
        return Err(AppError::Invalid(format!("path must be a PDF's absolute path, not `{path}`")));
    }
    Ok(())
}

/// Put pages of a PDF on a board as pictures to write over. `pages` is a spec like "3" or "1-4,9" (default "1").
/// `{board, placed, pageCount, truncated}`. The window rasterizes them (see `pdf_bridge`), so one has to be open.
pub async fn place_pdf(app: &AppHandle, db: &SqlitePool, id: &str, path: &str, pages: &str) -> AppResult<Value> {
    pdf_path(path)?;
    let p = std::path::Path::new(path);
    let board = get(db, id).await?;
    let len = tokio::fs::metadata(p).await.map_err(|e| AppError::Invalid(format!("cannot read {path}: {e}")))?.len();
    if len > MAX_PDF_BYTES {
        return Err(AppError::Invalid(format!("{path} is {} MB; at most {} MB", len >> 20, MAX_PDF_BYTES >> 20)));
    }
    super::layout::window_takes_it(app)?;
    let bytes = tokio::fs::read(p).await.map_err(|e| AppError::Invalid(format!("cannot read {path}: {e}")))?;
    let spec = if pages.trim().is_empty() { "1" } else { pages };
    let r = crate::pdf_bridge::read_pdf(app, path, spec, crate::pdf_bridge::PdfReadMode::Images, &bytes)
        .await
        .map_err(AppError::Invalid)?;
    let got: Vec<(u32, (String, f64, f64))> = r.pages.iter().filter_map(|pg| Some((pg.page, (pg.image.clone()?, pg.width.unwrap_or(0.0), pg.height.unwrap_or(0.0))))).collect();
    if got.is_empty() {
        return Err(AppError::Invalid(format!("no pages matched `{spec}`; the document has {} pages", r.page_count)));
    }
    let mut all: Vec<Value> = board.items.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    all.extend(page_items(&all.clone(), &got.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>()));
    let b = update(db, id, &json!({ "items": all })).await?;
    Ok(json!({ "board": b, "placed": got.iter().map(|(n, _)| n).collect::<Vec<_>>(), "pageCount": r.page_count, "truncated": r.truncated }))
}

/// A Workings `.dpo` (or `.board`) file as a new board: `{board, imported, dropped: {type: count}}`.
pub async fn import_dpo(db: &SqlitePool, path: &str, project_id: Option<&str>) -> AppResult<Value> {
    if !std::path::Path::new(path).is_absolute() {
        return Err(AppError::Invalid(format!("path must be a file's absolute path, not `{path}`")));
    }
    let mut r = super::dpo_import::read_file(std::path::Path::new(path))?;
    let imported = r.items.len();
    // The board says what was left out, in a note above the drawing, so nobody has to remember it.
    if !r.dropped.is_empty() {
        let list = r.dropped.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ");
        let (x, y) = crate::tools::boards::extent(&r.items).map_or((40.0, 40.0), |e| (e[0], e[1] - 150.0));
        r.items.push(json!({ "t": "note", "x": x, "y": y, "w": 320, "h": 120, "s": format!("Imported from Workings. Left out: {list}."), "bg": "#fecaca" }));
    }
    let (unit, scale) = r.units.clone().map_or((None, None), |(u, k)| (Some(u), Some(k)));
    let b = create(db, &json!({ "title": r.title, "projectId": project_id, "items": r.items, "paper": r.paper, "unit": unit, "scale": scale })).await?;
    Ok(json!({ "board": b, "imported": imported, "dropped": r.dropped }))
}

#[tauri::command]
pub async fn import_dpo_board(app: AppHandle, state: State<'_, AppState>, path: String, project_id: Option<String>) -> AppResult<Value> {
    let out = import_dpo(&state.db, &path, project_id.as_deref()).await?;
    announce(&app, out["board"]["id"].as_str().unwrap_or(""), false, None);
    Ok(out)
}

#[tauri::command]
pub async fn add_pdf_pages(app: AppHandle, state: State<'_, AppState>, board_id: String, path: String, pages: Option<String>) -> AppResult<Value> {
    let out = place_pdf(&app, &state.db, &board_id, &path, pages.as_deref().unwrap_or("1")).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

#[tauri::command]
pub async fn add_flowchart(app: AppHandle, state: State<'_, AppState>, board_id: String, mermaid: String) -> AppResult<Value> {
    let out = flowchart(&state.db, &board_id, &mermaid).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

#[tauri::command]
pub async fn layout_board_tree(app: AppHandle, state: State<'_, AppState>, board_id: String, root: String, direction: Option<String>) -> AppResult<Value> {
    let out = layout_tree(&state.db, &board_id, &root, direction.as_deref().unwrap_or("down")).await?;
    announce(&app, &board_id, false, None);
    Ok(out)
}

#[tauri::command]
pub async fn delete_board(app: AppHandle, state: State<'_, AppState>, board_id: String) -> AppResult<()> {
    delete(&state.db, &board_id).await?;
    announce(&app, &board_id, true, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn a_board_is_made_renamed_drawn_on_listed_and_deleted() {
        let pool = pool().await;
        let b = create(&pool, &json!({ "title": "  Beam  " })).await.unwrap();
        assert_eq!(b.title, "Beam");
        assert_eq!((b.items, b.strokes), (Some(json!([])), Some(json!([]))));
        assert_eq!((b.paper.as_str(), b.touch.as_str()), ("plain", "draw"));
        let line = json!([{ "c": "#000", "w": 2, "p": [0, 0, 0.5, 10, 10, 0.5] }]);
        let b = update(&pool, &b.id, &json!({ "title": "Beam AB", "strokes": line })).await.unwrap();
        assert_eq!((b.title.as_str(), &b.strokes), ("Beam AB", &Some(line.clone())));
        assert_eq!(b.items.as_ref().unwrap()[0]["t"], "stroke", "an old client's strokes become stroke items");
        let all = list(&pool, None).await.unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].items.is_none() && all[0].strokes.is_none(), "a list leaves the items out");
        assert!(list(&pool, Some("nope")).await.unwrap().is_empty());
        assert!(matches!(update(&pool, &b.id, &json!({ "title": " " })).await, Err(AppError::Invalid(_))));
        assert!(matches!(update(&pool, &b.id, &json!({ "strokes": {} })).await, Err(AppError::Invalid(_))));
        assert!(matches!(update(&pool, &b.id, &json!({ "items": {} })).await, Err(AppError::Invalid(_))));
        assert!(matches!(update(&pool, &b.id, &json!({ "paper": "tartan" })).await, Err(AppError::Invalid(_))));
        delete(&pool, &b.id).await.unwrap();
        assert!(matches!(get(&pool, &b.id).await, Err(AppError::NotFound(_))));
        assert!(matches!(delete(&pool, &b.id).await, Err(AppError::NotFound(_))));
    }

    #[tokio::test]
    async fn items_paper_and_touch_save_and_strokes_writes_keep_the_other_items() {
        let pool = pool().await;
        let note = json!({ "t": "note", "x": 1, "y": 2, "w": 100, "h": 80, "s": "hi", "bg": "#fde68a" });
        let b = create(&pool, &json!({ "title": "T", "items": [note], "paper": "grid", "paperColor": "#fffbe6", "touch": "pan", "pressure": "firm" })).await.unwrap();
        assert_eq!((b.paper.as_str(), b.paper_color.as_str(), b.touch.as_str(), b.pressure.as_str()), ("grid", "#fffbe6", "pan", "firm"));
        let b = update(&pool, &b.id, &json!({ "strokes": [{ "c": "ink", "w": 2, "p": [0, 0, 0.5] }] })).await.unwrap();
        let items = b.items.unwrap();
        assert_eq!(items.as_array().unwrap().len(), 2);
        assert_eq!(items[0], note, "the note stays when an old client writes strokes");
        let b = update(&pool, &b.id, &json!({ "paper": "dots" })).await.unwrap();
        assert_eq!((b.paper.as_str(), b.items.unwrap().as_array().unwrap().len()), ("dots", 2));
    }

    #[test]
    fn pdf_pages_are_placed_three_to_a_row_below_what_is_there() {
        let old = vec![json!({ "t": "note", "x": 10, "y": 0, "w": 100, "h": 100, "s": "", "bg": "#fff" })];
        let pages: Vec<(String, f64, f64)> = (0..4).map(|_| ("data:image/jpeg;base64,AA".to_string(), 600.0, 800.0)).collect();
        let items = page_items(&old, &pages);
        assert_eq!(items.len(), 4);
        assert_eq!((items[0]["x"].as_f64(), items[0]["y"].as_f64(), items[0]["h"].as_f64()), (Some(10.0), Some(180.0), Some(1067.0)));
        assert_eq!(items[1]["x"], 850.0);
        assert_eq!((items[3]["x"].as_f64(), items[3]["y"].as_f64()), (Some(10.0), Some(180.0 + 1067.0 + 40.0)), "the fourth starts a row");
    }

    async fn b_unit(pool: &SqlitePool, out: &Value) -> String {
        get(pool, out["board"]["id"].as_str().unwrap()).await.unwrap().unit
    }

    #[tokio::test]
    async fn a_dpo_file_becomes_a_board_with_a_note_of_what_was_left_out() {
        let pool = pool().await;
        let f = std::env::temp_dir().join(format!("w3-{}.dpo", std::process::id()));
        std::fs::write(&f, include_str!("../../tests/fixtures/dpo-every-item.json")).unwrap();
        let out = import_dpo(&pool, f.to_str().unwrap(), None).await.unwrap();
        std::fs::remove_file(&f).ok();
        assert_eq!(out["dropped"]["pdfpage"], 1);
        assert!(out["dropped"].get("graph").is_none(), "graphs, dimensions and symbols now come across");
        assert_eq!((b_unit(&pool, &out).await, ), ("mm".to_string(), ));
        let b = get(&pool, out["board"]["id"].as_str().unwrap()).await.unwrap();
        assert_eq!(b.paper, "grid");
        let items = b.items.unwrap();
        let last = items.as_array().unwrap().last().unwrap();
        assert!(last["s"].as_str().unwrap().starts_with("Imported from Workings. Left out:") && last["s"].as_str().unwrap().contains("1 pdfpage"), "{last}");
        assert!(import_dpo(&pool, "rel.dpo", None).await.is_err());
    }

    #[test]
    fn a_pdf_path_must_be_a_pdf_and_absolute() {
        assert!(pdf_path("/tmp/Notes.PDF").is_ok());
        for bad in ["notes.pdf", "/tmp/x.txt", ""] {
            assert!(matches!(pdf_path(bad), Err(AppError::Invalid(_))), "{bad}");
        }
    }

    #[tokio::test]
    async fn migration_090_turns_old_strokes_into_stroke_items() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        let m = sqlx::migrate!("./migrations");
        let before = sqlx::migrate::Migrator { migrations: m.migrations.iter().filter(|x| x.version < 90).cloned().collect::<Vec<_>>().into(), ..sqlx::migrate::Migrator::DEFAULT };
        before.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, strokes, created_at, updated_at) VALUES ('a','A','[{\"c\":\"ink\",\"w\":2,\"p\":[0,0,0.5]}]',1,1), ('b','B','not json',1,1)")
            .execute(&pool).await.unwrap();
        m.run(&pool).await.unwrap();
        let a = get(&pool, "a").await.unwrap();
        assert_eq!(a.items, Some(json!([{ "c": "ink", "w": 2, "p": [0, 0, 0.5], "t": "stroke" }])));
        assert_eq!(get(&pool, "b").await.unwrap().items, Some(json!([])));
    }
}
