//! `board_read` and `board_write` (Workings phase 4, docs/WORKINGS.md): a model
//! reads a drawing board as text, and adds notes, boxes, text and arrows to it.
//! The same layout and Mermaid parser serve the board menu's "Add a flowchart".
//!
//! An arrow between nodes is a connector: it carries the `id`s of its two ends
//! (`a`, `b`) and the canvas keeps it on them when either moves.

use crate::commands::boards;
use crate::error::{AppError, AppResult};
use crate::llm::types::{Tool, ToolFunction};
use regex::Regex;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;

const MAX_NODES: usize = 60;
const MAX_EDGES: usize = 120;
const MAX_MARKS: usize = 100;
const NOTE_W: f64 = 170.0;
const TEXT_SIZE: f64 = 16.0;
const GAP: f64 = 60.0;

/// The symbol kinds the canvas draws and each one's usual size (`src/lib/symbols.ts`, the original's set); `source` and `wall` are the first port's names.
pub const SYMBOL_SIZES: &[(&str, f64, f64)] = &[
    ("resistor", 80.0, 24.0), ("resistorBox", 80.0, 24.0), ("capacitor", 60.0, 40.0), ("inductor", 80.0, 20.0), ("diode", 70.0, 30.0), ("dcSource", 70.0, 44.0),
    ("acSource", 70.0, 44.0), ("currentSource", 70.0, 44.0), ("battery", 60.0, 40.0), ("switch", 80.0, 30.0), ("ground", 40.0, 32.0), ("junction", 10.0, 10.0),
    ("opamp", 90.0, 80.0), ("and", 84.0, 50.0), ("nand", 84.0, 50.0), ("or", 84.0, 50.0), ("nor", 84.0, 50.0), ("xor", 84.0, 50.0), ("xnor", 84.0, 50.0),
    ("buffer", 80.0, 40.0), ("not", 80.0, 40.0), ("dff", 80.0, 90.0), ("jkff", 80.0, 90.0), ("srlatch", 80.0, 90.0), ("spring", 80.0, 24.0), ("damper", 80.0, 30.0),
    ("pin", 50.0, 40.0), ("roller", 50.0, 48.0), ("fixed", 24.0, 70.0), ("mass", 60.0, 50.0), ("pulley", 50.0, 50.0), ("source", 70.0, 44.0), ("wall", 24.0, 70.0),
];
pub fn symbol_size(kind: &str) -> Option<(f64, f64)> { SYMBOL_SIZES.iter().find(|k| k.0 == kind).map(|k| (k.1, k.2)) }

/// Items for a call's `marks`; an error names the first mark that is wrong.
pub fn marks_items(marks: &[Value]) -> Result<Vec<Value>, String> {
    let need = |m: &Value, keys: &[&str]| -> Result<(), String> {
        match keys.iter().find(|k| !m[**k].is_number()) { Some(k) => Err(format!("a {} mark needs a number for {k}", s(m, "type"))), None => Ok(()) }
    };
    if marks.len() > MAX_MARKS { return Err(format!("at most {MAX_MARKS} marks in one call")); }
    let mut out = vec![];
    for m in marks {
        let size_ok = |k: &str| m[k].as_f64().map_or(true, |v| v > 0.0 && v <= 10_000.0);
        if let Some(k) = ["w", "h", "size"].iter().find(|k| !size_ok(k)) { return Err(format!("a {} mark's {k} must be between 0 and 10000", s(m, "type"))); }
        if s(m, "label").chars().count() > 200 || s(m, "tex").chars().count() > 2000 { return Err("a mark's label is at most 200 characters and its tex 2000".into()); }
        out.push(match m["type"].as_str().unwrap_or("") {
            "dimension" => {
                need(m, &["x1", "y1", "x2", "y2"])?;
                let mut d = json!({ "t": "dim", "c": "ink", "w": 2, "x1": num(m, "x1"), "y1": num(m, "y1"), "x2": num(m, "x2"), "y2": num(m, "y2"), "off": m["offset"].as_f64().unwrap_or(-28.0) });
                if !s(m, "label").is_empty() { d["s"] = json!(s(m, "label")); }
                d
            }
            "line" => {
                need(m, &["x1", "y1", "x2", "y2"])?;
                let mut l = json!({ "t": "shape", "k": if m["arrow"] == true { "arrow" } else { "line" }, "c": "ink", "w": 2, "x1": num(m, "x1"), "y1": num(m, "y1"), "x2": num(m, "x2"), "y2": num(m, "y2") });
                if m["arrow"] == true { l["he"] = json!("closed"); }
                match m["bend"].as_f64() {
                    Some(b) if b.abs() > 1.0 => return Err("a line mark's bend is between -1 and 1".into()),
                    Some(b) if b != 0.0 => l["cv"] = json!([0.5, b]), // the board's bend: the middle, along and across the chord
                    _ => {}
                }
                l
            }
            "ruler" => { need(m, &["x1", "y1", "x2", "y2"])?; json!({ "t": "ruler", "c": "ink", "x1": num(m, "x1"), "y1": num(m, "y1"), "x2": num(m, "x2"), "y2": num(m, "y2") }) }
            "angle" => { need(m, &["x", "y", "x1", "y1", "x2", "y2"])?; json!({ "t": "angle", "c": "ink", "w": 2, "x": num(m, "x"), "y": num(m, "y"), "x1": num(m, "x1"), "y1": num(m, "y1"), "x2": num(m, "x2"), "y2": num(m, "y2") }) }
            "symbol" => {
                need(m, &["x", "y"])?;
                let kind = s(m, "kind");
                let Some((w, h)) = symbol_size(&kind) else { return Err(format!("symbol kind {kind} is not one of {}", SYMBOL_SIZES[..31].iter().map(|k| k.0).collect::<Vec<_>>().join(", "))) };
                let mut o = json!({ "t": "symbol", "kind": kind, "c": "ink", "x": num(m, "x"), "y": num(m, "y"), "w": m["w"].as_f64().unwrap_or(w), "h": m["h"].as_f64().unwrap_or(h) });
                if let Some(r) = m["rot"].as_f64() { o["rot"] = json!(r.to_radians()); }
                if !s(m, "label").is_empty() { o["s"] = json!(s(m, "label")); }
                o
            }
            "graph" => {
                need(m, &["x", "y"])?;
                let fns: Vec<String> = m["functions"].as_array().into_iter().flatten().filter_map(|f| f.as_str()).map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect();
                if fns.is_empty() || fns.len() > 6 || fns.iter().any(|f| f.chars().count() > 200) { return Err("a graph mark needs 1 to 6 functions of x (or arcs, \"arc(cx, cy, r, from_deg, to_deg)\") in `functions`, e.g. [\"sin(x)\"]".into()); }
                let range = |k: &str| -> Option<(f64, f64)> { let a = m[k].as_array()?; let (lo, hi) = (a.first()?.as_f64()?, a.get(1)?.as_f64()?); (hi > lo).then_some((lo, hi)) };
                let (x0, x1) = range("x_range").unwrap_or((-10.0, 10.0));
                let mut g = json!({ "t": "graph", "c": "ink", "x": num(m, "x"), "y": num(m, "y"), "w": m["w"].as_f64().unwrap_or(420.0), "h": m["h"].as_f64().unwrap_or(280.0), "fns": fns, "x0": x0, "x1": x1 });
                if let Some((lo, hi)) = range("y_range") { g["y0"] = json!(lo); g["y1"] = json!(hi); }
                g
            }
            "math" => {
                need(m, &["x", "y"])?;
                if s(m, "tex").trim().is_empty() { return Err("a math mark needs TeX in `tex`".into()); }
                json!({ "t": "math", "c": "ink", "x": num(m, "x"), "y": num(m, "y"), "s": s(m, "tex"), "size": m["size"].as_f64().unwrap_or(24.0) })
            }
            "calc" => {
                need(m, &["x", "y"])?;
                let text = worksheet(&s(m, "text"));
                if text.trim().is_empty() { return Err("a calc mark needs sums in `text`, one a line".into()); }
                json!({ "t": "text", "c": "ink", "x": num(m, "x"), "y": num(m, "y"), "s": text, "size": 18 })
            }
            other => return Err(format!("mark type {other} is not line, dimension, ruler, angle, symbol, graph, math or calc")),
        });
    }
    Ok(out)
}

/// A worksheet answered: each line as `sum = answer` (an error as `sum  (why)`), blank lines kept.
fn worksheet(text: &str) -> String {
    crate::calc::lines(text).iter().map(|l| match (l["out"].as_str().unwrap_or(""), l["err"].as_str()) {
        (_, Some(e)) => format!("{}  ({e})", l["src"].as_str().unwrap_or("")),
        ("", None) => l["src"].as_str().unwrap_or("").to_string(),
        (o, None) => format!("{} = {o}", l["src"].as_str().unwrap_or("").trim()),
    }).collect::<Vec<_>>().join("\n")
}

fn fmt_len(len: f64, unit: &str, scale: f64) -> String {
    let prec = match unit { "mm" => 1, "cm" => 2, "in" => 3, _ => 0 };
    format!("{:.prec$} {unit}", len * scale)
}

pub fn definitions() -> Vec<Tool> {
    vec![
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "board_read".into(),
                description: "Read a board as text: items numbered #n (use that number to edit or join one), positions, a summary of pen strokes. Without board_id, list boards.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "board_id": { "type": "string" },
                        "view": { "type": "boolean", "description": "Return a picture" },
                        "page": { "type": "number" },
                        "items": { "type": "array", "items": { "type": "string" }, "description": "Frame #n ids" },
                        "around": { "type": "string", "description": "Frame the item with this text" },
                        "rect": { "type": "object", "description": "Frame {x,y,w,h}" }
                    }
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "board_fill".into(),
                description: "Put a frame on a board that keeps itself filled with the user's chats as cards: rule project (its chats), running (what is running now), goal (a goal in detail), or grid (The Grid: a board with a frame for each). Never starts a chat. Without board_id, a new board (title).".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "rule": { "type": "string", "enum": ["project", "running", "goal", "grid"] },
                        "id": { "type": "string", "description": "The project or goal: its id or name" },
                        "board_id": { "type": "string" },
                        "title": { "type": "string" }
                    },
                    "required": ["rule"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "board_write".into(),
                description: "Add to a board the user sees: notes, boxes, diamonds, arrows, a Mermaid flowchart, or marks. To change what is there use `edits`, never a second copy drawn on top; locked items are refused. Pass `revision` with edits: if someone else changed the board since, they are refused. Edges name nodes of this call by id, or an item already on the board as #n. Nodes without x,y go below what is there; to place them yourself read the board first (a box is about 110x50, a note 170x90). Give board_id, or title for a new board.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "board_id": { "type": "string" },
                        "title": { "type": "string" },
                        "nodes": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": { "type": "string" },
                                    "text": { "type": "string" },
                                    "kind": { "type": "string", "enum": ["note", "box", "ellipse", "diamond", "text"] },
                                    "color": { "type": "string", "description": "Colour name or CSS" },
                                    "x": { "type": "number" },
                                    "y": { "type": "number" }
                                },
                                "required": ["text"]
                            }
                        },
                        "edges": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": { "from": { "type": "string" }, "to": { "type": "string" }, "label": { "type": "string" }, "route": { "type": "string", "enum": ["straight", "elbow"] } },
                                "required": ["from", "to"]
                            }
                        },
                        "revision": { "type": "number", "description": "From board_read or your last board_write" },
                        "edits": {
                            "type": "array",
                            "description": "Change items by #n (its number in board_read): text; color (a box's fill, a note's paper, a line's ink); dx/dy move by; x/y move the top-left to; w/h resize; delete. Arrows stay on the items they join; deleting an item deletes its arrows.",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "item": { "type": "string" }, "text": { "type": "string" }, "color": { "type": "string" },
                                    "dx": { "type": "number" }, "dy": { "type": "number" }, "x": { "type": "number" }, "y": { "type": "number" },
                                    "w": { "type": "number" }, "h": { "type": "number" }, "delete": { "type": "boolean" }
                                },
                                "required": ["item"]
                            }
                        },
                        "marks": {
                            "type": "array",
                            "description": "Board units. line{x1,y1,x2,y2,arrow?,bend? -1..1} dimension{x1,y1,x2,y2,offset?,label?} ruler{x1,y1,x2,y2} angle{x,y,x1,y1,x2,y2} symbol{kind,x,y,w?,h?,label?,rot? (deg clockwise)} graph{x,y,w?,h?,functions[] (each y=f(x), or an arc: \"arc(cx, cy, radius, from_deg, to_deg)\" counter-clockwise),x_range?,y_range?} math{x,y,tex,size?} calc{x,y,text: a sum a line}",
                            "items": { "type": "object", "properties": { "type": { "type": "string", "enum": ["line", "dimension", "ruler", "angle", "symbol", "graph", "math", "calc"] } }, "required": ["type"] }
                        },
                        "cards": {
                            "type": "array",
                            "description": "Chats to show on the board as live cards (the user's chats, by id; the board stores which chat, never its words). Without x,y a card takes the next free place in a grid of cards. A card is about 440x320; read the board for where they are.",
                            "items": { "type": "object", "properties": { "chat": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" }, "w": { "type": "number" }, "h": { "type": "number" } }, "required": ["chat"] }
                        },
                        "widgets": {
                            "type": "array",
                            "description": "Widgets the app keeps up to date: chats (a list of the user's chats; filter by zone id, project id, state needs|working|done, q: words in the name), needs (the chats that need the user), spend (today's spend), goal (a goal's progress; filter.goal is its id). Without x,y each takes the next free place among the cards.",
                            "items": { "type": "object", "properties": { "kind": { "type": "string", "enum": ["chats", "needs", "spend", "goal", "goals-week"] }, "filter": { "type": "object", "properties": { "zone": { "type": "string" }, "project": { "type": "string" }, "state": { "type": "string", "enum": ["needs", "working", "done"] }, "q": { "type": "string" }, "goal": { "type": "string" } } }, "x": { "type": "number" }, "y": { "type": "number" }, "w": { "type": "number" }, "h": { "type": "number" } }, "required": ["kind"] }
                        },
                        "windows": {
                            "type": "array",
                            "description": "Tabs of the app shown as windows: far out a picture, zoomed in the real thing. tab is a tab id as GET /api/layout names them: @ws:terminals, @ws:browser, @ws:files (each about the chat in `chat`), goal:<id>, goal:all, @settings:automations, or a file's absolute path. Without x,y each takes the next free place among the cards. About 560x420.",
                            "items": { "type": "object", "properties": { "tab": { "type": "string" }, "chat": { "type": "string" }, "x": { "type": "number" }, "y": { "type": "number" }, "w": { "type": "number" }, "h": { "type": "number" } }, "required": ["tab"] }
                        },
                        "notebooks": {
                            "type": "array",
                            "description": "A meeting notebook's card, put here or changed: {notebook: id, tab?: transcript|notes|todos|readings, x?, y?, w?, h?}",
                            "items": { "type": "object", "properties": { "notebook": { "type": "string" } }, "required": ["notebook"] }
                        },
                        "page": { "description": "Page number or name (a new name adds one)", "type": ["number", "string"] },
                        "unit": { "type": "string", "enum": ["px", "mm", "cm", "in"] },
                        "scale": { "type": "number" },
                        "direction": { "type": "string", "enum": ["down", "right"] },
                        "mermaid": { "type": "string" }
                    }
                }),
            },
        },
    ]
}

// ---------------------------------------------------------------- reading

const CLUSTER: f64 = 24.0;

fn num(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

fn one_line(t: &str) -> String {
    t.replace('\n', " / ")
}

/// What kind of tab a window card shows, in a word or two: never which chat, goal or file, which are the owner's.
fn window_word(tab: &str) -> &'static str {
    match tab {
        "@ws:terminals" => "a terminal",
        "@ws:browser" => "a browser",
        "@ws:files" => "a files",
        "goal:all" => "the goals list",
        "@settings:automations" => "the Automations list",
        "@everything" => "an Everything",
        t if t.starts_with("@ws:") => "a chat's panel",
        t if t.starts_with("goal:") => "a goal",
        t if t.starts_with("plan:") => "a chat's plan",
        t if t.starts_with("study:") => "a study",
        t if t.starts_with('/') || t.contains(":\\") || t.contains(":/") || t.starts_with("\\\\") => "a file",
        _ => "a kind this app doesn't know: a",
    }
}

pub(crate) fn rect_of(it: &Value) -> Option<[f64; 4]> {
    match it["t"].as_str()? {
        "note" | "image" | "symbol" | "graph" | "frame" | "chat" | "goal" | "widget" | "window" | "auto" | "notebook" => Some([num(it, "x"), num(it, "y"), num(it, "x") + num(it, "w"), num(it, "y") + num(it, "h")]),
        "text" | "math" => {
            let lines: Vec<&str> = it["s"].as_str().unwrap_or("").split('\n').collect();
            let size = it["size"].as_f64().unwrap_or(TEXT_SIZE);
            let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1) as f64 * size * 0.6;
            Some([num(it, "x"), num(it, "y"), num(it, "x") + w, num(it, "y") + lines.len() as f64 * size * 1.25])
        }
        "shape" => Some([num(it, "x1").min(num(it, "x2")), num(it, "y1").min(num(it, "y2")), num(it, "x1").max(num(it, "x2")), num(it, "y1").max(num(it, "y2"))]),
        "dim" | "ruler" | "angle" => {
            let (mut x0, mut y0, mut x1, mut y1) = (num(it, "x1").min(num(it, "x2")), num(it, "y1").min(num(it, "y2")), num(it, "x1").max(num(it, "x2")), num(it, "y1").max(num(it, "y2")));
            if it["t"] == "angle" { x0 = x0.min(num(it, "x")); y0 = y0.min(num(it, "y")); x1 = x1.max(num(it, "x")); y1 = y1.max(num(it, "y")); }
            Some([x0, y0, x1, y1])
        }
        "stroke" => {
            let p = it["p"].as_array()?;
            let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
            for c in p.chunks(3).filter(|c| c.len() >= 2) {
                let (x, y) = (c[0].as_f64()?, c[1].as_f64()?);
                x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y);
            }
            (x0 <= x1).then_some([x0, y0, x1, y1])
        }
        _ => None,
    }
}

fn contains(r: &[f64; 4], x: f64, y: f64) -> bool {
    x >= r[0] - CLUSTER && x <= r[2] + CLUSTER && y >= r[1] - CLUSTER && y <= r[3] + CLUSTER
}

/// The ids of a board's pages, in order (none when it has only the one, unnamed).
pub fn page_ids(pages: &Value) -> Vec<String> {
    pages.as_array().into_iter().flatten().filter_map(|p| p["id"].as_str().map(str::to_string)).collect()
}

/// Which page (0 is the first) an item is on: its `pg`, or the first when it has none or names one that is gone.
pub fn page_of(it: &Value, ids: &[String]) -> usize {
    it["pg"].as_str().and_then(|g| ids.iter().position(|i| i == g)).unwrap_or(0)
}

/// Mark new items as belonging to page `page` (the first page's items carry no `pg`).
pub fn tag_page(items: &mut [Value], ids: &[String], page: usize) {
    if page > 0 {
        for i in items.iter_mut() { i["pg"] = json!(ids[page]); }
    }
}

pub fn extent(items: &[Value]) -> Option<[f64; 4]> {
    items.iter().filter_map(rect_of).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
}

fn r0(r: &[f64; 4]) -> String {
    format!("{:.0},{:.0} {:.0}x{:.0}", r[0], r[1], r[2] - r[0], r[3] - r[1])
}

/// A board as compact text. Items are numbered `#n` in drawing order; an arrow
/// says which items its ends land on.
#[cfg(test)]
pub fn read_text(b: &boards::Board) -> String {
    read_text_named(b, &HashMap::new())
}

/// A board as compact text, items numbered `#n`, with chat cards named: `cards` holds, for each chat a card shows, its name and state. A card whose chat
/// isn't in it reads as a private chat (all of them, for the board's shared chat and its guests). Never the chat's words.
pub fn read_text_named(b: &boards::Board, cards: &HashMap<String, String>) -> String {
    let items: Vec<Value> = b.items.as_ref().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let mut out = format!("Board \"{}\" (id {}, revision {}), paper {}, {} items", b.title, b.id, b.updated_at, b.paper, items.len());
    if b.unit != "px" { out += &format!(", measured in {} (1 board unit = {} {})", b.unit, b.scale, b.unit); }
    if let Some(e) = extent(&items) {
        out += &format!(", covering {}", r0(&e));
    }
    out.push('\n');
    let page_ids = page_ids(&b.pages);
    if page_ids.len() > 1 {
        let names = b.pages.as_array().unwrap().iter().enumerate().map(|(n, p)| format!("{} \"{}\" ({} items)", n + 1, s(p, "name"), items.iter().filter(|i| page_of(i, &page_ids) == n).count())).collect::<Vec<_>>().join(", ");
        out += &format!("Pages: {names}; item lines on a later page are marked [pN]\n");
    }
    let by_id = |id: &str| items.iter().position(|i| i["id"].as_str() == Some(id));
    let label_at = |x: f64, y: f64| -> String {
        items
            .iter()
            .enumerate()
            .filter(|(_, it)| matches!(it["t"].as_str(), Some("note" | "image" | "text")) || (it["t"] == "shape" && it["k"] != "arrow" && it["k"] != "line"))
            .find(|(_, it)| rect_of(it).is_some_and(|r| contains(&r, x, y)))
            .map(|(i, _)| format!("#{i}"))
            .unwrap_or_else(|| format!("({x:.0},{y:.0})"))
    };
    let (mut strokes, mut marks, mut colours) = (0, 0, Vec::<String>::new());
    let mut stroke_box: Option<[f64; 4]> = None;
    for (i, it) in items.iter().enumerate() {
        let line_at = out.len();
        match it["t"].as_str().unwrap_or("") {
            "note" => out += &format!("#{i} note [{}] {}: {}\n", s(it, "bg"), r0(&rect_of(it).unwrap()), one_line(&s(it, "s"))),
            "text" => out += &format!("#{i} text {}: {}\n", r0(&rect_of(it).unwrap()), one_line(&s(it, "s"))),
            "image" => out += &format!("#{i} image {}\n", r0(&rect_of(it).unwrap())),
            "chat" => out += &format!("#{i} chat card {}: {}\n", r0(&rect_of(it).unwrap()), it["chat"].as_str().and_then(|c| cards.get(c)).map_or("a private chat", String::as_str)),
            "goal" => out += &format!("#{i} goal frame {}: a goal's lead and sub-agents, laid out by the app\n", r0(&rect_of(it).unwrap())),
            "auto" => out += &format!("#{i} automation frame {}: an automation's steps, laid out by the app\n", r0(&rect_of(it).unwrap())),
            "widget" => out += &format!("#{i} widget {}: {}, filled in by the app\n", r0(&rect_of(it).unwrap()), match it["kind"].as_str() { Some("chats") => "a list of chats", Some("needs") => "the chats that need the user", Some("spend") => "today's spend", Some("goal") => "a goal's progress", Some("goals-week") => "the week's goal summary", _ => "a kind this app doesn't know" }),
            "window" => out += &format!("#{i} window {}: {} window, shown by the app\n", r0(&rect_of(it).unwrap()), window_word(&s(it, "tab"))),
            "notebook" => out += &format!("#{i} meeting notebook {}: {}\n", r0(&rect_of(it).unwrap()), it["notebook"].as_str().and_then(|n| cards.get(n)).map_or("a private recording", String::as_str)),
            "dim" => {
                let len = (num(it, "x2") - num(it, "x1")).hypot(num(it, "y2") - num(it, "y1"));
                let text = if s(it, "s").is_empty() { fmt_len(len, &b.unit, b.scale) } else { s(it, "s") };
                out += &format!("#{i} dimension {text} from {:.0},{:.0} to {:.0},{:.0}\n", num(it, "x1"), num(it, "y1"), num(it, "x2"), num(it, "y2"));
            }
            "ruler" => out += &format!("#{i} ruler {} along {}\n", fmt_len((num(it, "x2") - num(it, "x1")).hypot(num(it, "y2") - num(it, "y1")), &b.unit, b.scale), r0(&rect_of(it).unwrap())),
            "angle" => {
                let (ux, uy, wx, wy) = (num(it, "x1") - num(it, "x"), num(it, "y1") - num(it, "y"), num(it, "x2") - num(it, "x"), num(it, "y2") - num(it, "y"));
                let d = ux.hypot(uy) * wx.hypot(wy);
                let deg = if d > 0.0 { ((ux * wx + uy * wy) / d).clamp(-1.0, 1.0).acos().to_degrees() } else { 0.0 };
                out += &format!("#{i} angle {deg:.1} degrees at {:.0},{:.0}\n", num(it, "x"), num(it, "y"));
            }
            "graph" => {
                let fns = it["fns"].as_array().map(|f| f.iter().filter_map(Value::as_str).map(|f| format!("y = {f}")).collect::<Vec<_>>().join("; ")).unwrap_or_default();
                let y = if it["y0"].is_number() { format!(", y {} to {}", num(it, "y0"), num(it, "y1")) } else { String::new() };
                out += &format!("#{i} graph of {fns} over x {} to {}{y} at {}\n", num(it, "x0"), num(it, "x1"), r0(&rect_of(it).unwrap()));
            }
            "frame" => out += &format!("#{i} frame{} {}\n", if s(it, "s").is_empty() { String::new() } else { format!(" \"{}\"", one_line(&s(it, "s"))) }, r0(&rect_of(it).unwrap())),
            "math" => out += &format!("#{i} maths {}: {}\n", r0(&rect_of(it).unwrap()), one_line(&s(it, "s"))),
            "symbol" => out += &format!("#{i} symbol {} {}{}\n", s(it, "kind"), r0(&rect_of(it).unwrap()), if s(it, "s").is_empty() { String::new() } else { format!(": {}", one_line(&s(it, "s"))) }),
            "shape" => {
                let k = s(it, "k");
                let end = |id: &str, x: &str, y: &str| match it[id].as_str().and_then(by_id) {
                    Some(j) => format!("#{j}"),
                    None => label_at(num(it, x), num(it, y)),
                };
                let words = if s(it, "s").is_empty() { String::new() } else { format!(": {}", one_line(&s(it, "s"))) };
                if k == "arrow" || k == "line" {
                    let route = if it["r"] == "elbow" { " (elbow)".to_string() } else if let Some(b) = it["cv"][1].as_f64().filter(|b| b.abs() > 1e-6) { format!(" (bent {b:.2})") } else { String::new() };
                    let cn = if it["cn"] == true { " (connected: hands it to the chat)" } else { "" }; // the owner's; an agent's arrow into a chat card stays a line
                    out += &format!("#{i} {k} {} -> {}{route}{cn}{words}\n", end("a", "x1", "y1"), end("b", "x2", "y2"));
                } else {
                    let fill = if s(it, "f").is_empty() { String::new() } else { format!(" [{}]", s(it, "f")) };
                    out += &format!("#{i} {k}{fill}{} {}{words}\n", if it["lk"] == true { " (locked)" } else { "" }, r0(&rect_of(it).unwrap()));
                }
            }
            "stroke" => {
                strokes += 1;
                if it["e"] == true { marks += 1; }
                let c = s(it, "c");
                if !colours.contains(&c) { colours.push(c); }
                if let Some(r) = rect_of(it) {
                    stroke_box = Some(stroke_box.map_or(r, |a| [a[0].min(r[0]), a[1].min(r[1]), a[2].max(r[2]), a[3].max(r[3])]));
                }
            }
            _ => {}
        }
        let p = page_of(it, &page_ids);
        if p > 0 && out.len() > line_at {
            out.insert_str(line_at + format!("#{i} ").len(), &format!("[p{}] ", p + 1));
        }
    }
    if let Some(r) = stroke_box {
        out += &format!("{strokes} pen strokes ({marks} highlighter) in {}, colours {}\n", r0(&r), colours.join(" "));
    }
    out
}

/// The revisions each chat has seen of each board: the one it last read, then those its own changes made after it, so a
/// revision it was told earlier in that chain still stands (nobody else changed the board in between, and every item it
/// read has the number it had).
static LAST_READ: std::sync::Mutex<Option<std::collections::HashMap<(String, String), Vec<i64>>>> = std::sync::Mutex::new(None);

fn note_read(chat_id: &str, board_id: &str, rev: i64) {
    LAST_READ.lock().unwrap().get_or_insert_with(Default::default).insert((chat_id.into(), board_id.into()), vec![rev]);
}

fn note_own_edit(chat_id: &str, board_id: &str, rev: i64) {
    if let Some(v) = LAST_READ.lock().unwrap().get_or_insert_with(Default::default).get_mut(&(chat_id.to_string(), board_id.to_string())) { v.push(rev); }
}

/// The numbers the chat read name other items now: it has to read the board again before it uses one.
fn forget_read(chat_id: &str, board_id: &str) {
    LAST_READ.lock().unwrap().get_or_insert_with(Default::default).remove(&(chat_id.to_string(), board_id.to_string()));
}

fn chain(chat_id: &str, board_id: &str) -> Vec<i64> {
    LAST_READ.lock().unwrap().as_ref().and_then(|m| m.get(&(chat_id.to_string(), board_id.to_string())).cloned()).unwrap_or_default()
}

fn last_read(chat_id: &str, board_id: &str) -> Option<i64> {
    chain(chat_id, board_id).last().copied()
}

/// The board text shown to a chat without it asking (injected before a question): remembers the revision like `board_read`, so a first edit needs no extra read.
pub fn read_text_for(chat_id: &str, b: &boards::Board) -> String {
    read_named_for(chat_id, b, &HashMap::new())
}
/// `read_text_for` with chat cards named (`card_names`): only for the board's owner's own chats, never a shared board's.
pub fn read_named_for(chat_id: &str, b: &boards::Board, cards: &HashMap<String, String>) -> String {
    note_read(chat_id, &b.id, b.updated_at);
    read_text_named(b, cards)
}

/// The name and state of each chat the board's cards show, for an agent of the owner's: `"Title" (working)`; and what each
/// notebook's write-up says. None for a
/// chat that asks from a shared board (its room): there every card is a private chat.
pub async fn card_names(db: &SqlitePool, app: Option<&tauri::AppHandle>, chat_id: &str, b: &boards::Board) -> HashMap<String, String> {
    let ids: Vec<String> = b.items.as_ref().and_then(Value::as_array).map(|a| a.iter().filter(|i| i["t"] == "chat").filter_map(|i| i["chat"].as_str().filter(|c| !c.is_empty()).map(str::to_string)).collect()).unwrap_or_default();
    let books: Vec<String> = b.items.as_ref().and_then(Value::as_array).map(|a| a.iter().filter(|i| i["t"] == "notebook").filter_map(|i| i["notebook"].as_str().map(str::to_string)).collect()).unwrap_or_default();
    if (ids.is_empty() && books.is_empty()) || crate::remote::share::room_board(db, chat_id).await.is_some() { return HashMap::new(); }
    let running: Vec<String> = match app.and_then(|a| tauri::Manager::try_state::<crate::state::AppState>(a)) {
        Some(st) => st.active_streams.read().await.keys().cloned().collect(),
        None => vec![],
    };
    let mut out = HashMap::new();
    for id in ids {
        let row: Option<(String, Option<String>)> = sqlx::query_as("SELECT title, lock_kind FROM chats WHERE id = ?1").bind(&id).fetch_optional(db).await.ok().flatten();
        let said = match row {
            None => "a deleted chat".to_string(),
            Some((_, Some(_))) => "a locked chat".to_string(),
            Some((t, None)) => format!("{:?} ({})", t, if running.iter().any(|k| k == &id || k.starts_with(&format!("{id}::"))) { "working" } else { "idle" }),
        };
        out.insert(id, said);
    }
    for id in books {
        let said = match crate::notebook::get(db, &id).await { Ok(nb) => crate::notebook::in_words(&nb), Err(_) => "a recording that is not on this computer".to_string() };
        out.insert(id, said);
    }
    out
}

pub async fn read(args: &Value, db: &SqlitePool, chat_id: &str, app: Option<&tauri::AppHandle>) -> AppResult<String> {
    let Some(id) = args["board_id"].as_str().filter(|i| !i.is_empty()) else {
        let all = boards::list(db, None).await?;
        return Ok(json!({ "boards": all.iter().map(|b| json!({ "id": b.id, "title": b.title })).collect::<Vec<_>>() }).to_string());
    };
    match boards::get(db, id).await {
        Ok(b) => { let names = card_names(db, app, chat_id, &b).await; Ok(read_named_for(chat_id, &b, &names)) }
        Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
    }
}

/// `board_read` with `view: true`: a picture of the board (see `board_snapshot`).
pub async fn view(args: &Value, db: &SqlitePool, app: &tauri::AppHandle, can_see: bool) -> AppResult<String> {
    let Some(id) = args["board_id"].as_str().filter(|i| !i.is_empty()) else {
        return Ok(json!({ "error": "view needs a board_id" }).to_string());
    };
    if !can_see {
        return Ok(json!({ "error": "The active model can't accept images; read the board as text with board_read (no view)." }).to_string());
    }
    let v = match crate::board_snapshot::parse(args) { Ok(v) => v, Err(e) => return Ok(json!({ "error": e }).to_string()) };
    Ok(match crate::board_snapshot::snapshot(app, db, id, &v).await {
        Ok((url, caption)) => crate::board_snapshot::as_tool_result(&url, &caption),
        Err(e) => json!({ "error": e.to_string() }).to_string(),
    })
}

// ---------------------------------------------------------------- Mermaid

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: String,
    pub text: String,
    /// `note`, `box`, `ellipse`, `diamond` or `text`.
    pub kind: String,
    pub color: Option<String>,
    pub at: Option<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub label: String,
    pub arrow: bool,
    pub elbow: bool,
}

#[derive(Debug, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// `down` or `right`.
    pub direction: String,
    /// What the parser did not carry over.
    pub dropped: Vec<String>,
}

fn clean_label(t: &str) -> String {
    let t = t.trim().trim_matches('"').trim();
    Regex::new(r"(?i)<br\s*/?>").unwrap().replace_all(t, "\n").replace("\\n", "\n")
}

impl Graph {
    fn node(&mut self, id: &str, shape: Option<(&str, &str)>) {
        let (kind, text) = match shape {
            Some((k, t)) => (k, clean_label(t)),
            None => ("box", String::new()),
        };
        if let Some(n) = self.nodes.iter_mut().find(|n| n.id == id) {
            if shape.is_some() { n.kind = kind.into(); n.text = text; }
        } else {
            let text = if text.is_empty() { id.to_string() } else { text };
            self.nodes.push(Node { id: id.into(), text, kind: kind.into(), color: None, at: None });
        }
    }
}

/// A Mermaid `flowchart` / `graph` (TD, TB, BT, LR, RL): nodes in `[ ]`, `( )`,
/// `(( ))`, `{ }`, edges `-->`, `---`, `-.->`, `==>`, with `|label|` or `-- label -->`,
/// chained and `;`-separated. Anything else (subgraphs, styles, clicks) is
/// listed in `dropped`. A `{ }` decision is a diamond.
pub fn parse_mermaid(src: &str) -> Result<Graph, String> {
    let node_re = Regex::new(r#"^\s*(\w+)\s*(?:\[\[(.*?)\]\]|\[\((.*?)\)\]|\[/(.*?)/\]|\["(.*?)"\]|\[(.*?)\]|\(\((.*?)\)\)|\(\[(.*?)\]\)|\("(.*?)"\)|\((.*?)\)|\{\{(.*?)\}\}|\{"(.*?)"\}|\{(.*?)\})?"#).unwrap();
    let link_re = Regex::new(r"^\s*(?:--\s+(.+?)\s+(-->|---)|==\s+(.+?)\s+(==>|===)|(<?-->|---|-\.->|-\.-|==>|===|--[ox]|<-->))\s*(?:\|([^|]*)\|)?").unwrap();
    let head = Regex::new(r"(?i)^\s*(flowchart|graph)\s*(TD|TB|BT|LR|RL)?\s*;?\s*$").unwrap();
    let mut g = Graph { direction: "down".into(), ..Default::default() };
    let mut seen_head = false;
    for raw in src.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("%%") { continue; }
        if !seen_head {
            let Some(c) = head.captures(line) else { return Err("a Mermaid flowchart starts with `flowchart TD` or `graph LR`".into()) };
            if matches!(c.get(2).map(|m| m.as_str().to_uppercase()).as_deref(), Some("LR" | "RL")) { g.direction = "right".into(); }
            seen_head = true;
            continue;
        }
        let first = line.split_whitespace().next().unwrap_or("");
        if matches!(first, "subgraph" | "end" | "classDef" | "class" | "style" | "linkStyle" | "click" | "direction") {
            g.dropped.push(line.chars().take(60).collect());
            continue;
        }
        for stmt in line.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let mut rest = stmt;
            let mut prev: Option<String> = None;
            let mut pending: Option<(String, bool)> = None;
            let mut guard = 0;
            while !rest.trim().is_empty() && guard < 64 {
                guard += 1;
                let Some(c) = node_re.captures(rest) else { break };
                let id = c[1].to_string();
                let label = (2..=13).find_map(|i| c.get(i)).map(|m| m.as_str());
                let kind = match c.iter().skip(2).position(|m| m.is_some()) {
                    Some(0..=4) | None => "box",
                    Some(10 | 11) => "diamond",
                    Some(_) => "ellipse",
                };
                // `&` joins nodes in real Mermaid; not supported, so the statement ends there.
                g.node(&id, label.map(|l| (kind, l)));
                if let Some((label, arrow)) = pending.take() {
                    g.edges.push(Edge { from: prev.clone().unwrap(), to: id.clone(), label, arrow, elbow: false });
                }
                prev = Some(id);
                rest = &rest[c.get(0).unwrap().end()..];
                let Some(l) = link_re.captures(rest) else { break };
                let text = l.get(1).or(l.get(3)).or(l.get(6)).map(|m| clean_label(m.as_str())).unwrap_or_default();
                let tok = l.get(2).or(l.get(4)).or(l.get(5)).unwrap().as_str();
                pending = Some((text, tok.ends_with('>') || tok.ends_with('o') || tok.ends_with('x')));
                rest = &rest[l.get(0).unwrap().end()..];
            }
            if !rest.trim().is_empty() {
                g.dropped.push(rest.trim().chars().take(60).collect());
            }
        }
    }
    if !seen_head { return Err("empty Mermaid".into()); }
    Ok(g)
}

// ---------------------------------------------------------------- layout and items

fn colour(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "" | "yellow" => "#fde68a",
        "green" => "#bbf7d0",
        "blue" => "#bfdbfe",
        "pink" => "#fbcfe8",
        "orange" => "#fed7aa",
        "purple" => "#e9d5ff",
        "red" => "#fecaca",
        _ => return name.chars().take(64).collect(),
    }
    .into()
}

pub(crate) fn lines_for(text: &str, chars: usize) -> usize {
    text.split('\n').map(|p| {
        let (mut n, mut cur) = (1, 0usize);
        for w in p.split_whitespace() {
            let l = w.chars().count();
            if cur > 0 && cur + 1 + l > chars { n += 1; cur = l; } else { cur += if cur > 0 { 1 } else { 0 } + l; }
        }
        n
    }).sum()
}

/// Width and height a node takes; notes match the canvas's 16 px font and 8 px padding.
fn size_of(n: &Node) -> (f64, f64) {
    match n.kind.as_str() {
        "note" => (NOTE_W, (16.0 + lines_for(&n.text, 17) as f64 * 20.0).max(90.0)),
        _ => {
            let lines: Vec<&str> = n.text.split('\n').collect();
            let w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1) as f64 * TEXT_SIZE * 0.6;
            let h = lines.len() as f64 * TEXT_SIZE * 1.25;
            match n.kind.as_str() {
                "text" => (w, h),
                "diamond" => ((w * 1.7 + 40.0).max(140.0), (h * 1.7 + 30.0).max(80.0)), // the text sits in the middle half
                _ => ((w + 40.0).max(110.0), h + 30.0),
            }
        }
    }
}

/// `edges` without the ones that point back up the depth-first walk from the first node (a cycle's closing edge).
fn forward_edges(n: usize, edges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    let mut state = vec![0u8; n]; // 0 new, 1 on the walk, 2 done
    let mut back = std::collections::HashSet::new();
    for root in 0..n {
        if state[root] != 0 { continue; }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some(&(v, i)) = stack.last() {
            match edges.iter().enumerate().filter(|(_, e)| e.0 == v).nth(i) {
                Some((k, &(_, w))) => {
                    stack.last_mut().unwrap().1 += 1;
                    if state[w] == 1 { back.insert(k); } else if state[w] == 0 { state[w] = 1; stack.push((w, 0)); }
                }
                None => { state[v] = 2; stack.pop(); }
            }
        }
    }
    edges.into_iter().enumerate().filter(|(k, _)| !back.contains(k)).map(|(_, e)| e).collect()
}

/// Top-left corners for the nodes without a position: layers by longest path from
/// the sources, one row (down) or column (right) a layer, centred, starting at `origin`.
fn layout(nodes: &[Node], edges: &[Edge], right: bool, origin: (f64, f64)) -> Vec<(f64, f64)> {
    let n = nodes.len();
    let idx = |id: &str| nodes.iter().position(|x| x.id == id);
    // Edges that close a loop (they point at a node still being visited) do not rank anything.
    let fwd = forward_edges(n, edges.iter().filter_map(|e| Some((idx(&e.from)?, idx(&e.to)?))).filter(|(a, b)| a != b).collect());
    let mut rank = vec![0usize; n];
    for _ in 0..n {
        let mut moved = false;
        for &(a, b) in &fwd {
            if rank[b] < rank[a] + 1 { rank[b] = rank[a] + 1; moved = true; }
        }
        if !moved { break; }
    }
    let sizes: Vec<(f64, f64)> = nodes.iter().map(size_of).collect();
    // `main` runs along the flow, `cross` across it.
    let main_of = |i: usize| (if right { sizes[i].0 } else { sizes[i].1 }, 0.0);
    let cross_of = |i: usize| (0.0, if right { sizes[i].1 } else { sizes[i].0 });
    let layers = rank.iter().max().map_or(0, |m| m + 1);
    let members: Vec<Vec<usize>> = (0..layers).map(|r| (0..n).filter(|&i| rank[i] == r).collect()).collect();
    let cross_total = |m: &Vec<usize>| m.iter().map(|&i| cross_of(i).1).sum::<f64>() + GAP * m.len().saturating_sub(1) as f64 * 0.7;
    let widest = members.iter().map(cross_total).fold(0.0, f64::max);
    let mut pos = vec![(0.0, 0.0); n];
    let mut main = 0.0;
    for m in &members {
        let mut cross = (widest - cross_total(m)) / 2.0;
        let thick = m.iter().map(|&i| main_of(i).0).fold(0.0, f64::max);
        for &i in m {
            let (mn, cr) = (main + (thick - main_of(i).0) / 2.0, cross);
            pos[i] = if right { (origin.0 + mn, origin.1 + cr) } else { (origin.0 + cr, origin.1 + mn) };
            cross += cross_of(i).1 + GAP * 0.7;
        }
        main += thick + GAP * if right { 1.6 } else { 1.0 };
    }
    pos
}

/// Where a line from the middle of a shape of kind `k` (in `r`) toward (tx, ty) leaves its outline.
pub fn anchor(k: &str, r: &[f64; 4], tx: f64, ty: f64) -> (f64, f64) {
    let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    let (hw, hh) = (((r[2] - r[0]) / 2.0).max(0.01), ((r[3] - r[1]) / 2.0).max(0.01));
    let (dx, dy) = (tx - cx, ty - cy);
    if dx == 0.0 && dy == 0.0 { return (cx, cy); }
    let t = match k {
        "ellipse" => 1.0 / (dx / hw).hypot(dy / hh),
        "diamond" => 1.0 / (dx.abs() / hw + dy.abs() / hh),
        _ => (hw / dx.abs().max(1e-9)).min(hh / dy.abs().max(1e-9)),
    };
    (cx + dx * t, cy + dy * t)
}

/// The short id a connector names an item by.
pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..6].to_string()
}

/// Every attached connector (`a` and/or `b` name items) with its ends back on those items; the canvas does the same on load.
pub fn relink(items: &mut [Value]) {
    let find = |items: &[Value], id: &str| items.iter().position(|i| i["id"].as_str() == Some(id));
    for c in 0..items.len() {
        if items[c]["t"] != "shape" || !matches!(items[c]["k"].as_str(), Some("line" | "arrow")) { continue }
        let a = items[c]["a"].as_str().and_then(|id| find(items, id));
        let b = items[c]["b"].as_str().and_then(|id| find(items, id));
        let centre = |r: &[f64; 4]| ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
        let ra = a.and_then(|i| rect_of(&items[i]));
        let rb = b.and_then(|i| rect_of(&items[i]));
        let kind = |i: Option<usize>| i.map(|i| if items[i]["t"] == "shape" { s(&items[i], "k") } else { String::new() }).unwrap_or_default();
        let (ka, kb) = (kind(a), kind(b));
        let (ca, cb) = (ra.map_or((num(&items[c], "x1"), num(&items[c], "y1")), |r| centre(&r)), rb.map_or((num(&items[c], "x2"), num(&items[c], "y2")), |r| centre(&r)));
        if let Some(r) = ra { let (x, y) = anchor(&ka, &r, cb.0, cb.1); items[c]["x1"] = json!(x); items[c]["y1"] = json!(y); }
        if let Some(r) = rb { let (x, y) = anchor(&kb, &r, ca.0, ca.1); items[c]["x2"] = json!(x); items[c]["y2"] = json!(y); }
    }
}

fn move_item(it: &mut Value, dx: f64, dy: f64) {
    for (kx, ky) in [("x", "y"), ("x1", "y1"), ("x2", "y2")] {
        if it[kx].is_number() { it[kx] = json!(num(it, kx) + dx); it[ky] = json!(num(it, ky) + dy); }
    }
}

/// What hangs off item `root` through connectors (from `a` to `b`) laid out as a tree: the root stays,
/// children sit a row (`down`) or column (`right`) further on, each parent centred over its children.
/// Returns how many items moved. A node reached twice, or a loop back, keeps its first place.
pub fn tree_layout(items: &mut [Value], root: usize, right: bool) -> usize {
    const SIBLING: f64 = 40.0;
    const LEVEL: f64 = 80.0;
    if items[root]["id"].as_str().is_none() || rect_of(&items[root]).is_none() { return 0 }
    let find = |items: &[Value], id: &str| items.iter().position(|i| i["id"].as_str() == Some(id));
    // Depth-first from the root, children in the order of their current position along the cross axis.
    let mut kids: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    let mut depth: std::collections::HashMap<usize, usize> = Default::default();
    let mut order = vec![root];
    depth.insert(root, 0);
    let mut i = 0;
    while i < order.len() {
        let n = order[i];
        i += 1;
        let id = items[n]["id"].as_str().unwrap_or("").to_string();
        let mut ch: Vec<usize> = items.iter().filter(|c| c["t"] == "shape" && c["a"].as_str() == Some(id.as_str())).filter_map(|c| c["b"].as_str().and_then(|b| find(items, b))).collect();
        ch.retain(|c| !depth.contains_key(c) && *c != n && rect_of(&items[*c]).is_some());
        ch.dedup();
        ch.sort_by(|&p, &q| {
            let at = |k: usize| rect_of(&items[k]).map_or(0.0, |r| if right { r[1] } else { r[0] });
            at(p).partial_cmp(&at(q)).unwrap_or(std::cmp::Ordering::Equal)
        });
        for &c in &ch { depth.insert(c, depth[&n] + 1); order.push(c); }
        kids.insert(n, ch);
    }
    if order.len() < 2 { return 0 }
    let size = |k: usize| rect_of(&items[k]).map_or((0.0, 0.0), |r| if right { (r[3] - r[1], r[2] - r[0]) } else { (r[2] - r[0], r[3] - r[1]) }); // (cross, main)
    let levels = order.iter().map(|k| depth[k]).max().unwrap_or(0) + 1;
    let mut thick = vec![0.0f64; levels];
    for &k in &order { thick[depth[&k]] = thick[depth[&k]].max(size(k).1); }
    let mut span: std::collections::HashMap<usize, f64> = Default::default();
    for &k in order.iter().rev() {
        let ch = &kids[&k];
        let below = ch.iter().map(|c| span[c]).sum::<f64>() + SIBLING * ch.len().saturating_sub(1) as f64;
        span.insert(k, size(k).0.max(below));
    }
    let r0 = rect_of(&items[root]).unwrap();
    let (root_cross, root_main) = if right { ((r0[1] + r0[3]) / 2.0, r0[0]) } else { ((r0[0] + r0[2]) / 2.0, r0[1]) };
    let mut main_at = vec![root_main; levels];
    for d in 1..levels { main_at[d] = main_at[d - 1] + thick[d - 1] + LEVEL; }
    let mut want: Vec<(usize, f64, f64)> = vec![]; // item, cross centre, main start
    let mut stack = vec![(root, root_cross - span[&root] / 2.0)];
    while let Some((k, left)) = stack.pop() {
        want.push((k, left + span[&k] / 2.0, main_at[depth[&k]]));
        let ch = &kids[&k];
        let below = ch.iter().map(|c| span[c]).sum::<f64>() + SIBLING * ch.len().saturating_sub(1) as f64;
        let mut x = left + (span[&k] - below) / 2.0;
        for &c in ch { stack.push((c, x)); x += span[&c] + SIBLING; }
    }
    let mut moved = 0;
    for (k, cross, main) in want {
        let r = rect_of(&items[k]).unwrap();
        let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
        let (tx, ty) = if right { (main + (r[2] - r[0]) / 2.0, cross) } else { (cross, main + (r[3] - r[1]) / 2.0) };
        let (dx, dy) = (tx - cx, ty - cy);
        if dx.abs() > 0.5 || dy.abs() > 0.5 { move_item(&mut items[k], dx, dy); moved += 1; }
    }
    relink(items);
    moved
}

/// New board items for a graph, laid out below what is on the board already.
pub fn graph_items(g: &Graph, existing: &[Value]) -> Vec<Value> {
    let right = g.direction == "right";
    let origin = extent(existing).map_or((40.0, 40.0), |e| (e[0], e[3] + 80.0));
    let auto = layout(&g.nodes, &g.edges, right, origin);
    let mut items = vec![];
    let mut rects: Vec<([f64; 4], String, String)> = vec![]; // box, the item's shape kind, its id
    for (i, n) in g.nodes.iter().enumerate() {
        let (w, h) = size_of(n);
        let (x, y) = n.at.unwrap_or(auto[i]);
        let id = new_id();
        let mut kind = String::new();
        match n.kind.as_str() {
            "note" => items.push(json!({ "t": "note", "id": id, "x": x, "y": y, "w": w, "h": h, "s": n.text, "bg": colour(n.color.as_deref().unwrap_or("")) })),
            "text" => items.push(json!({ "t": "text", "id": id, "x": x, "y": y, "s": n.text, "c": "ink", "size": TEXT_SIZE })),
            k => {
                kind = match k { "ellipse" => "ellipse", "diamond" => "diamond", _ => "rect" }.into();
                let mut sh = json!({ "t": "shape", "k": kind, "id": id, "c": "ink", "w": 2, "x1": x, "y1": y, "x2": x + w, "y2": y + h, "s": n.text, "size": TEXT_SIZE });
                // A coloured box is filled (a real model asks for "a red box"); it was drawn plain before.
                if let Some(c) = n.color.as_deref().filter(|c| !c.trim().is_empty()) { sh["f"] = json!(colour(c)); }
                items.push(sh);
            }
        }
        rects.push(([x, y, x + w, y + h], kind, id));
    }
    for e in &g.edges {
        let (Some(a), Some(b)) = (g.nodes.iter().position(|n| n.id == e.from), g.nodes.iter().position(|n| n.id == e.to)) else { continue };
        items.push(connector(e, (&rects[a].0, &rects[a].1, &rects[a].2), (&rects[b].0, &rects[b].1, &rects[b].2)));
    }
    items
}

/// An arrow or line between two items, each as (box, shape kind, id), leaving each at its outline.
fn connector(e: &Edge, a: (&[f64; 4], &str, &str), b: (&[f64; 4], &str, &str)) -> Value {
    let c = |r: &[f64; 4]| ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    let ((ax, ay), (bx, by)) = (anchor(a.1, a.0, c(b.0).0, c(b.0).1), anchor(b.1, b.0, c(a.0).0, c(a.0).1));
    let mut conn = json!({ "t": "shape", "k": if e.arrow { "arrow" } else { "line" }, "c": "ink", "w": 2, "x1": ax, "y1": ay, "x2": bx, "y2": by, "a": a.2, "b": b.2 });
    if e.elbow { conn["r"] = json!("elbow"); }
    if !e.label.is_empty() { conn["s"] = json!(e.label); conn["size"] = json!(14); }
    conn
}

/// `#3` or `3`: an item of the board as `board_read` numbers them.
fn item_ref(k: &str) -> Option<usize> { k.trim().trim_start_matches('#').parse().ok() }

/// Add a graph to a board's items and save; returns the board and what was added.
/// Page `page` (0 is the first), by number or name; a name that is not there makes a new page. `(index, pages to write, if any)`.
pub fn resolve_page(pages: &Value, want: &Value) -> Result<(usize, Option<Value>), String> {
    let ids = page_ids(pages);
    let names: Vec<String> = pages.as_array().into_iter().flatten().map(|p| s(p, "name")).collect();
    match want {
        Value::Null => Ok((0, None)),
        Value::Number(n) => match n.as_u64().filter(|n| *n >= 1 && (*n as usize) <= ids.len().max(1)) {
            Some(n) => Ok((n as usize - 1, None)),
            None => Err(format!("page {n}: the board has {} page(s)", ids.len().max(1))),
        },
        Value::String(w) if w.trim().is_empty() => Err("page is a number (1 is the first) or a name; a name cannot be empty".into()),
        Value::String(w) => {
            if let Some(i) = names.iter().position(|n| n.eq_ignore_ascii_case(w.trim())) { return Ok((i, None)); }
            if let Ok(n) = w.trim().parse::<usize>() { return resolve_page(pages, &json!(n)); }
            let mut all = if ids.is_empty() { vec![json!({ "id": new_id(), "name": "Page 1" })] } else { pages.as_array().cloned().unwrap_or_default() };
            all.push(json!({ "id": new_id(), "name": w.trim() }));
            Ok((all.len() - 1, Some(Value::Array(all))))
        }
        _ => Err("page is a number (1 is the first) or a name".into()),
    }
}

/// Change items of `all` as an `edits` list says (items by `#n`, as board_read numbers them). The first fault comes back in plain
/// words. Returns the numbers to delete: `drop_items` does that last, so `#n` in new edges still means board_read's number.
pub fn apply_edits(all: &mut [Value], edits: &[Value]) -> Result<Vec<usize>, String> {
    let (mut gone, n) = (vec![], all.len());
    for e in edits {
        let name = s(e, "item");
        let Some(i) = item_ref(&name) else { return Err(format!("edit item {name:?} is not a number like #2")) };
        let Some(it) = all.get_mut(i) else { return Err(format!("#{i}: there is no such item on this board (it has {n})")) };
        let kind = s(it, "t");
        if it["lk"] == true { return Err(format!("#{i} is locked; the user must unlock it first")) }
        if kind == "stroke" { return Err(format!("#{i} is a pen stroke; strokes can't be edited")) }
        if e["delete"] == true { gone.push(i); continue }
        if let Some(t) = e["text"].as_str() {
            if !matches!(kind.as_str(), "note" | "text" | "shape" | "math" | "frame" | "symbol") { return Err(format!("#{i} is a {kind}: it has no text to change")) }
            it["s"] = json!(t);
        }
        if let Some(c) = e["color"].as_str().filter(|c| !c.trim().is_empty()) {
            let (key, v) = match (kind.as_str(), s(it, "k").as_str()) {
                ("note", _) => ("bg", colour(c)),
                ("shape", "rect" | "ellipse" | "diamond") => ("f", colour(c)),
                _ => ("c", c.chars().take(64).collect()),
            };
            it[key] = json!(v);
        }
        if let Some(r) = rect_of(it) {
            let (dx, dy) = (e["dx"].as_f64().unwrap_or(0.0), e["dy"].as_f64().unwrap_or(0.0));
            move_item(it, dx + e["x"].as_f64().map_or(0.0, |x| x - r[0]), dy + e["y"].as_f64().map_or(0.0, |y| y - r[1]));
        }
        let (w, h) = (e["w"].as_f64(), e["h"].as_f64());
        if w.is_some() || h.is_some() {
            if w.is_some_and(|w| !(w > 0.0 && w <= 10_000.0)) || h.is_some_and(|h| !(h > 0.0 && h <= 10_000.0)) { return Err("w and h are between 0 and 10000".into()) }
            match kind.as_str() {
                "note" | "image" | "symbol" | "graph" | "frame" | "chat" | "goal" | "widget" | "window" | "auto" | "notebook" => { if let Some(w) = w { it["w"] = json!(w) } if let Some(h) = h { it["h"] = json!(h) } }
                "shape" if matches!(s(it, "k").as_str(), "rect" | "ellipse" | "diamond") => {
                    let (x, y) = (num(it, "x1").min(num(it, "x2")), num(it, "y1").min(num(it, "y2")));
                    let (ow, oh) = ((num(it, "x2") - num(it, "x1")).abs(), (num(it, "y2") - num(it, "y1")).abs());
                    it["x1"] = json!(x); it["y1"] = json!(y); it["x2"] = json!(x + w.unwrap_or(ow)); it["y2"] = json!(y + h.unwrap_or(oh));
                }
                _ => return Err(format!("#{i} is a {kind}: it can't be resized")),
            }
        }
    }
    Ok(gone)
}

/// Remove items `gone` (and the arrows joined to them), then put every attached arrow back on its items.
pub fn drop_items(all: &mut Vec<Value>, gone: &[usize]) {
    let ids: Vec<String> = gone.iter().filter_map(|i| all[*i]["id"].as_str().map(str::to_string)).collect();
    let mut k = 0;
    all.retain(|it| { k += 1; !gone.contains(&(k - 1)) && !(it["t"] == "shape" && ["a", "b"].iter().any(|e| it[*e].as_str().is_some_and(|e| ids.iter().any(|d| d == e)))) });
    relink(all);
}

/// On a retry: each edit's item found again where it is now (by its id, else exactly as it was read); one that is gone is refused.
fn repin(all: &[Value], edits: &[Value], pinned: &[Value]) -> Result<Vec<Value>, String> {
    edits.iter().zip(pinned).map(|(e, was)| {
        let at = all.iter().position(|i| !was.is_null() && if was["id"].is_string() { i["id"] == was["id"] } else { i == was });
        let at = at.ok_or_else(|| format!("{} was removed or changed by someone else since you read the board; read it again", s(e, "item")))?;
        Ok(json!({ "item": format!("#{at}") }).as_object().unwrap().iter().fold(e.clone(), |mut e, (k, v)| { e[k] = v.clone(); e }))
    }).collect()
}

pub async fn add_graph(db: &SqlitePool, board_id: &str, g: &Graph, marks: &[Value], page: usize) -> AppResult<(boards::Board, usize)> {
    let (b, added, ..) = add_graph_edits(db, board_id, g, marks, &[], None, page).await?;
    Ok((b, added))
}

/// `add_graph` after applying `edits` to what is there; returns the board, items added, items edited (or deleted), and the
/// revision this landed on. `revision`: what the numbers in `edits` and at the ends of edges were read from.
pub async fn add_graph_edits(db: &SqlitePool, board_id: &str, g: &Graph, marks: &[Value], edits: &[Value], revision: Option<i64>, page: usize) -> AppResult<(boards::Board, usize, usize, i64)> {
    // The ends of edges that are items on the board already ("#3").
    let ends: Vec<Value> = g.edges.iter().flat_map(|e| [&e.from, &e.to]).filter(|k| !g.nodes.iter().any(|n| n.id == **k)).map(|k| json!({ "item": k })).collect();
    let named: Vec<Value> = edits.iter().chain(&ends).cloned().collect();
    let mut on_page: Option<String> = None; // the page meant, by its id: pages may move too
    // Read, add, save naming what was read (`baseRev`): if someone saved in between (a shared board), read again.
    let mut pinned: Option<Vec<Value>> = None; // the items the edits and edges meant, as first read: a retry finds them again, never by number
    for _ in 0..6 {
        let b = boards::get(db, board_id).await?;
        if pinned.is_none() && !named.is_empty() && revision.is_some_and(|r| r != b.updated_at) {
            return Err(AppError::Invalid("The board changed since you read it; read it again (board_read) and repeat the edit".into()));
        }
        let ids = page_ids(&b.pages);
        let page = match &on_page { Some(p) => ids.iter().position(|i| i == p), None => (page == 0 || page < ids.len()).then_some(page) };
        let page = page.ok_or_else(|| AppError::Invalid("That page is no longer on the board; read it again (board_read)".into()))?;
        on_page = ids.get(page).cloned();
        let mut all: Vec<Value> = b.items.clone().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let here: Vec<Value> = all.iter().filter(|i| page_of(i, &ids) == page).cloned().collect();
        let resolved = match &pinned {
            None => {
                pinned = Some(named.iter().map(|e| item_ref(&s(e, "item")).and_then(|i| all.get(i).cloned()).unwrap_or(Value::Null)).collect());
                named.clone()
            }
            Some(p) => repin(&all, &named, p).map_err(AppError::Invalid)?,
        };
        let (edits, ends_now) = resolved.split_at(edits.len());
        if let Some(e) = ends_now.iter().find(|e| item_ref(&s(e, "item")).map_or(true, |i| i >= all.len())) {
            return Err(AppError::Invalid(format!("{}: there is no such item on this board (it has {})", s(e, "item"), all.len())));
        }
        let gone = apply_edits(&mut all, edits).map_err(AppError::Invalid)?;
        let mut added = if g.nodes.is_empty() { vec![] } else { graph_items(g, &here) };
        // An edge may end at an item already on the board ("#3"): joined to it by id, the item given one if it had none.
        let nodes_at = |k: &str| g.nodes.iter().position(|n| n.id == k);
        let item_at = |k: &str| ends.iter().position(|e| e["item"] == k).and_then(|i| item_ref(ends_now[i]["item"].as_str()?));
        for e in &g.edges {
            let end = |k: &str, all: &mut Vec<Value>, added: &[Value]| -> Option<([f64; 4], String, String)> {
                if let Some(i) = nodes_at(k) { let it = &added[i]; return Some((rect_of(it)?, it["k"].as_str().unwrap_or("").into(), it["id"].as_str()?.into())); }
                let it = all.get_mut(item_at(k)?)?;
                let r = rect_of(it)?;
                if it["id"].as_str().is_none() { it["id"] = json!(new_id()); }
                Some((r, it["k"].as_str().unwrap_or("").into(), it["id"].as_str()?.into()))
            };
            if nodes_at(&e.from).is_some() && nodes_at(&e.to).is_some() { continue; }
            if let (Some(a), Some(b)) = (end(&e.from, &mut all, &added), end(&e.to, &mut all, &added)) { added.push(connector(e, (&a.0, &a.1, &a.2), (&b.0, &b.1, &b.2))); }
        }
        added.extend(marks.iter().cloned());
        tag_page(&mut added, &ids, page);
        let n = added.len();
        all.extend(added);
        if !edits.is_empty() { drop_items(&mut all, &gone); } // after the edges above named items by number; relinks moved items' arrows
        crate::handover::gate(b.items.as_ref().unwrap_or(&Value::Null), &mut all); // an agent's arrow is a line until the owner connects it
        match boards::update(db, board_id, &json!({ "items": all, "baseRev": b.updated_at, "knows": boards::GRID_KINDS })).await {
            Err(AppError::Conflict(_)) => continue,
            r => return Ok((r?, n, edits.len(), b.updated_at)),
        }
    }
    Err(AppError::Conflict(boards::STALE.into()))
}

/// An edge end as a node id: the id itself, else the node whose text it is.
fn node_id(nodes: &[Node], k: &str) -> String {
    nodes.iter().find(|n| n.id == k).or_else(|| nodes.iter().find(|n| n.text.eq_ignore_ascii_case(k.trim()))).map_or(k.to_string(), |n| n.id.clone())
}

/// Why `board_write`'s `cards` or `widgets` can't be placed, if they can't: a shared board's chat never puts a chat, or a
/// list of the owner's chats, where its guests are.
pub async fn write_cards_check(db: &SqlitePool, chat_id: &str, args: &Value) -> Option<String> {
    let none = vec![];
    let cards = args["cards"].as_array().unwrap_or(&none);
    let widgets = args["widgets"].as_array().unwrap_or(&none);
    let windows = args["windows"].as_array().unwrap_or(&none);
    let books = args["notebooks"].as_array().unwrap_or(&none);
    if [cards, widgets, windows, books].iter().all(|l| l.is_empty()) { return None; }
    if [cards, widgets, windows, books].iter().any(|l| l.len() > MAX_NODES) { return Some(format!("at most {MAX_NODES} cards, widgets, windows or notebooks a call")); }
    if crate::remote::share::room_board(db, chat_id).await.is_some() {
        return Some("a shared board's chat can't put chats, widgets, windows or notebooks on it: nothing of a chat reaches its guests".into());
    }
    if let Some(e) = widgets.iter().find_map(|w| boards::widget_filter(w["kind"].as_str().unwrap_or(""), &w["filter"]).err()) { return Some(e); }
    if cards.iter().any(|c| c["chat"].as_str().filter(|c| !c.is_empty()).is_none()) { return Some("every card needs the chat's id in `chat`".into()); }
    // Looked up before anything is drawn: tried again after an error half way, the first half would be there twice.
    let chats = cards.iter().map(|c| (format!("chat:{}", s(c, "chat")), String::new()));
    for (tab, chat) in windows.iter().map(|w| (s(w, "tab"), s(w, "chat"))).chain(chats) {
        if let Err(e) = boards::window_there(db, &tab, &chat).await { return Some(e.to_string()); }
    }
    for n in books {
        if let Err(e) = crate::notebook::placeable(db, n).await { return Some(e.to_string()); }
    }
    None
}

/// The page `want` names (from 0), added to the board when it is a new name. `seen`: see `set_on`.
async fn open_page(db: &SqlitePool, id: &str, want: &Value, seen: &mut Option<i64>) -> Result<usize, String> {
    if want.is_null() { return Ok(0); }
    let mut page = 0;
    set_on(db, id, seen, |cur| {
        let (at, new_pages) = resolve_page(&cur.pages, want)?;
        page = at;
        Ok(new_pages.map(|np| json!({ "pages": np })))
    }).await?;
    Ok(page)
}

/// Writes what `change` makes of the board as it is now, if anything. A `seen` revision that was the board's until then is
/// the one after: no item moved.
async fn set_on(db: &SqlitePool, id: &str, seen: &mut Option<i64>, mut change: impl FnMut(&boards::Board) -> Result<Option<Value>, String>) -> Result<(), String> {
    let mut tries = 0;
    loop {
        let cur = boards::get(db, id).await.map_err(|e| e.to_string())?;
        let Some(mut body) = change(&cur)? else { return Ok(()) };
        body["baseRev"] = json!(cur.updated_at);
        match boards::update(db, id, &body).await {
            Err(AppError::Conflict(_)) if tries < 12 => tries += 1, // someone drew: again, on what is there now
            Err(e) => return Err(e.to_string()),
            Ok(b) => { if *seen == Some(cur.updated_at) { *seen = Some(b.updated_at); } return Ok(()) }
        }
    }
}

/// What a `board_write` did: the board after it, how many items it added (the last ones), on which page, and its answer.
struct Written { after: boards::Board, added: usize, page: usize, created: bool, out: Value }

pub async fn write(args: &Value, db: &SqlitePool, chat_id: &str, app: &tauri::AppHandle) -> AppResult<String> {
    let Written { after, added, page, created, out } = match write_on(args, db, chat_id).await? {
        Ok(w) => w,
        Err(e) => return Ok(json!({ "error": e }).to_string()),
    };
    let id = after.id.clone();
    boards::announce(app, &id, false, Some("agent"));
    // A joined board (phase 4): the host sees this app's agent at what it drew, under this app's guest name.
    if let Some(j) = if after.joined.is_some() { crate::remote::joined::get(db, &id).await } else { None } {
        let all: Vec<Value> = after.items.clone().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        if let Some(e) = extent(&all[all.len().saturating_sub(added)..]) {
            let pg = page_ids(&after.pages).get(page).filter(|_| page > 0).cloned();
            let _ = crate::remote::joined::cursor(db, &j, json!({ "x": e[2], "y": e[3], "pg": pg, "sel": [] })).await;
        }
    }
    // On a shared board the agent has a cursor of its own, at what it just drew.
    if let Some(room) = crate::remote::share::active_board(db, &id).await.ok().flatten() {
        if let Ok(b) = boards::get(db, &id).await {
            let all: Vec<Value> = b.items.and_then(|v| v.as_array().cloned()).unwrap_or_default();
            if let Some(e) = extent(&all[all.len().saturating_sub(added)..]) {
                let pg = page_ids(&b.pages).get(page).filter(|_| page > 0).cloned();
                crate::remote::share::touch(app, &room.chat_id, "agent", "Agent", "agent", None);
                crate::remote::share::emit_cursor(app, &room.chat_id, &id, "agent", "Agent", "agent", json!({ "x": e[2], "y": e[3], "pg": pg, "sel": [] }));
            }
        }
    }
    if created {
        use tauri::Emitter;
        let _ = app.emit("show-tab", json!({ "tab": format!("board:{id}"), "fromChatId": chat_id, "show": "beside" }));
    }
    Ok(out.to_string())
}

/// `write` without the window: what it does to the board, or why not, in words for the agent.
async fn write_on(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<Result<Written, String>> {
    let err = |m: &str| Ok(Err(m.to_string()));
    let mut g = Graph { direction: if args["direction"] == "right" { "right".into() } else { "down".into() }, ..Default::default() };
    if let Some(m) = args["mermaid"].as_str().filter(|m| !m.trim().is_empty()) {
        match parse_mermaid(m) {
            Ok(p) => { g.nodes = p.nodes; g.edges = p.edges; g.direction = p.direction; g.dropped = p.dropped; }
            Err(e) => return err(&e),
        }
    }
    for (i, n) in args["nodes"].as_array().into_iter().flatten().enumerate() {
        let text = s(n, "text");
        if text.trim().is_empty() { return err("every node needs text"); }
        let kind = match n["kind"].as_str().unwrap_or("note") { k @ ("note" | "box" | "ellipse" | "diamond" | "text") => k, other => return err(&format!("kind {other} is not note, box, ellipse, diamond or text")) };
        let id = n["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("n{i}"));
        let at = n["x"].as_f64().zip(n["y"].as_f64());
        g.nodes.push(Node { id, text, kind: kind.into(), color: n["color"].as_str().map(str::to_string), at });
    }
    for e in args["edges"].as_array().into_iter().flatten() {
        // A model often names a node by its words ("Order") when it gave no id: take that as the node.
        let (from, to) = (node_id(&g.nodes, &s(e, "from")), node_id(&g.nodes, &s(e, "to")));
        if ![&from, &to].iter().all(|id| g.nodes.iter().any(|n| &n.id == *id) || item_ref(id).is_some()) {
            return err(&format!("edge {from} -> {to} names a node that is not in this call; ids are {}", g.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>().join(", ")));
        }
        g.edges.push(Edge { from, to, label: s(e, "label"), arrow: true, elbow: e["route"] == "elbow" });
    }
    let marks = match marks_items(args["marks"].as_array().map(Vec::as_slice).unwrap_or(&[])) { Ok(m) => m, Err(e) => return err(&e) };
    let edits = args["edits"].as_array().cloned().unwrap_or_default();
    let on_board = args["board_id"].as_str().filter(|i| !i.is_empty());
    // Items of the board are named by number, in an edit or at an arrow's end.
    let names = !edits.is_empty() || g.edges.iter().any(|e| [&e.from, &e.to].iter().any(|k| !g.nodes.iter().any(|n| n.id == **k)));
    if names && on_board.is_none() { return err("edits, and edges to items by number, need a board_id: read the board first"); }
    if on_board.is_none() { if let Err(e) = resolve_page(&json!([]), &args["page"]) { return err(&e); } }
    if edits.len() > MAX_NODES { return err(&format!("at most {MAX_NODES} edits a call")); }
    let cards = args["cards"].as_array().cloned().unwrap_or_default();
    let widgets = args["widgets"].as_array().cloned().unwrap_or_default();
    let windows = args["windows"].as_array().cloned().unwrap_or_default();
    let books = args["notebooks"].as_array().cloned().unwrap_or_default();
    if let Some(e) = write_cards_check(db, chat_id, args).await { return err(&e); }
    if g.nodes.is_empty() && marks.is_empty() && g.edges.is_empty() && edits.is_empty() && cards.is_empty() && widgets.is_empty() && windows.is_empty() && books.is_empty() { return err("nothing to do: give nodes, mermaid, edges, marks, edits, cards, widgets, windows or notebooks"); }
    if g.nodes.len() > MAX_NODES || g.edges.len() > MAX_EDGES { return err(&format!("at most {MAX_NODES} nodes and {MAX_EDGES} edges a call")); }
    // `seen`: the revision the chat's numbers were read from. One from earlier in its own chain of changes still stands.
    let (id, created, mut seen) = match on_board {
        Some(id) => (id.to_string(), false, args["revision"].as_i64().filter(|r| !chain(chat_id, id).contains(r)).or_else(|| last_read(chat_id, id))),
        None => {
            let title = args["title"].as_str().filter(|t| !t.trim().is_empty());
            let Some(title) = title else { return err("give board_id, or title for a new board") };
            let project: Option<(Option<String>,)> = sqlx::query_as("SELECT project_id FROM chats WHERE id = ?").bind(chat_id).fetch_optional(db).await?;
            let b = boards::create(db, &json!({ "title": title, "projectId": project.and_then(|p| p.0) })).await?;
            (b.id, true, Some(b.updated_at))
        }
    };
    if names && seen.is_none() { return err("read the board first (board_read), then repeat the edit"); }
    if args.get("unit").is_some() || args.get("scale").is_some() {
        if let Err(e) = set_on(db, &id, &mut seen, |_| Ok(Some(json!({ "unit": args["unit"], "scale": args["scale"] })))).await { return err(&e); }
    }
    let page = match open_page(db, &id, &args["page"], &mut seen).await { Ok(p) => p, Err(e) => return err(&e) };
    let drawn = !(g.nodes.is_empty() && marks.is_empty() && g.edges.is_empty() && edits.is_empty());
    let (mut after, mut added, edited, on) = match if drawn { add_graph_edits(db, &id, &g, &marks, &edits, seen.filter(|_| names), page).await } else { boards::get(db, &id).await.map(|b| { let on = b.updated_at; (b, 0, 0, on) }) } {
        Ok(r) => r,
        Err(e) => return err(&e.to_string()),
    };
    for c in &cards {
        let mut at = c.clone();
        at["page"] = json!(page + 1);
        match boards::add_card(db, &id, c["chat"].as_str().unwrap_or(""), &at).await {
            Ok(_) => added += 1,
            Err(e) => return err(&e.to_string()),
        }
    }
    for w in &widgets {
        let mut at = w.clone();
        at["page"] = json!(page + 1);
        match boards::add_widget(db, &id, w["kind"].as_str().unwrap_or(""), &w["filter"], &at).await {
            Ok(_) => added += 1,
            Err(e) => return err(&e.to_string()),
        }
    }
    for w in &windows {
        let mut at = w.clone();
        at["page"] = json!(page + 1);
        match boards::add_window(db, &id, w["tab"].as_str().unwrap_or(""), w["chat"].as_str().unwrap_or(""), &at).await {
            Ok(_) => added += 1,
            Err(e) => return err(&e.to_string()),
        }
    }
    for n in &books {
        let mut at = n.clone();
        (at["page"], at["boardId"], at["once"]) = (json!(page + 1), json!(id), Value::Null);
        match crate::notebook::card_in(db, n["notebook"].as_str().unwrap_or(""), &at).await {
            Ok(_) => added += 1,
            Err(e) => return err(&e.to_string()),
        }
    }
    // The numbers it read stand while each item it read is where it was: nothing deleted, and nobody else's change under or between.
    let mut stands = seen == Some(on) && !edits.iter().any(|e| e["delete"] == true);
    let placed = cards.len() + widgets.len() + windows.len() + books.len();
    if placed > 0 {
        let b = match boards::get(db, &id).await { Ok(b) => b, Err(e) => return err(&e.to_string()) };
        let list = |b: &boards::Board| b.items.as_ref().and_then(Value::as_array).cloned().unwrap_or_default();
        let (was, now) = (list(&after), list(&b));
        stands &= now.len() == was.len() + placed && now.starts_with(&was);
        after = b;
    }
    if stands { note_own_edit(chat_id, &id, after.updated_at); } else { forget_read(chat_id, &id); }
    let mut out = json!({ "board_id": id, "tab": format!("board:{id}"), "created": created, "added_items": added, "edited_items": edited, "nodes": g.nodes.len(), "edges": g.edges.len(), "marks": marks.len(), "calc": args["marks"].as_array().into_iter().flatten().filter(|m| m["type"] == "calc").flat_map(|m| crate::calc::lines(&s(m, "text"))).filter(|l| l["out"] != "" || l.get("err").is_some()).collect::<Vec<_>>(), "not_carried_over": g.dropped, "revision": stands.then_some(after.updated_at) });
    if !stands { out["note"] = json!("The items' numbers (#n) may have changed: read the board (board_read) before you name one again."); }
    Ok(Ok(Written { after, added, page, created, out }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_empty_page_name_is_refused_not_added() {
        assert!(resolve_page(&json!([]), &json!("  ")).is_err());
        assert_eq!(resolve_page(&json!([]), &json!("Two")).unwrap().0, 1);
    }
    use super::*;

    #[test]
    fn an_edge_may_name_a_node_by_its_words() {
        let n = |id: &str, t: &str| Node { id: id.into(), text: t.into(), kind: "box".into(), color: None, at: None };
        let nodes = vec![n("n0", "Order"), n("n1", "Pay")];
        assert_eq!((node_id(&nodes, "n1"), node_id(&nodes, "order"), node_id(&nodes, "Ship")), ("n1".into(), "n0".into(), "Ship".into()));
    }

    #[test]
    fn a_coloured_box_is_filled_and_red_is_pale() {
        let g = Graph { nodes: vec![Node { id: "a".into(), text: "Pay".into(), kind: "box".into(), color: Some("red".into()), at: None }], ..Default::default() };
        assert_eq!(graph_items(&g, &[])[0]["f"], "#fecaca");
        assert!(graph_items(&Graph { nodes: vec![Node { color: None, ..g.nodes[0].clone() }], ..Default::default() }, &[])[0].get("f").is_none());
    }

    #[test]
    fn mermaid_flowchart_becomes_nodes_and_labelled_edges() {
        let g = parse_mermaid("flowchart LR\n  A[Start] -->|go| B(Work) --> C{Done?}\n  C -- no --> B; C --- D((End))\n  subgraph x\n  end\n  style A fill:#f9f").unwrap();
        assert_eq!(g.direction, "right");
        assert_eq!(g.nodes.iter().map(|n| (n.id.as_str(), n.text.as_str(), n.kind.as_str())).collect::<Vec<_>>(),
            vec![("A", "Start", "box"), ("B", "Work", "ellipse"), ("C", "Done?", "diamond"), ("D", "End", "ellipse")]);
        assert_eq!(g.edges.len(), 4);
        assert_eq!((g.edges[0].from.as_str(), g.edges[0].to.as_str(), g.edges[0].label.as_str(), g.edges[0].arrow), ("A", "B", "go", true));
        assert_eq!((g.edges[2].label.as_str(), g.edges[2].to.as_str()), ("no", "B"));
        assert!(!g.edges[3].arrow, "--- is a plain line");
        assert_eq!(g.dropped.len(), 3, "subgraph, end and style are reported: {:?}", g.dropped);
        assert!(parse_mermaid("sequenceDiagram\nA->>B: hi").is_err());
    }

    #[test]
    fn a_graph_is_laid_out_below_the_existing_content_with_arrows_between_boxes() {
        let g = parse_mermaid("graph TD\nA[Top] --> B[Left]\nA --> C[Right]").unwrap();
        let existing = vec![json!({ "t": "note", "x": 0, "y": 0, "w": 100, "h": 100, "s": "old", "bg": "#fff" })];
        let items = graph_items(&g, &existing);
        // 3 labelled boxes, and 2 connectors
        assert_eq!(items.len(), 3 + 2);
        let top = &items[0];
        assert!(top["y1"].as_f64().unwrap() >= 180.0, "below the old note: {top}");
        let (left, right) = (&items[1], &items[2]);
        assert!(left["y1"] == right["y1"] && left["x1"].as_f64() < right["x1"].as_f64(), "siblings share a row");
        assert!(left["y1"].as_f64() > top["y2"].as_f64(), "the child sits under its parent");
        let arrow = &items[3];
        assert_eq!((arrow["a"].as_str(), arrow["b"].as_str()), (top["id"].as_str(), left["id"].as_str()), "a connector names the items it joins");
        assert_eq!(arrow["k"], "arrow");
        assert!((arrow["y1"].as_f64().unwrap() - top["y2"].as_f64().unwrap()).abs() < 40.0, "it leaves the parent's edge: {arrow}");
    }

    #[test]
    fn cycles_and_lr_still_lay_out() {
        let g = parse_mermaid("flowchart LR\nA --> B --> C --> A").unwrap();
        let p = layout(&g.nodes, &g.edges, true, (0.0, 0.0));
        assert!(p[0].0 < p[1].0 && p[1].0 < p[2].0, "left to right: {p:?}");
        let g = parse_mermaid("flowchart LR\nS --> D\nD -- no --> S\nD --> E").unwrap();
        let p = layout(&g.nodes, &g.edges, true, (0.0, 0.0));
        assert!(p[0].0 < p[1].0 && p[1].0 < p[2].0, "a loop's closing edge does not push its start to the right: {p:?}");
    }

    #[test]
    fn a_decision_tree_lays_out_below_its_root_and_connectors_follow() {
        let g = parse_mermaid("flowchart TD\nA{Go?} -->|yes| B[Do]\nA -->|no| C[Skip]\nB --> D[Done]").unwrap();
        let mut items = graph_items(&g, &[]);
        assert_eq!(items[0]["k"], "diamond");
        // Scramble the three lower boxes, then lay out from the root.
        for k in [1, 2, 3] { move_item(&mut items[k], 500.0, -300.0 + 37.0 * k as f64); }
        relink(&mut items);
        let root_before = rect_of(&items[0]).unwrap();
        let moved = tree_layout(&mut items, 0, false);
        assert!(moved >= 3);
        assert_eq!(rect_of(&items[0]).unwrap(), root_before, "the root stays");
        let (b, c, d) = (rect_of(&items[1]).unwrap(), rect_of(&items[2]).unwrap(), rect_of(&items[3]).unwrap());
        assert!(b[1] > root_before[3] && (b[1] - c[1]).abs() < 1.0, "children share a row under the root");
        assert!(b[0] < c[0], "left to right as they were");
        assert!(d[1] > b[3], "a grandchild is a row lower");
        let arrow = &items[4];
        assert!((num(arrow, "y2") - b[1]).abs() < 1.0 || (num(arrow, "y2") - c[1]).abs() < 1.0 || num(arrow, "y2") >= root_before[3], "connectors were re-attached: {arrow}");
        assert_eq!(tree_layout(&mut items, 3, false), 0, "a leaf has no tree");
    }

    #[test]
    fn a_tree_from_an_item_with_no_shape_is_nothing_not_a_panic_and_marks_are_bounded() {
        let mut items = vec![json!({ "t": "weird", "id": "w" }), json!({ "t": "shape", "k": "arrow", "x1": 0, "y1": 0, "x2": 5, "y2": 5, "a": "w", "b": "w2" }), json!({ "t": "weird", "id": "w2" })];
        assert_eq!(tree_layout(&mut items, 0, false), 0);
        let many = vec![json!({ "type": "ruler", "x1": 0, "y1": 0, "x2": 1, "y2": 1 }); MAX_MARKS + 1];
        assert!(marks_items(&many).is_err());
        assert!(marks_items(json!([{ "type": "symbol", "kind": "pin", "x": 0, "y": 0, "w": -5 }]).as_array().unwrap()).is_err());
    }

    #[tokio::test]
    async fn dimensions_symbols_and_angles_are_written_and_read_in_the_boards_unit() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = boards::create(&pool, &json!({ "title": "Part", "unit": "mm", "scale": 0.5 })).await.unwrap();
        let marks = marks_items(json!([
            { "type": "dimension", "x1": 0, "y1": 0, "x2": 200, "y2": 0 },
            { "type": "symbol", "kind": "resistor", "x": 10, "y": 60, "label": "R1" },
            { "type": "angle", "x": 0, "y": 0, "x1": 10, "y1": 0, "x2": 0, "y2": 10 },
            { "type": "ruler", "x1": 0, "y1": 100, "x2": 100, "y2": 100 },
            { "type": "graph", "x": 0, "y": 200, "functions": ["sin(x)", "x^2/4 - 3"], "x_range": [-5, 5] },
            { "type": "math", "x": 0, "y": 500, "tex": "E = mc^2" },
            { "type": "line", "x1": 0, "y1": 600, "x2": 100, "y2": 600, "arrow": true, "bend": 0.25 }
        ]).as_array().unwrap()).unwrap();
        assert_eq!((marks[6]["k"].as_str(), marks[6]["he"].as_str(), marks[6]["cv"][1].as_f64()), (Some("arrow"), Some("closed"), Some(0.25)));
        add_graph(&pool, &b.id, &Graph::default(), &marks, 0).await.unwrap();
        let text = read(&json!({ "board_id": b.id }), &pool, "c-t", None).await.unwrap();
        assert!(last_read("c-t", &b.id).is_some(), "board_read remembers the revision");
        assert!(text.contains("measured in mm"), "{text}");
        assert!(text.contains("dimension 100.0 mm from 0,0 to 200,0"), "{text}");
        assert!(text.contains("symbol resistor") && text.contains(": R1"), "{text}");
        assert!(text.contains("angle 90.0 degrees") && text.contains("ruler 50.0 mm"), "{text}");
        assert!(text.contains("graph of y = sin(x); y = x^2/4 - 3 over x -5 to 5"), "{text}");
        assert!(text.contains("maths") && text.contains("E = mc^2"), "{text}");
        assert!(text.contains("(bent 0.25)"), "{text}");
        assert!(marks_items(json!([{ "type": "line", "x1": 0, "y1": 0, "x2": 1, "y2": 1, "bend": 3 }]).as_array().unwrap()).is_err());
        assert!(marks_items(json!([{ "type": "graph", "x": 0, "y": 0, "functions": [] }]).as_array().unwrap()).is_err());
        assert!(marks_items(json!([{ "type": "symbol", "kind": "flux-capacitor", "x": 0, "y": 0 }]).as_array().unwrap()).is_err());
        assert!(marks_items(json!([{ "type": "dimension", "x1": 0 }]).as_array().unwrap()).is_err());
    }

    #[tokio::test]
    async fn an_arrow_joins_a_new_note_to_an_item_already_there_and_gives_it_an_id() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = boards::create(&pool, &json!({ "title": "Plan" })).await.unwrap();
        boards::update(&pool, &b.id, &json!({ "items": [{ "t": "note", "x": 0, "y": 0, "w": 100, "h": 90, "s": "Beans", "bg": "#fff" }] })).await.unwrap();
        let g = Graph { nodes: vec![Node { id: "c".into(), text: "Compost".into(), kind: "note".into(), color: None, at: Some((300.0, 0.0)) }],
            edges: vec![Edge { from: "#0".into(), to: "c".into(), label: String::new(), arrow: true, elbow: false }], ..Default::default() };
        let (after, added) = add_graph(&pool, &b.id, &g, &[], 0).await.unwrap();
        assert_eq!(added, 2);
        let items = after.items.unwrap();
        let (beans, note, arrow) = (&items[0], &items[1], &items[2]);
        assert!(beans["id"].is_string(), "the old note got an id to be joined by");
        assert_eq!((arrow["a"].as_str(), arrow["b"].as_str()), (beans["id"].as_str(), note["id"].as_str()));
        assert!(arrow["x1"].as_f64().unwrap() >= 100.0 && arrow["x2"].as_f64().unwrap() <= 300.0, "it runs between the two notes: {arrow}");
    }

    async fn four_boxes(pool: &SqlitePool) -> boards::Board {
        let b = boards::create(pool, &json!({ "title": "Edit" })).await.unwrap();
        let g = Graph { nodes: (0..4).map(|i| Node { id: format!("n{i}"), text: format!("Box {i}"), kind: "box".into(), color: None, at: Some((i as f64 * 200.0, 0.0)) }).collect(),
            edges: vec![Edge { from: "n1".into(), to: "n2".into(), label: String::new(), arrow: true, elbow: false }], ..Default::default() };
        add_graph(pool, &b.id, &g, &[], 0).await.unwrap().0
    }
    async fn edit(pool: &SqlitePool, id: &str, edits: Value) -> AppResult<(boards::Board, usize, usize, i64)> {
        add_graph_edits(pool, id, &Graph::default(), &[], edits.as_array().unwrap(), None, 0).await
    }

    #[tokio::test]
    async fn an_edit_recolours_moves_and_deletes_without_adding_and_arrows_follow() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = four_boxes(&pool).await;
        assert_eq!(b.items.as_ref().unwrap().as_array().unwrap().len(), 5);
        let (a, added, edited, _) = edit(&pool, &b.id, json!([{ "item": "#1", "color": "red", "text": "Pay" }, { "item": "#2", "dy": 100 }])).await.unwrap();
        let items = a.items.unwrap();
        assert_eq!((added, edited, items.as_array().unwrap().len()), (0, 2, 5), "nothing was drawn on top");
        assert_eq!((items[1]["f"].as_str(), items[1]["s"].as_str()), (Some("#fecaca"), Some("Pay")));
        let arrow = &items[4];
        assert!(num(arrow, "y2") > 50.0, "the arrow's end moved down with #2: {arrow}");
        assert!(read_text(&boards::get(&pool, &b.id).await.unwrap()).contains("#1 rect [#fecaca]"));
        let (a, ..) = edit(&pool, &b.id, json!([{ "item": "#2", "delete": true }])).await.unwrap();
        let items = a.items.unwrap();
        assert_eq!(items.as_array().unwrap().len(), 3, "#2 and its arrow are gone");
        let (a, ..) = edit(&pool, &b.id, json!([{ "item": "#0", "x": 10, "y": 20, "w": 300 }])).await.unwrap();
        assert_eq!((num(&a.items.as_ref().unwrap()[0], "x1"), num(&a.items.as_ref().unwrap()[0], "x2")), (10.0, 310.0));
    }

    #[tokio::test]
    async fn an_edit_is_refused_in_plain_words_and_saves_nothing() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = four_boxes(&pool).await;
        let mut items = b.items.unwrap().as_array().unwrap().clone();
        items[0]["lk"] = json!(true);
        boards::update(&pool, &b.id, &json!({ "items": items })).await.unwrap();
        for (e, want) in [(json!({ "item": "#9", "text": "x" }), "no such item"), (json!({ "item": "#0", "delete": true }), "locked"), (json!({ "item": "#4", "w": 5 }), "can't be resized")] {
            let m = edit(&pool, &b.id, json!([e])).await.unwrap_err().to_string();
            assert!(m.contains(want), "{m}");
        }
        assert_eq!(boards::get(&pool, &b.id).await.unwrap().items.unwrap().as_array().unwrap().len(), 5);
    }

    #[tokio::test]
    async fn an_edit_on_a_stale_board_reads_again_and_keeps_the_others_change() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = four_boxes(&pool).await;
        // Someone else saved a new text item after the read: the edit (which reads inside the loop) lands on top of it.
        let mut items = b.items.unwrap().as_array().unwrap().clone();
        items.push(json!({ "t": "text", "x": 0, "y": 400, "s": "late", "c": "ink", "size": 16 }));
        boards::update(&pool, &b.id, &json!({ "items": items })).await.unwrap();
        let (a, ..) = edit(&pool, &b.id, json!([{ "item": "#3", "color": "green" }])).await.unwrap();
        let items = a.items.unwrap();
        assert_eq!((items.as_array().unwrap().len(), items[3]["f"].as_str(), items[5]["s"].as_str()), (6, Some("#bbf7d0"), Some("late")));
        // A save naming an old revision is refused, as the loop relies on.
        assert!(matches!(boards::update(&pool, &b.id, &json!({ "items": [], "baseRev": 1 })).await, Err(AppError::Conflict(_))));
    }

    #[tokio::test]
    async fn someone_deleting_an_item_between_read_and_write_never_moves_the_edit_to_another_item() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = four_boxes(&pool).await; // #0..#3 boxes, #4 the arrow
        let read = boards::get(&pool, &b.id).await.unwrap();
        let mut items = read.items.clone().unwrap().as_array().unwrap().clone();
        items.remove(0); // someone deletes Box 0: every number above it shifts down
        boards::update(&pool, &b.id, &json!({ "items": items })).await.unwrap();
        let red = |n: &str| json!([{ "item": n, "color": "red" }]);
        let g = Graph::default();
        // With the revision from the read: refused, nothing saved.
        let e = add_graph_edits(&pool, &b.id, &g, &[], red("#1").as_array().unwrap(), Some(read.updated_at), 0).await.unwrap_err().to_string();
        assert!(e.contains("changed since you read it"), "{e}");
        assert!(boards::get(&pool, &b.id).await.unwrap().items.unwrap().as_array().unwrap().iter().all(|i| i.get("f").is_none()));
        // The stale-retry path: first attempt pins #1 (Box 1) by its id; if the board moves under it, the retry finds Box 1 where it is now.
        let items = boards::get(&pool, &b.id).await.unwrap().items.unwrap();
        let box1 = items.as_array().unwrap().iter().position(|i| i["s"] == "Box 1").unwrap();
        let (a, ..) = add_graph_edits(&pool, &b.id, &g, &[], red(&format!("#{box1}")).as_array().unwrap(), None, 0).await.unwrap();
        assert_eq!(a.items.unwrap().as_array().unwrap().iter().filter(|i| i.get("f").is_some()).map(|i| s(i, "s")).collect::<Vec<_>>(), vec!["Box 1"]);
    }

    async fn say(pool: &SqlitePool, chat: &str, args: Value) -> Result<Value, String> { write_on(&args, pool, chat).await.unwrap().map(|w| w.out) }
    async fn words(pool: &SqlitePool, id: &str) -> Vec<String> { boards::get(pool, id).await.unwrap().items.unwrap().as_array().unwrap().iter().filter(|i| i["k"] != "arrow").map(|i| s(i, "s")).collect() }

    #[tokio::test]
    async fn a_number_from_before_a_delete_or_anothers_change_never_names_another_item() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = four_boxes(&pool).await;
        read_text_for("c-num", &b);
        // Box 0 deleted: #1 is Box 2 from here on, and the agent still has it as Box 1.
        let out = say(&pool, "c-num", json!({ "board_id": b.id, "edits": [{ "item": "#0", "delete": true }] })).await.unwrap();
        for rev in [Value::Null, json!(b.updated_at), out["revision"].clone()] {
            let r = say(&pool, "c-num", json!({ "board_id": b.id, "revision": rev, "edits": [{ "item": "#1", "text": "Pay" }] })).await;
            assert!(r.as_ref().is_err_and(|e| e.contains("board_read")), "{rev}: {r:?}");
        }
        assert_eq!(words(&pool, &b.id).await, ["Box 1", "Box 2", "Box 3"]);
        // Someone else takes Box 1 away before the agent adds a note: the note goes on, the numbers it read don't stand.
        let b = boards::get(&pool, &b.id).await.unwrap();
        read_text_for("c-num", &b);
        boards::edit(&pool, &b.id, |_, items| { items.remove(0); Ok(true) }).await.unwrap();
        let out = say(&pool, "c-num", json!({ "board_id": b.id, "nodes": [{ "text": "Note" }] })).await.unwrap();
        for rev in [Value::Null, out["revision"].clone()] {
            assert!(say(&pool, "c-num", json!({ "board_id": b.id, "revision": rev, "edits": [{ "item": "#1", "text": "Pay" }] })).await.is_err(), "{rev}");
        }
        let e = say(&pool, "c-num", json!({ "board_id": b.id, "edges": [{ "from": "#0", "to": "#1" }] })).await;
        assert!(e.is_err(), "nor does an arrow join by them: {e:?}");
        assert_eq!(words(&pool, &b.id).await, ["Box 2", "Box 3", "Note"]);
    }

    #[tokio::test]
    async fn a_card_an_agent_deletes_is_gone_whatever_kind_it_is() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        for (t, key, of) in [("chat", "chat", "c"), ("goal", "goal", "g"), ("widget", "kind", "needs"), ("window", "tab", "goal:all"), ("auto", "trigger", "t"), ("notebook", "notebook", "n")] {
            let b = boards::create(&pool, &json!({ "title": t, "items": [{ "t": t, "id": "x", key: of, "x": 0, "y": 0, "w": 90, "h": 90 }] })).await.unwrap();
            let (a, ..) = edit(&pool, &b.id, json!([{ "item": "#0", "delete": true }])).await.unwrap();
            assert_eq!(a.items.unwrap(), json!([]), "{t}");
        }
    }

    #[tokio::test]
    async fn an_agents_own_changes_that_move_no_number_need_no_new_read() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = four_boxes(&pool).await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-own', 'C', 0, 0)").execute(&pool).await.unwrap();
        read_text_for("c-own", &b);
        for more in [json!({ "nodes": [{ "text": "Note" }] }), json!({ "unit": "mm" }), json!({ "page": "Two" }), json!({ "cards": [{ "chat": "c-own" }] }), json!({ "edges": [{ "from": "#0", "to": "#3" }] })] {
            let mut args = json!({ "board_id": b.id, "edits": [{ "item": "#0", "dx": 5 }] });
            for (k, v) in more.as_object().unwrap() { args[k] = v.clone(); }
            let out = say(&pool, "c-own", args).await;
            assert!(out.as_ref().is_ok_and(|o| o["revision"].is_i64()), "{more}: {out:?}");
        }
        say(&pool, "c-own", json!({ "board_id": b.id, "nodes": [{ "text": "Last" }] })).await.unwrap();
        say(&pool, "c-own", json!({ "board_id": b.id, "edits": [{ "item": "#1", "text": "Pay" }] })).await.unwrap();
        assert_eq!(words(&pool, &b.id).await[1], "Pay");
    }

    #[tokio::test]
    async fn an_arrow_between_two_items_joins_those_two_whatever_moves_the_numbers_meanwhile() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        let g = Graph { edges: vec![Edge { from: "#0".into(), to: "#3".into(), label: "mine".into(), arrow: true, elbow: false }], ..Default::default() };
        for wait in 0..30 {
            let b = four_boxes(&pool).await;
            let id = |b: &boards::Board, w: &str| b.items.as_ref().unwrap().as_array().unwrap().iter().find(|i| i["s"] == w).map(|i| i["id"].clone()).unwrap();
            let (from, to) = (id(&b, "Box 0"), id(&b, "Box 3"));
            let mut fewer = b.items.clone().unwrap().as_array().unwrap().clone();
            fewer.insert(0, json!({ "t": "note", "x": 0, "y": 900, "w": 9, "h": 9, "s": "first", "bg": "x" }));
            let other = async { for _ in 0..wait { tokio::task::yield_now().await; } sqlx::query("UPDATE boards SET items = ?, updated_at = updated_at + 1 WHERE id = ?").bind(Value::Array(fewer).to_string()).bind(&b.id).execute(&pool).await.unwrap(); };
            let (r, _) = tokio::join!(add_graph_edits(&pool, &b.id, &g, &[], &[], Some(b.updated_at), 0), other);
            let after = boards::get(&pool, &b.id).await.unwrap().items.unwrap();
            for a in after.as_array().unwrap().iter().filter(|i| i["s"] == "mine") { assert_eq!((&a["a"], &a["b"]), (&from, &to), "{wait}: {}", r.is_ok()); }
        }
    }

    #[tokio::test]
    async fn a_write_that_cannot_be_done_leaves_nothing_behind() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = four_boxes(&pool).await;
        assert!(add_graph(&pool, &b.id, &Graph { nodes: vec![Node { id: "a".into(), text: "x".into(), kind: "note".into(), color: None, at: None }], ..Default::default() }, &[], 1).await.is_err(), "a page that has gone is an error, not a crash");
        for bad in [json!({ "cards": [{ "chat": "nobody" }] }), json!({ "windows": [{ "tab": "chat:nobody" }] }), json!({ "windows": [{ "tab": "goal:none" }] }), json!({ "notebooks": [{ "notebook": "none" }] }), json!({ "edges": [{ "from": "n0", "to": "#40" }] })] {
            let mut args = json!({ "board_id": b.id, "nodes": [{ "text": "Drawn twice" }] });
            for (k, v) in bad.as_object().unwrap() { args[k] = v.clone(); }
            read_text_for("c-bad", &boards::get(&pool, &b.id).await.unwrap());
            assert!(say(&pool, "c-bad", args).await.is_err(), "{bad}");
            assert_eq!(words(&pool, &b.id).await.len(), 4, "{bad}");
        }
        assert!(say(&pool, "c-bad", json!({ "title": "New", "page": 3, "nodes": [{ "text": "x" }] })).await.is_err());
        assert_eq!(boards::list(&pool, None).await.unwrap().len(), 1, "no empty board for each try");
    }

    #[test]
    fn a_retry_follows_an_item_by_id_and_refuses_one_that_is_gone() {
        let (a, b, c) = (json!({ "id": "a", "s": "A" }), json!({ "id": "b", "s": "B" }), json!({ "s": "no id" }));
        let edits = vec![json!({ "item": "#1", "color": "red" }), json!({ "item": "#2", "color": "red" })];
        // A was deleted by someone: B is now #0, the id-less item #1.
        let r = repin(&[b.clone(), c.clone()], &edits, &[b.clone(), c.clone()]).unwrap();
        assert_eq!((r[0]["item"].as_str(), r[1]["item"].as_str(), r[0]["color"].as_str()), (Some("#0"), Some("#1"), Some("red")));
        // B itself deleted: refused, not moved on to whatever now has number 1.
        let e = repin(&[a.clone(), c.clone()], &edits, &[b, c]).unwrap_err();
        assert!(e.contains("#1 was removed"), "{e}");
    }

    #[tokio::test]
    async fn a_joined_boards_agent_is_pinned_so_edits_reach_that_board_only() {
        // The dispatcher (tools/mod.rs) replaces board_id with the room's board and drops title, as for adds; write() then needs a board_id for edits.
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let (mine, other) = (four_boxes(&pool).await, four_boxes(&pool).await);
        edit(&pool, &mine.id, json!([{ "item": "#0", "color": "blue" }])).await.unwrap();
        assert!(boards::get(&pool, &other.id).await.unwrap().items.unwrap()[0].get("f").is_none(), "the other board is untouched");
        assert!(edit(&pool, &mine.id, json!([{ "item": "#50", "delete": true }])).await.unwrap_err().to_string().contains("no such item on this board"));
    }

    #[tokio::test]
    async fn a_board_reads_back_as_text_with_arrow_ends_named() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = boards::create(&pool, &json!({ "title": "Plan" })).await.unwrap();
        let g = parse_mermaid("flowchart TD\nA[Draft] -->|then| B[Ship]").unwrap();
        add_graph(&pool, &b.id, &g, &[], 0).await.unwrap();
        boards::update(&pool, &b.id, &json!({ "strokes": [{ "c": "#f00", "w": 2, "p": [0, 0, 0.5, 50, 50, 0.5], "e": true }] })).await.unwrap();
        let text = read(&json!({ "board_id": b.id }), &pool, "c-t", None).await.unwrap();
        assert!(last_read("c-t", &b.id).is_some(), "board_read remembers the revision");
        assert!(text.contains("Draft") && text.contains("Ship"), "{text}");
        assert!(text.contains("arrow #0 -> #1"), "arrow ends are items: {text}");
        assert!(text.contains("1 pen strokes (1 highlighter)"), "{text}");
        assert!(read(&json!({}), &pool, "c-t", None).await.unwrap().contains("Plan"), "no id lists the boards");
    }

    #[tokio::test]
    async fn a_board_shown_before_a_question_counts_as_read() {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let b = boards::create(&pool, &json!({ "title": "Shown" })).await.unwrap();
        assert_eq!(last_read("c-shown", &b.id), None);
        let text = read_text_for("c-shown", &b);
        assert!(text.contains(&format!("revision {}", b.updated_at)), "{text}");
        assert_eq!(last_read("c-shown", &b.id), Some(b.updated_at));
    }

    #[test]
    fn a_chats_own_edits_keep_its_earlier_revisions_standing_until_it_reads_again() {
        note_read("c-chain", "b", 5);
        note_own_edit("c-chain", "b", 6);
        note_own_edit("c-nobody", "b", 9); // never read: nothing to extend
        assert_eq!((chain("c-chain", "b"), last_read("c-chain", "b"), last_read("c-nobody", "b")), (vec![5, 6], Some(6), None));
        note_read("c-chain", "b", 8);
        assert_eq!(chain("c-chain", "b"), vec![8]);
    }

    #[test]
    fn the_last_read_revision_is_kept_per_chat_and_board() {
        assert_eq!(last_read("c-unit", "b-unit"), None);
        note_read("c-unit", "b-unit", 7);
        assert_eq!((last_read("c-unit", "b-unit"), last_read("c-other", "b-unit"), last_read("c-unit", "b-other")), (Some(7), None, None));
        note_read("c-unit", "b-unit", 9);
        assert_eq!(last_read("c-unit", "b-unit"), Some(9));
    }

    #[tokio::test]
    async fn an_agents_new_page_keeps_what_is_drawn_and_the_page_another_adds_meanwhile() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        let b = boards::create(&pool, &json!({ "title": "R" })).await.unwrap();
        let (lines, _) = boards::drawn_during(&pool, &b.id, async {
            for n in 0..6 {
                let (mut a, mut c) = (None, None);
                let (one, two) = (json!(format!("Mine {n}")), json!(format!("Theirs {n}")));
                let (x, y) = tokio::join!(open_page(&pool, &b.id, &one, &mut a), open_page(&pool, &b.id, &two, &mut c));
                assert_ne!(x.unwrap(), y.unwrap());
            }
        }).await;
        assert_eq!(lines.len(), 40);
        assert_eq!(boards::get(&pool, &b.id).await.unwrap().pages.as_array().unwrap().len(), 13);
    }
}
