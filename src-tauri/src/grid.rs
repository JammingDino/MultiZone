//! Frames that fill themselves, and The Grid (R29 step 6, docs/designs/r29-grid.md).
//!
//! A frame can follow a rule, `{t: "frame", id, fill: {by: "project" | "running", id?}, had: [chat ids]}`: the server keeps
//! it filled with chat cards as chats start, finish or move. A card the rule placed carries `rf` (the frame's id) and `rp`
//! (`[dx, dy, w, h]`, where it put it, from the frame's corner), so a frame dragged with its cards stays the rule's, while
//! a card the user moved or sized is theirs and is left alone. `had` holds the chats the rule placed: one of those with no
//! card any more was taken off by hand and is not put back while it still matches. A goal's frame is the goal frame of
//! step 3 (`{t: "goal"}`), which lays itself out from the goal already.
//!
//! Guests: a board shared with guests, or joined from another app, is never filled, and what they get leaves out the rule
//! and the rule's cards (remote/share.rs `for_others`): cards coming and going would tell them when a chat runs.

use crate::commands::boards::{self as boards, STALE};
use crate::error::{AppError, AppResult};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashSet;

/// Most cards a rule puts in one frame: a project's most recent chats, or what is running.
pub const PER_FRAME: usize = 24;
const CARD: (f64, f64) = (440.0, 320.0);
const GAP: f64 = 24.0;
/// A frame two cards across, as The Grid makes them.
pub const COLUMN_W: f64 = 2.0 * CARD.0 + 3.0 * GAP;

/// The rule a frame follows, if it follows one: ("project", Some(id)) or ("running", None).
pub fn rule_of(it: &Value) -> Option<(&str, Option<&str>)> {
    if it["t"] != "frame" { return None; }
    let f = it.get("fill")?;
    match f["by"].as_str()? {
        "running" => Some(("running", None)),
        "project" => Some(("project", Some(f["id"].as_str()?))),
        _ => None,
    }
}

fn n(it: &Value, k: &str) -> f64 { it[k].as_f64().unwrap_or(0.0) }

/// Whether a card the rule placed is still where it put it, relative to frame `f` (else the user moved or sized it).
fn untouched(card: &Value, f: &Value) -> bool {
    let Some(p) = card["rp"].as_array().filter(|p| p.len() == 4) else { return false };
    let p: Vec<f64> = p.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect();
    let near = |a: f64, b: f64| (a - b).abs() < 0.5;
    near(n(card, "x") - n(f, "x"), p[0]) && near(n(card, "y") - n(f, "y"), p[1]) && near(n(card, "w"), p[2]) && near(n(card, "h"), p[3])
}

/// Brings every rule frame in `items` up to date with what each should hold (`want(frame)`: chat ids, most wanted first):
/// cards for chats no longer wanted go (unless moved by hand), new ones take the next free place inside the frame and
/// nothing else moves; a full frame grows downwards. Answers whether anything changed.
pub fn refill(items: &mut Vec<Value>, want: &dyn Fn(&Value) -> Option<Vec<String>>) -> bool {
    let mut changed = false;
    let mut seen = HashSet::new();
    let frames: Vec<usize> = (0..items.len()).filter(|&i| rule_of(&items[i]).is_some()).collect();
    for fi in frames {
        let f = items[fi].clone();
        let Some(fid) = f["id"].as_str().map(str::to_string) else { continue };
        if !seen.insert(fid.clone()) { continue; } // a pasted copy of a frame keeps its id: only the first fills
        let Some(mut wanted) = want(&f) else { continue };
        wanted.truncate(PER_FRAME);
        let had: HashSet<String> = f["had"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(str::to_string)).collect();
        let ours = |it: &Value| it["t"] == "chat" && it["rf"].as_str() == Some(fid.as_str());
        // Off: the rule's own cards for chats it no longer wants.
        let before = items.len();
        items.retain(|it| !(ours(it) && untouched(it, &f) && !wanted.iter().any(|c| it["chat"].as_str() == Some(c))));
        changed |= items.len() != before;
        let carded: HashSet<String> = items.iter().filter(|it| ours(it)).filter_map(|it| it["chat"].as_str().map(str::to_string)).collect();
        // On: wanted chats the rule never placed (or that left and came back), in the next free places.
        let page = f.get("pg").cloned();
        let same_page = |it: &Value| it.get("pg") == page.as_ref();
        let mut taken: Vec<[f64; 4]> = items.iter().filter(|it| same_page(it) && it["t"] != "frame" && it["t"] != "stroke")
            .filter_map(crate::tools::boards::rect_of).collect();
        let (fx, fy, fw) = (n(&f, "x"), n(&f, "y"), n(&f, "w"));
        let mut fh = n(&f, "h");
        let cols = (((fw - GAP) / (CARD.0 + GAP)).floor() as usize).max(1);
        let mut slot = 0usize;
        for chat in wanted.iter().filter(|c| !carded.contains(*c) && !had.contains(*c)) {
            let (x, y) = loop {
                let (x, y) = (fx + GAP + (slot % cols) as f64 * (CARD.0 + GAP), fy + GAP + (slot / cols) as f64 * (CARD.1 + GAP));
                slot += 1;
                if !taken.iter().any(|r| x < r[2] && x + CARD.0 > r[0] && y < r[3] && y + CARD.1 > r[1]) { break (x, y); }
                if slot > 4 * PER_FRAME + 400 { break (x, y); } // a frame crammed with the user's own things: below them
            };
            taken.push([x, y, x + CARD.0, y + CARD.1]);
            fh = fh.max(y + CARD.1 + GAP - fy);
            let mut card = json!({ "t": "chat", "chat": chat, "x": x, "y": y, "w": CARD.0, "h": CARD.1, "rf": fid, "rp": [x - fx, y - fy, CARD.0, CARD.1] });
            if let Some(p) = &page { card["pg"] = p.clone(); }
            items.push(card);
            changed = true;
        }
        // What the rule has placed and still wants: placed now, or taken off by hand while wanted.
        let now: Vec<Value> = wanted.iter().filter(|c| had.contains(*c) || carded.contains(*c) || items.iter().any(|it| ours(it) && it["chat"].as_str() == Some(c))).map(|c| json!(c)).collect();
        let Some(fi) = items.iter().position(|it| it["t"] == "frame" && it["id"].as_str() == Some(fid.as_str())) else { continue };
        if items[fi]["had"].as_array() != Some(&now) { items[fi]["had"] = Value::Array(now); changed = true; }
        if fh > n(&items[fi], "h") + 0.5 { items[fi]["h"] = json!(fh); changed = true; }
    }
    changed
}

/// The chats rule (`by`, `id`) wants now, most wanted first: a project's most recent top-level chats, or every chat with
/// a turn running (`running`), newest first.
pub async fn wanted(db: &SqlitePool, running: &HashSet<String>, by: &str, id: Option<&str>) -> AppResult<Vec<String>> {
    Ok(match by {
        "project" => sqlx::query_scalar(&format!("{}SELECT id FROM chats WHERE project_id = ?1 AND parent_chat_id IS NULL AND deleting_at IS NULL AND id NOT IN gone ORDER BY updated_at DESC LIMIT ?2", crate::archive::GONE))
            .bind(id.unwrap_or("")).bind(PER_FRAME as i64).fetch_all(db).await?,
        _ => {
            let mut v: Vec<(String, i64)> = vec![];
            for c in running {
                if let Some(t) = sqlx::query_scalar::<_, i64>("SELECT created_at FROM chats WHERE id = ?1").bind(c).fetch_optional(db).await? { v.push((c.clone(), t)); }
            }
            v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            v.into_iter().map(|(c, _)| c).collect()
        }
    })
}

/// Why board `id` may not fill itself with chats, if it may not: guests or another app would see them come and go.
pub async fn refused(db: &SqlitePool, id: &str) -> AppResult<Option<&'static str>> {
    if crate::remote::share::board_shared(db, id).await {
        return Ok(Some("this board is shared with guests: it can't fill itself with chats, as nothing of a chat reaches a guest"));
    }
    if sqlx::query_scalar::<_, i64>("SELECT 1 FROM joined_boards WHERE board_id = ?1").bind(id).fetch_optional(db).await?.is_some() {
        return Ok(Some("this board was joined from another app: it can't fill itself with this app's chats"));
    }
    Ok(None)
}

/// Fills board `id`'s rule frames as they should be now. Answers whether it changed.
pub async fn refill_board(db: &SqlitePool, running: &HashSet<String>, id: &str) -> AppResult<bool> {
    if refused(db, id).await?.is_some() { return Ok(false); }
    for _ in 0..6 {
        let b = boards::get(db, id).await?;
        let mut items: Vec<Value> = b.items.clone().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        let mut wants = std::collections::HashMap::new();
        for f in items.iter() {
            if let (Some((by, rid)), Some(fid)) = (rule_of(f), f["id"].as_str()) {
                wants.insert(fid.to_string(), wanted(db, running, by, rid).await?);
            }
        }
        if !refill(&mut items, &|f| f["id"].as_str().and_then(|i| wants.get(i).cloned())) { return Ok(false); }
        match boards::update(db, id, &json!({ "items": items, "baseRev": b.updated_at, "knows": ["chat", "goal"] })).await {
            Err(AppError::Conflict(_)) => continue,
            r => return r.map(|_| true),
        }
    }
    Err(AppError::Conflict(STALE.into()))
}

/// The chats with a turn running now.
pub async fn running(app: &tauri::AppHandle) -> HashSet<String> {
    use tauri::Manager;
    match app.try_state::<crate::state::AppState>() {
        Some(s) => s.active_streams.read().await.keys().cloned().collect(),
        None => HashSet::new(),
    }
}

/// Every board with a rule frame, filled as it should be now; each that changed is announced.
pub async fn refill_all(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(st) = app.try_state::<crate::state::AppState>() else { return };
    let db = st.db.clone();
    // shortcut: scans the boards' text for a rule frame on each start, finish or move; keep a list of them if boards grow to thousands.
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM boards WHERE instr(items, '\"fill\":{') > 0").fetch_all(&db).await.unwrap_or_default();
    if ids.is_empty() { return; }
    let run = running(app).await;
    for id in ids {
        match refill_board(&db, &run, &id).await {
            Ok(true) => boards::announce(app, &id, false, None),
            Ok(false) => {}
            Err(e) => tracing::warn!("refilling board {id}: {e}"),
        }
    }
}

/// A chat started, finished or moved: rule frames catch up a moment later, once for a burst of changes.
pub fn poke(app: &tauri::AppHandle) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DUE: AtomicBool = AtomicBool::new(false);
    if DUE.swap(true, Ordering::SeqCst) { return; }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        DUE.store(false, Ordering::SeqCst);
        refill_all(&app).await;
    });
}

/// A project by its id or its name (any case), for an agent that says "my thesis work".
async fn project(db: &SqlitePool, id: &str) -> AppResult<(String, String)> {
    let found: Option<(String, String)> = sqlx::query_as("SELECT id, name FROM projects WHERE id = ?1 OR lower(name) = lower(?1) ORDER BY deleting_at IS NOT NULL, id = ?1 DESC, archived_at IS NOT NULL LIMIT 1")
        .bind(id.trim()).fetch_optional(db).await?;
    match found {
        Some(p) => Ok(p),
        None => sqlx::query_as("SELECT id, name FROM projects WHERE instr(lower(name), lower(?1)) > 0 AND deleting_at IS NULL ORDER BY archived_at IS NOT NULL, updated_at DESC LIMIT 1")
            .bind(id.trim()).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("project {id}"))),
    }
}

/// A goal by its id or its title (any case).
async fn goal(db: &SqlitePool, id: &str) -> AppResult<String> {
    sqlx::query_scalar("SELECT id FROM goals WHERE id = ?1 OR (instr(lower(title), lower(?1)) > 0 AND IFNULL(lead_chat_id, '') NOT IN (SELECT value FROM json_each(?2))) ORDER BY id = ?1 DESC, updated_at DESC LIMIT 1")
        .bind(id.trim()).bind(crate::chat_lock::hidden_chats_json(db).await?).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("goal {id}")))
}

/// `POST /api/boards/:id/grid`: a frame on board `id` that fills itself by `rule` ("project" with `id`, "running", or
/// "goal" with `id`, the goal's frame), at `x`, `y` or below what is on the page. A board that already has a frame for that
/// rule keeps it and fills it. Answers {board, item, made (a frame was added)}.
pub async fn fill(db: &SqlitePool, running: &HashSet<String>, board: &str, body: &Value) -> AppResult<Value> {
    if let Some(why) = refused(db, board).await? { return Err(AppError::Invalid(why.into())); }
    let rule = body["rule"].as_str().unwrap_or("");
    let key = body["id"].as_str().filter(|s| !s.trim().is_empty());
    let (fill, name) = match rule {
        "running" => (json!({ "by": "running" }), "Running now".to_string()),
        "project" => { let (id, name) = project(db, key.ok_or_else(|| AppError::Invalid("a project frame needs the project's `id` or name".into()))?).await?; (json!({ "by": "project", "id": id }), name) }
        "goal" => {
            let g = goal(db, key.ok_or_else(|| AppError::Invalid("a goal frame needs the goal's `id` or title".into()))?).await?;
            let b = boards::get(db, board).await?;
            if let Some(it) = b.items.as_ref().and_then(Value::as_array).and_then(|a| a.iter().find(|i| i["t"] == "goal" && i["goal"] == g.as_str())).cloned() {
                return Ok(json!({ "board": b, "item": it, "made": false }));
            }
            let mut out = boards::add_goal(db, board, &g, body).await?;
            out["made"] = json!(true);
            return Ok(out);
        }
        other => return Err(AppError::Invalid(format!("rule {other:?} is not project, goal or running"))),
    };
    let mut made = false;
    for _ in 0..6 {
        let b = boards::get(db, board).await?;
        let ids = crate::tools::boards::page_ids(&b.pages);
        let mut all: Vec<Value> = b.items.clone().and_then(|v| v.as_array().cloned()).unwrap_or_default();
        if all.iter().any(|i| i["t"] == "frame" && i["fill"] == fill) { break; }
        let page = body["page"].as_u64().map_or(0, |p| p.saturating_sub(1) as usize).min(ids.len().saturating_sub(1));
        let here: Vec<Value> = all.iter().filter(|i| crate::tools::boards::page_of(i, &ids) == page).cloned().collect();
        let (x, y) = match (body["x"].as_f64().filter(|v| v.is_finite()), body["y"].as_f64().filter(|v| v.is_finite())) {
            (Some(x), Some(y)) => (x, y),
            _ => crate::tools::boards::extent(&here).map_or((40.0, 40.0), |e| (e[0], e[3] + 80.0)),
        };
        let w = body["w"].as_f64().filter(|v| v.is_finite() && *v >= CARD.0 + 2.0 * GAP && *v <= 20_000.0).unwrap_or(COLUMN_W);
        let h = body["h"].as_f64().filter(|v| v.is_finite() && *v >= CARD.1 + 2.0 * GAP && *v <= 20_000.0).unwrap_or(CARD.1 + 2.0 * GAP);
        let mut item = json!({ "t": "frame", "id": format!("g{}", crate::tools::boards::new_id()), "x": x, "y": y, "w": w, "h": h, "s": name, "fill": fill, "had": [] });
        crate::tools::boards::tag_page(std::slice::from_mut(&mut item), &ids, page);
        all.push(item);
        match boards::update(db, board, &json!({ "items": all, "baseRev": b.updated_at, "knows": ["chat", "goal"] })).await {
            Err(AppError::Conflict(_)) => continue,
            r => { r?; made = true; break; }
        }
    }
    refill_board(db, running, board).await?;
    let b = boards::get(db, board).await?;
    let item = b.items.as_ref().and_then(Value::as_array).and_then(|a| a.iter().find(|i| i["t"] == "frame" && i["fill"] == fill)).cloned().ok_or_else(|| AppError::Conflict(STALE.into()))?;
    Ok(json!({ "board": b, "item": item, "made": made }))
}

/// The title The Grid's board goes by; making it again tops up the one there is.
pub const TITLE: &str = "The Grid";

/// `POST /api/boards/grid`: The Grid, one board with a frame for what is running now, one for each goal under way, and one
/// for each project with chats (the 12 most recent). Made once; asked again, it adds the frames that are missing. Answers
/// {board, made}.
pub async fn make(db: &SqlitePool, running: &HashSet<String>) -> AppResult<Value> {
    let found: Option<String> = sqlx::query_scalar("SELECT id FROM boards WHERE title = ?1 AND id NOT IN (SELECT board_id FROM joined_boards) ORDER BY updated_at DESC LIMIT 1")
        .bind(TITLE).fetch_optional(db).await?;
    let (id, made) = match found {
        Some(id) => (id, false),
        None => (boards::create(db, &json!({ "title": TITLE })).await?.id, true),
    };
    if let Some(why) = refused(db, &id).await? { return Err(AppError::Invalid(why.into())); }
    let goals: Vec<String> = sqlx::query_scalar("SELECT id FROM goals WHERE status IN ('planning', 'running', 'paused', 'capped') AND IFNULL(lead_chat_id, '') NOT IN (SELECT value FROM json_each(?1)) ORDER BY updated_at DESC LIMIT 6")
        .bind(crate::chat_lock::hidden_chats_json(db).await?).fetch_all(db).await?;
    let projects: Vec<String> = sqlx::query_scalar(
        "SELECT p.id FROM projects p JOIN chats c ON c.project_id = p.id WHERE p.archived_at IS NULL AND p.deleting_at IS NULL AND c.archived_at IS NULL AND c.deleting_at IS NULL GROUP BY p.id ORDER BY MAX(c.updated_at) DESC LIMIT 12").fetch_all(db).await?;
    // Goals along the top (their frames are a fixed height); then a row of columns that grow downwards: running now, then projects.
    let before = boards::get(db, &id).await?.items.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    // Asked again with the columns there: new goals go above them, never over them.
    let top = before.iter().filter(|i| rule_of(i).is_some()).map(|i| n(i, "y")).reduce(f64::min);
    let goal_y = top.map_or(40.0, |t| t - crate::commands::boards::goal_size(4).1 - 120.0);
    let mut x: f64 = before.iter().filter(|i| i["t"] == "goal").map(|i| n(i, "x") + n(i, "w") + 80.0).fold(40.0, f64::max);
    let mut goal_h: f64 = 0.0;
    for g in &goals {
        let out = fill(db, running, &id, &json!({ "rule": "goal", "id": g, "x": x, "y": goal_y })).await?;
        if out["made"] == true { x = x.max(n(&out["item"], "x") + n(&out["item"], "w") + 80.0); }
        goal_h = goal_h.max(n(&out["item"], "h"));
    }
    let y = top.unwrap_or(if goal_h > 0.0 { 40.0 + goal_h + 120.0 } else { 40.0 });
    let b = boards::get(db, &id).await?;
    let all = b.items.clone().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    // A new column goes right of the columns there are, so asking again never covers one.
    let mut x = all.iter().filter(|i| rule_of(i).is_some()).map(|i| n(i, "x") + n(i, "w") + 60.0).fold(40.0, f64::max);
    for (rule, key) in std::iter::once(("running", None)).chain(projects.iter().map(|p| ("project", Some(p.as_str())))) {
        let fill_v = match key { Some(p) => json!({ "by": "project", "id": p }), None => json!({ "by": "running" }) };
        if all.iter().any(|i| i["t"] == "frame" && i["fill"] == fill_v) { continue; }
        fill(db, running, &id, &json!({ "rule": rule, "id": key, "x": x, "y": y })).await?;
        x += COLUMN_W + 60.0;
    }
    // Its widgets (step 7): what needs you and today's spend, in a column left of the rest. Asked again, the ones there stay.
    let all = boards::get(db, &id).await?.items.and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let ours = |i: &&Value| i["t"] == "widget" && (i["kind"] == "needs" || i["kind"] == "spend");
    let wx = all.iter().find(ours).map(|i| n(i, "x")).unwrap_or_else(|| crate::tools::boards::extent(&all).map_or(40.0, |e| e[0]) - 380.0 - 80.0);
    let mut wy = 40.0;
    for kind in ["needs", "spend"] {
        let h = boards::WIDGETS.iter().find(|(k, _)| *k == kind).map_or(300.0, |(_, s)| s.1);
        if !all.iter().any(|i| i["t"] == "widget" && i["kind"] == kind) {
            boards::add_widget(db, &id, kind, &Value::Null, &json!({ "x": wx, "y": wy, "w": 380.0 })).await?;
        }
        wy += h + 40.0;
    }
    Ok(json!({ "board": boards::get(db, &id).await?, "made": made }))
}

/// The agent's `board_fill`: a frame that fills itself on a board, or The Grid. Never from a chat guests take part in or a
/// shared board's chat, and never onto a board guests or another app see (`refused`): nothing of a chat reaches a guest.
/// Answers the tool's result and the board to announce.
pub async fn tool(args: &Value, db: &SqlitePool, running: &HashSet<String>, chat_id: &str) -> AppResult<(String, Option<String>)> {
    let err = |m: &str| Ok((json!({ "error": m }).to_string(), None));
    if crate::remote::share::is_shared(db, chat_id).await || crate::remote::share::room_board(db, chat_id).await.is_some() {
        return err("a chat shared with guests can't put chats on a board: nothing of a chat reaches a guest");
    }
    let rule = args["rule"].as_str().unwrap_or("");
    let board = args["board_id"].as_str().filter(|b| !b.trim().is_empty());
    if let Some(why) = match board { Some(b) if rule != "grid" => refused(db, b).await?, _ => None } { return err(why); }
    let out = if rule == "grid" {
        make(db, running).await
    } else if !matches!(rule, "project" | "running" | "goal") {
        return err("rule is project, running, goal or grid");
    } else {
        let board = match board {
            Some(b) => b.to_string(),
            None => {
                // What it is to show is looked up before there is a board to show it on.
                let known = match (rule, args["id"].as_str().filter(|s| !s.trim().is_empty())) {
                    ("running", _) => Ok(()),
                    ("project", Some(id)) => project(db, id).await.map(drop),
                    (_, Some(id)) => goal(db, id).await.map(drop),
                    _ => Err(AppError::Invalid(format!("a {rule} frame needs the {rule}'s `id` or name"))),
                };
                match known {
                    Err(AppError::Invalid(m) | AppError::NotFound(m)) => return err(&m),
                    r => r?,
                }
                let title = args["title"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or(if rule == "running" { "Running now" } else { "Board" });
                boards::create(db, &json!({ "title": title })).await?.id
            }
        };
        fill(db, running, &board, &json!({ "rule": rule, "id": args["id"] })).await
    };
    let out = match out {
        Ok(v) => v,
        Err(AppError::Invalid(m) | AppError::NotFound(m)) => return err(&m),
        Err(e) => return Err(e),
    };
    let id = out["board"]["id"].as_str().unwrap_or("").to_string();
    let items = out["board"]["items"].as_array().cloned().unwrap_or_default();
    let frames: Vec<String> = items.iter().filter(|i| rule_of(i).is_some() || i["t"] == "goal")
        .map(|i| if i["t"] == "goal" { "a goal".to_string() } else { format!("\"{}\" ({} cards)", i["s"].as_str().unwrap_or(""), items.iter().filter(|c| c["rf"] == i["id"]).count()) }).collect();
    // Which chats the cards show stays on the board: board_read names them for the user's own agents.
    let res = json!({ "board_id": id, "title": out["board"]["title"], "frames": frames, "note": "The frames keep themselves filled as chats start, finish or move." });
    Ok((res.to_string(), Some(id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Value { json!({ "t": "frame", "id": "gf", "x": 0, "y": 0, "w": COLUMN_W, "h": 368, "s": "Running now", "fill": { "by": "running" }, "had": [] }) }
    fn cards(items: &[Value]) -> Vec<String> { items.iter().filter(|i| i["t"] == "chat").map(|i| i["chat"].as_str().unwrap().to_string()).collect() }
    fn want(list: &[&str]) -> impl Fn(&Value) -> Option<Vec<String>> { let v: Vec<String> = list.iter().map(|s| s.to_string()).collect(); move |_| Some(v.clone()) }

    #[test]
    fn a_frame_fills_by_its_rule_and_new_chats_take_the_next_free_place_without_moving_the_rest() {
        let mut items = vec![frame()];
        assert!(refill(&mut items, &want(&["a", "b"])));
        assert_eq!(cards(&items), ["a", "b"]);
        let (ax, bx) = (items[1]["x"].as_f64().unwrap(), items[2]["x"].as_f64().unwrap());
        assert!(bx > ax, "side by side");
        assert!(!refill(&mut items, &want(&["a", "b"])), "nothing to do: nothing saved");
        // a finishes: its card goes, b stays where it was, and c takes a's place.
        assert!(refill(&mut items, &want(&["b", "c"])));
        assert_eq!(cards(&items), ["b", "c"]);
        assert_eq!(items[1]["x"].as_f64().unwrap(), bx, "b didn't move");
        assert_eq!(items[2]["x"].as_f64().unwrap(), ax, "c took the free place");
        // Three more: the frame grows downwards to hold them.
        let h = items[0]["h"].as_f64().unwrap();
        assert!(refill(&mut items, &want(&["b", "c", "d", "e"])));
        assert!(items[0]["h"].as_f64().unwrap() > h);
        let inside = |i: &Value| i["y"].as_f64().unwrap() + i["h"].as_f64().unwrap() <= items[0]["h"].as_f64().unwrap();
        assert!(items.iter().filter(|i| i["t"] == "chat").all(inside));
    }

    #[test]
    fn cards_moved_or_taken_off_by_hand_stay_as_the_user_left_them() {
        let mut items = vec![frame(), json!({ "t": "note", "x": 24, "y": 24, "w": 170, "h": 90, "s": "mine", "bg": "#fff" })];
        refill(&mut items, &want(&["a", "b"]));
        assert!(items.iter().filter(|i| i["t"] == "chat").all(|c| c["x"].as_f64().unwrap() > 200.0 || c["y"].as_f64().unwrap() > 120.0), "the user's note isn't covered");
        // The user drags a's card out of the frame, and deletes b's.
        let a = items.iter().position(|i| i["chat"] == "a").unwrap();
        items[a]["x"] = json!(3000);
        items.retain(|i| i["chat"] != "b");
        // Both finish, then run again: a's card stays where the user put it, b isn't put back while it still runs.
        assert!(!refill(&mut items, &want(&["a", "b"])), "the rule leaves the user's changes");
        assert!(refill(&mut items, &want(&[])));
        assert_eq!(cards(&items), ["a"], "a hand-moved card stays when its chat stops matching");
        assert_eq!(items.iter().find(|i| i["chat"] == "a").unwrap()["x"], 3000);
        assert!(refill(&mut items, &want(&["a", "b"])));
        assert_eq!(cards(&items), ["a", "b"], "b runs again after it stopped: back in the frame; a still the user's one card");
        // Dragging the frame carries its cards: they stay the rule's.
        for i in items.iter_mut() { if i["t"] == "frame" || i["chat"] == "b" { i["x"] = json!(i["x"].as_f64().unwrap() + 500.0); } }
        assert!(refill(&mut items, &want(&["a"])));
        assert_eq!(cards(&items), ["a"], "b's card went with the rule, though the frame moved");
    }

    #[test]
    fn only_frames_with_a_rule_fill_and_a_copy_of_one_fills_once() {
        let mut items = vec![json!({ "t": "frame", "id": "x", "x": 0, "y": 0, "w": 900, "h": 400, "rule": "grid" }), frame(), frame()];
        refill(&mut items, &want(&["a"]));
        assert_eq!(cards(&items), ["a"]);
        assert_eq!(rule_of(&json!({ "t": "frame", "fill": { "by": "project" } })), None, "a project rule needs its project");
    }

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, name) in [("p1", "Thesis"), ("p2", "House")] {
            sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, ?2, 0, 0)").bind(id).bind(name).execute(&db).await.unwrap();
        }
        for (id, p, t) in [("t1", Some("p1"), 1), ("t2", Some("p1"), 2), ("h1", Some("p2"), 3), ("free", None, 4)] {
            sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES (?1, ?1, ?2, ?3, ?3)").bind(id).bind(p).bind(t).execute(&db).await.unwrap();
        }
        db
    }

    fn on(b: &Value) -> Vec<String> { let mut v = cards(b["items"].as_array().unwrap()); v.sort(); v }

    #[tokio::test]
    async fn a_project_frame_holds_its_chats_and_keeps_up_as_they_move_and_run() {
        let db = db().await;
        let b = boards::create(&db, &json!({ "title": "Mine" })).await.unwrap().id;
        let none = HashSet::new();
        let out = fill(&db, &none, &b, &json!({ "rule": "project", "id": "thesis" })).await.unwrap();
        assert_eq!(out["item"]["s"], "Thesis", "found by its name");
        assert_eq!(on(&out["board"]), ["t1", "t2"]);
        let again = fill(&db, &none, &b, &json!({ "rule": "project", "id": "p1" })).await.unwrap();
        assert_eq!(again["made"], false, "one frame per rule on a board");
        // A chat moves into the project: it joins the frame.
        sqlx::query("UPDATE chats SET project_id = 'p1' WHERE id = 'free'").execute(&db).await.unwrap();
        assert!(refill_board(&db, &none, &b).await.unwrap());
        // And "running now" follows the turns.
        fill(&db, &["h1".to_string()].into(), &b, &json!({ "rule": "running" })).await.unwrap();
        let now = boards::get(&db, &b).await.unwrap();
        assert_eq!(on(&json!({ "items": now.items })), ["free", "h1", "t1", "t2"]);
        assert!(refill_board(&db, &none, &b).await.unwrap(), "h1 finished");
        assert_eq!(on(&json!({ "items": boards::get(&db, &b).await.unwrap().items })), ["free", "t1", "t2"]);
        assert!(fill(&db, &none, &b, &json!({ "rule": "project", "id": "nothing like it" })).await.is_err());
        // Of two by one name, the one that isn't archived, though the other changed last; by its id any.
        sqlx::query("INSERT INTO projects (id, name, archived_at, created_at, updated_at) VALUES ('p3', 'Thesis', 9, 0, 9)").execute(&db).await.unwrap();
        assert_eq!(project(&db, "thesis").await.unwrap().0, "p1");
        assert_eq!(project(&db, "p3").await.unwrap().0, "p3");
        assert!(fill(&db, &none, &b, &json!({ "rule": "everything" })).await.is_err());
    }

    #[tokio::test]
    async fn the_grid_has_a_frame_for_running_and_each_project_and_asked_again_adds_only_what_is_missing() {
        let db = db().await;
        let out = make(&db, &["free".to_string()].into()).await.unwrap();
        assert_eq!((out["made"].as_bool(), out["board"]["title"].as_str()), (Some(true), Some(TITLE)));
        let names: Vec<&str> = out["board"]["items"].as_array().unwrap().iter().filter(|i| rule_of(i).is_some()).filter_map(|i| i["s"].as_str()).collect();
        assert_eq!(names, ["Running now", "House", "Thesis"], "running first, then the projects, most recent first");
        assert_eq!(on(&out["board"]), ["free", "h1", "t1", "t2"]);
        let again = make(&db, &HashSet::new()).await.unwrap();
        assert_eq!(again["made"], false);
        assert_eq!(again["board"]["id"], out["board"]["id"]);
        assert_eq!(again["board"]["items"].as_array().unwrap().iter().filter(|i| rule_of(i).is_some()).count(), 3);
        // A goal under way has its frame, but not while its lead chat is locked: the board would tell of it.
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, lead_chat_id, created_at, updated_at) VALUES ('g-open', 'Open', '', '', '', '', 'running', 'free', 0, 0), ('g-shut', 'Shut', '', '', '', '', 'running', 'gl', 0, 1)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES ('gl', 'x', 'app', 0, 0)").execute(&db).await.unwrap();
        let goals: Vec<Value> = make(&db, &HashSet::new()).await.unwrap()["board"]["items"].as_array().unwrap().iter().filter(|i| i["t"] == "goal").map(|i| i["goal"].clone()).collect();
        assert_eq!(goals, ["g-open"]);
        let again = make(&db, &HashSet::new()).await.unwrap();
        // With what needs you and today's spend, left of the frames, once.
        let widgets: Vec<&Value> = again["board"]["items"].as_array().unwrap().iter().filter(|i| i["t"] == "widget").collect();
        assert_eq!(widgets.iter().map(|w| w["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["needs", "spend"]);
        let frames_x = out["board"]["items"].as_array().unwrap().iter().filter(|i| i["t"] != "widget").map(|i| n(i, "x")).fold(f64::MAX, f64::min);
        assert!(widgets.iter().all(|w| n(w, "x") + n(w, "w") < frames_x), "never over a frame");
        // The agent's tool makes the same, and never starts a chat to do it.
        let chats: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats").fetch_one(&db).await.unwrap();
        let (res, board) = tool(&json!({ "rule": "project", "id": "house", "title": "House work" }), &db, &HashSet::new(), "free").await.unwrap();
        assert!(res.contains("House work") && res.contains("(1 cards)"), "{res}");
        assert!(board.is_some());
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM chats").fetch_one(&db).await.unwrap(), chats);
    }

    #[tokio::test]
    async fn a_frame_that_cannot_be_made_leaves_no_board_behind() {
        let db = db().await;
        for args in [json!({ "rule": "project", "id": "nothing like it" }), json!({ "rule": "project" }), json!({ "rule": "goal", "id": "no such goal" })] {
            let (res, board) = tool(&args, &db, &HashSet::new(), "free").await.unwrap();
            assert!(res.contains("error") && board.is_none(), "{res}");
        }
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM boards").fetch_one(&db).await.unwrap(), 0);
    }
}
