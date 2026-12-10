//! Reading a Workings `.dpo` file (docs/WORKINGS.md, phase 3): a board record
//! `{name, doc: {v, items}, assets}`, a `.board` export `{app, name, doc, assets: {id: {type, b64}}}`,
//! or a bare `{v, items}`. What maps becomes board items; the rest is counted
//! by type so the importer can say what was left behind.
//!
//! shortcut: fills, dashes, rotation and arrowheads are not carried over; PDF
//! pages and controls are dropped. Add item types to boards before mapping more of them.

use crate::error::{AppError, AppResult};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Debug, Default)]
pub struct Imported {
    pub title: String,
    pub paper: Option<String>,
    /// The board's measuring unit and how many of it one board unit is, from the drawing scale.
    pub units: Option<(String, f64)>,
    pub items: Vec<Value>,
    /// `[{id, name}]` when the file has two or more frames: one page each (and an "Unframed" first page for what lies outside them).
    pub pages: Vec<Value>,
    /// Item type (and kind) → how many were left out.
    pub dropped: BTreeMap<String, usize>,
}

fn n(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

/// Workings' "ink" is ours; any other colour must be one the canvas can paint.
fn colour(v: &Value, k: &str) -> String {
    match v[k].as_str() {
        Some(c) if c == "ink" || (c.starts_with('#') && c.len() <= 9) || c.starts_with("rgb") || c.starts_with("hsl") => c.to_string(),
        Some("accent") => "#2563eb".into(),
        _ => "ink".into(),
    }
}

fn text_item(x: f64, y: f64, text: &str, size: f64, c: &str) -> Value {
    json!({ "t": "text", "x": x, "y": y, "s": text, "c": c, "size": size })
}

fn drop(out: &mut Imported, what: impl Into<String>) {
    *out.dropped.entry(what.into()).or_default() += 1;
}

/// `assets` finds a picture's mime type and bytes by its asset id.
pub fn convert(doc: &Value, title: &str, assets: &dyn Fn(&str) -> Option<(String, Vec<u8>)>) -> Imported {
    let mut out = Imported { title: title.to_string(), ..Default::default() };
    if let Some(k) = doc["meta"]["scale"]["k"].as_f64().filter(|k| *k > 0.0) {
        let mm = match doc["meta"]["scale"]["unit"].as_str().unwrap_or("mm") { "mm" => 1.0, "cm" => 10.0, "m" => 1000.0, "km" => 1e6, "in" => 25.4, "ft" => 304.8, _ => 0.0 };
        // A scale the board refuses (1e9 or more) is left out, not allowed to fail the whole import.
        if mm > 0.0 && k * mm < 1e9 {
            out.units = Some(match doc["meta"]["scale"]["unit"].as_str() { Some("cm") => ("cm".into(), k), Some("in") => ("in".into(), k), _ => ("mm".into(), k * mm) });
        }
    }
    let mut frames: Vec<(String, [f64; 4])> = vec![];
    let mut boxes: HashMap<String, (String, [f64; 4])> = HashMap::new(); // id -> (shape kind, box)
    let items = doc["items"].as_array().cloned().unwrap_or_default();
    // Nodes and shapes first, so an edge written before its ends still finds them.
    for it in &items {
        let (x, y, w, h) = (n(it, "x"), n(it, "y"), n(it, "w"), n(it, "h"));
        let kind = match (it["type"].as_str(), it["kind"].as_str()) {
            (Some("node"), Some("decision")) | (Some("shape"), Some("diamond")) => "diamond",
            (Some("node"), Some("terminator" | "start" | "end")) | (Some("shape"), Some("ellipse")) => "ellipse",
            (Some("node"), _) | (Some("shape"), Some("rect")) => "rect",
            _ => continue,
        };
        boxes.insert(s(it, "id"), (kind.into(), [x.min(x + w), y.min(y + h), x.max(x + w), y.max(y + h)]));
    }
    for it in &items {
        let (x, y, w, h) = (n(it, "x"), n(it, "y"), n(it, "w"), n(it, "h"));
        match it["type"].as_str().unwrap_or("") {
            "stroke" => {
                let p: Vec<f64> = it["pts"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                if p.len() < 3 || p.len() % 3 != 0 {
                    drop(&mut out, "stroke (malformed)");
                    continue;
                }
                let alpha = n(it, "alpha");
                let marker = it["blend"] == "multiply" || (alpha > 0.0 && alpha < 0.7);
                let mut st = json!({ "t": "stroke", "c": colour(it, "color"), "w": n(it, "size").max(1.0), "p": p });
                if marker {
                    st["e"] = json!(true);
                }
                out.items.push(st);
            }
            "shape" => match it["kind"].as_str().unwrap_or("") {
                k @ ("rect" | "ellipse" | "diamond") => {
                    out.items.push(json!({ "t": "shape", "k": k, "id": s(it, "id"), "c": colour(it, "color"), "w": n(it, "size").max(1.0), "x1": x, "y1": y, "x2": x + w, "y2": y + h }));
                }
                k @ ("line" | "arrow") => {
                    let kind = if k == "arrow" && it["head2"] != "none" { "arrow" } else { "line" };
                    let mut line = json!({ "t": "shape", "k": kind, "c": colour(it, "color"), "w": n(it, "size").max(1.0), "x1": x, "y1": y, "x2": x + w, "y2": y + h });
                    // An end bound to a shape stays attached to it.
                    for (end, key) in [("a", "bind1"), ("b", "bind2")] {
                        let target = s(&it[key], "id");
                        if boxes.contains_key(&target) { line[end] = json!(target); }
                    }
                    out.items.push(line);
                }
                k => drop(&mut out, format!("shape: {k}")),
            },
            "text" => out.items.push(text_item(x, y, &s(it, "text"), n(it, "size").max(8.0), &colour(it, "color"))),
            "note" => {
                let bg = colour(it, "color");
                out.items.push(json!({ "t": "note", "x": x, "y": y, "w": w.max(60.0), "h": h.max(40.0), "s": s(it, "text"), "bg": if bg == "ink" { "#fde68a".to_string() } else { bg } }));
            }
            // A calculation or an ink result is its words.
            "calc" | "inkresult" => out.items.push(text_item(x, y, &s(it, "text"), n(it, "size").max(8.0), "ink")),
            "symbol" => {
                let kind = match s(it, "kind").as_str() { "fixed" => "wall".to_string(), k => k.to_string() };
                if crate::tools::boards::SYMBOL_KINDS.contains(&kind.as_str()) {
                    let mut sym = json!({ "t": "symbol", "kind": kind, "c": colour(it, "color"), "x": x, "y": y, "w": w.max(10.0), "h": h.max(10.0) });
                    if !s(it, "label").is_empty() { sym["s"] = json!(s(it, "label")); }
                    out.items.push(sym);
                    if it["rot"].as_f64().is_some_and(|r| r.abs() > 0.01) { drop(&mut out, "symbol (rotation)"); }
                } else {
                    if !s(it, "label").is_empty() { out.items.push(text_item(x, y, &s(it, "label"), n(it, "textSize").max(10.0), "ink")); }
                    drop(&mut out, format!("symbol: {kind} (its label kept as text)"));
                }
            }
            "graph" if it["dim"].is_null() && it["fns"].as_array().is_some_and(|f| !f.is_empty()) => {
                let fns: Vec<&str> = it["fns"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
                let mut g = json!({ "t": "graph", "c": colour(it, "color"), "x": x, "y": y, "w": w.max(160.0), "h": h.max(120.0), "fns": fns, "x0": it["x0"].as_f64().unwrap_or(-10.0), "x1": it["x1"].as_f64().unwrap_or(10.0) });
                if it["yAuto"] != true && it["y0"].is_number() && it["y1"].as_f64() > it["y0"].as_f64() { g["y0"] = it["y0"].clone(); g["y1"] = it["y1"].clone(); }
                if it["angle"] == "deg" { g["deg"] = json!(true); }
                out.items.push(g);
            }
            "graph" => drop(&mut out, "graph (a surface, or with no functions)"),
            "dim" => {
                let pt = |i: usize| (it["p"][i]["x"].as_f64(), it["p"][i]["y"].as_f64());
                match (it["kind"].as_str(), pt(0), pt(1), pt(2)) {
                    (Some("linear"), (Some(ax), Some(ay)), (Some(bx), Some(by)), _) => {
                        let mut d = json!({ "t": "dim", "c": colour(it, "color"), "w": n(it, "size").max(1.0) * 1.6, "x1": ax, "y1": ay, "x2": bx, "y2": by, "off": -n(it, "off") });
                        if !s(it, "text").is_empty() { d["s"] = json!(s(it, "text")); }
                        out.items.push(d);
                    }
                    (Some("angle"), (Some(vx), Some(vy)), (Some(ax), Some(ay)), (Some(bx), Some(by))) if it["reflex"] != true => {
                        out.items.push(json!({ "t": "angle", "c": colour(it, "color"), "w": 2, "x": vx, "y": vy, "x1": ax, "y1": ay, "x2": bx, "y2": by }));
                    }
                    (k, ..) => drop(&mut out, format!("dimension: {}", k.unwrap_or("?"))),
                }
            }
            "frame" => {
                if out.paper.is_none() {
                    out.paper = it["paper"].as_str().filter(|p| ["plain", "lined", "grid", "dots"].contains(p)).map(str::to_string);
                }
                frames.push((s(it, "name"), [x, y, x + w, y + h]));
                out.items.push(json!({ "t": "shape", "k": "rect", "c": "#8b95a5", "w": 1, "x1": x, "y1": y, "x2": x + w, "y2": y + h }));
                if !s(it, "name").is_empty() {
                    out.items.push(text_item(x, y - 22.0, &s(it, "name"), 14.0, "#8b95a5"));
                }
            }
            "node" => {
                let k = boxes.get(&s(it, "id")).map_or("rect", |b| b.0.as_str()).to_string();
                let mut node = json!({ "t": "shape", "k": k, "id": s(it, "id"), "c": colour(it, "color"), "w": n(it, "size").max(1.0), "x1": x, "y1": y, "x2": x + w, "y2": y + h });
                if !s(it, "text").is_empty() { node["s"] = json!(s(it, "text")); node["size"] = json!(it["textSize"].as_f64().unwrap_or(15.0)); }
                out.items.push(node);
            }
            "edge" => {
                let (Some(a), Some(b)) = (boxes.get(&s(&it["from"], "id")), boxes.get(&s(&it["to"], "id"))) else {
                    drop(&mut out, "edge (an end is not on the board)");
                    continue;
                };
                let c = |r: &[f64; 4]| ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
                let ((ax, ay), (bx, by)) = (crate::tools::boards::anchor(&a.0, &a.1, c(&b.1).0, c(&b.1).1), crate::tools::boards::anchor(&b.0, &b.1, c(&a.1).0, c(&a.1).1));
                let kind = if it["arrowEnd"] == false && it["arrowStart"] != true { "line" } else { "arrow" };
                let mut edge = json!({ "t": "shape", "k": kind, "c": colour(it, "color"), "w": n(it, "size").max(1.0), "x1": ax, "y1": ay, "x2": bx, "y2": by, "a": s(&it["from"], "id"), "b": s(&it["to"], "id") });
                if it["style"] == "elbow" { edge["r"] = json!("elbow"); }
                if !s(it, "label").is_empty() { edge["s"] = json!(s(it, "label")); edge["size"] = json!(14); }
                out.items.push(edge);
            }
            "image" => match assets(&s(it, "asset")) {
                Some((mime, bytes)) => {
                    let mime = if mime.starts_with("image/") { mime } else { s(it, "mime") };
                    let mime = if mime.starts_with("image/") { mime } else { "image/png".into() };
                    out.items.push(json!({ "t": "image", "x": x, "y": y, "w": w, "h": h, "src": format!("data:{mime};base64,{}", STANDARD.encode(bytes)) }));
                }
                None => drop(&mut out, "image (its file is missing)"),
            },
            other => drop(&mut out, other),
        }
    }
    // Two or more frames are sheets: one page each, an item on the page whose frame holds its middle.
    if frames.len() >= 2 {
        let inside: Vec<Option<usize>> = out.items.iter().map(|it| {
            let e = crate::tools::boards::extent(std::slice::from_ref(it))?;
            let (cx, cy) = ((e[0] + e[2]) / 2.0, (e[1] + e[3]) / 2.0);
            frames.iter().position(|(_, f)| cx >= f[0] && cx <= f[2] && cy >= f[1] && cy <= f[3])
        }).collect();
        let loose = inside.iter().any(Option::is_none);
        let first = usize::from(loose);
        let mut pages: Vec<Value> = if loose { vec![json!({ "id": "p1", "name": "Unframed" })] } else { vec![] };
        pages.extend(frames.iter().enumerate().map(|(i, (name, _))| json!({ "id": format!("p{}", i + first + 1), "name": if name.is_empty() { format!("Sheet {}", i + 1) } else { name.clone() } })));
        for (it, f) in out.items.iter_mut().zip(&inside) {
            if let Some(f) = f.filter(|f| f + first > 0) { it["pg"] = json!(format!("p{}", f + first + 1)); }
        }
        out.pages = pages;
    }
    out
}

/// Read a `.dpo` or `.board` file. Pictures of a `.dpo` sit beside it as `.dpo/<asset id>.bin`.
pub fn read_file(path: &Path) -> AppResult<Imported> {
    let text = std::fs::read_to_string(path).map_err(|e| AppError::Invalid(format!("cannot read {}: {e}", path.display())))?;
    let v: Value = serde_json::from_str(&text).map_err(|_| AppError::Invalid(format!("{} is not a Workings board (not JSON)", path.display())))?;
    let doc = if v["doc"].is_object() { &v["doc"] } else { &v };
    if !doc["items"].is_array() {
        return Err(AppError::Invalid(format!("{} is not a Workings board (no items)", path.display())));
    }
    let title = v["name"].as_str().filter(|t| !t.trim().is_empty()).map(str::to_string)
        .or_else(|| path.file_stem().map(|f| f.to_string_lossy().to_string())).unwrap_or_else(|| "Workings board".into());
    let dir = path.parent().map(|d| d.join(".dpo"));
    let find = |id: &str| -> Option<(String, Vec<u8>)> {
        if let Some(a) = v["assets"].get(id).filter(|a| a["b64"].is_string()) {
            return Some((s(a, "type"), STANDARD.decode(a["b64"].as_str()?).ok()?));
        }
        let mime = v["assets"].as_array().and_then(|l| l.iter().find(|a| a["id"] == id)).map(|a| s(a, "type")).unwrap_or_default();
        let safe = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let bytes = std::fs::read(dir.as_ref()?.join(format!("{id}.bin"))).ok().filter(|_| safe)?;
        Some((mime, bytes))
    };
    Ok(convert(doc, &title, &find))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixture_board_keeps_what_maps_and_names_what_it_drops() {
        let doc: Value = serde_json::from_str(include_str!("../../tests/fixtures/dpo-every-item.json")).unwrap();
        let png = |id: &str| (id == "asset-png").then(|| ("image/png".to_string(), vec![137, 80, 78, 71]));
        let r = convert(&doc, "Beam", &png);
        let count = |t: &str| r.items.iter().filter(|i| i["t"] == t).count();
        assert_eq!(count("stroke"), 3, "two strokes and a sketch");
        assert!(r.items.iter().any(|i| i["t"] == "stroke" && i["e"] == true), "the multiply stroke is a highlighter");
        assert_eq!(r.paper.as_deref(), Some("grid"));
        assert_eq!(count("note"), 1);
        assert_eq!(count("image"), 1);
        assert!(r.items.iter().any(|i| i["t"] == "image" && i["src"].as_str().unwrap().starts_with("data:image/png;base64,iVBO")));
        // the decision-tree edge becomes a connector between a diamond and a box, with its label and elbow route
        let edge = r.items.iter().find(|i| i["t"] == "shape" && i["k"] == "arrow" && i["a"] == "d1").expect("the edge");
        assert_eq!((edge["b"].as_str(), edge["s"].as_str(), edge["r"].as_str()), (Some("d2"), Some("yes"), Some("elbow")));
        assert!(r.items.iter().any(|i| i["id"] == "d1" && i["k"] == "diamond" && i["s"] == "Load > 5 kN?"), "a decision is a diamond");
        let dim = r.items.iter().find(|i| i["t"] == "dim").expect("a linear dimension maps");
        assert_eq!((dim["x1"].as_f64(), dim["x2"].as_f64(), dim["off"].as_f64()), (Some(100.0), Some(260.0), Some(30.0)));
        assert!(r.items.iter().any(|i| i["t"] == "symbol" && i["kind"] == "resistor" && i["s"] == "R1 = 4.7 k\u{3a9}"), "a resistor keeps its label");
        assert_eq!(r.units.as_ref().map(|u| (u.0.as_str(), u.1)), Some(("mm", 2.0)), "the drawing scale becomes the board's unit");
        let huge = convert(&json!({ "meta": { "scale": { "k": 1e7, "unit": "km" } }, "items": [] }), "t", &|_| None);
        assert!(huge.units.is_none(), "a scale the board would refuse is dropped, not fatal");
        let graph = r.items.iter().find(|i| i["t"] == "graph").expect("a graph maps");
        assert_eq!((graph["fns"][1].as_str(), graph["x0"].as_f64(), graph["y0"].is_null()), (Some("x^2/4 - 3"), Some(-10.0), true), "yAuto leaves the y range to the curves");
        for gone in ["pdfpage", "shape: moment"] {
            assert!(r.dropped.contains_key(gone), "{gone} should be reported: {:?}", r.dropped);
        }
        assert!(!r.dropped.contains_key("stroke") && !r.dropped.contains_key("note"));
    }

    #[test]
    fn a_missing_picture_is_reported_and_a_board_export_carries_its_own() {
        let doc = json!({ "items": [{ "type": "image", "asset": "gone", "x": 0, "y": 0, "w": 10, "h": 10 }] });
        let r = convert(&doc, "T", &|_| None);
        assert_eq!((r.items.len(), r.dropped.get("image (its file is missing)")), (0, Some(&1)));
        let dir = std::env::temp_dir().join(format!("dpo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("Plan.board");
        std::fs::write(&f, json!({ "name": "My plan", "doc": { "v": 1, "items": [{ "type": "image", "asset": "a", "x": 0, "y": 0, "w": 5, "h": 5 }] }, "assets": { "a": { "type": "image/png", "b64": "iVBORw==" } } }).to_string()).unwrap();
        let r = read_file(&f).unwrap();
        assert_eq!((r.title.as_str(), r.items.len()), ("My plan", 1));
        std::fs::write(dir.join("bad.dpo"), "nope").unwrap();
        assert!(matches!(read_file(&dir.join("bad.dpo")), Err(AppError::Invalid(_))));
        std::fs::remove_dir_all(&dir).ok();
    }
}
