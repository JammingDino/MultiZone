//! Goal templates (docs/designs/goals-p4-learning.md, step 4): a saved New-goal form plus a starting plan, with
//! `{{blanks}}` filled in when it is used. Five are built in (code, read-only); the rest are the user's, in `goal_templates`.

use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::goals::GoalInput;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub finish_line: Option<String>,
    pub test_command: Option<String>,
    pub cap_usd: Option<f64>,
    pub checkin_minutes: Option<i64>,
    pub max_workers: Option<i64>,
    pub lead_zone_id: Option<String>,
    pub worker_zone_id: Option<String>,
    pub worker_model: Option<String>,
    pub folder: Option<String>,
    /// JSON array of `{title, detail?}`.
    pub items: String,
    pub builtin: bool,
    pub uses: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

fn bad(m: &str) -> AppError {
    AppError::Invalid(m.to_string())
}

/// (id, name, kind, description, finish line, test command, items)
type Built = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static [(&'static str, &'static str)]);
const BUILTIN: &[Built] = &[
    ("builtin:fix-tests", "Fix the failing tests", "code", "Find why the tests fail and fix the code (not the tests) until they all pass.", "The whole test suite passes and nothing was deleted or skipped to get there.", "",
        &[("Run the tests and list what fails", "Group the failures by cause."), ("Fix each cause in the code", "Change the tests only when the test itself is wrong, and say so."), ("Run the whole suite again", "Everything passes; note anything flaky.")]),
    ("builtin:feature", "Add a feature with tests", "code", "Add the feature below, with tests that cover it, in the style the code already has.", "The feature works as described, has tests, and the existing tests still pass.", "",
        &[("Read the code around the feature and plan the change", ""), ("Build the feature", "Keep the change small and in the existing style."), ("Write tests for it", "Cover the normal case and the edges."), ("Run everything and tidy up", "")]),
    ("builtin:tidy", "Tidy up and update dependencies", "code", "Update the dependencies one at a time, fix what breaks, and remove dead code and unused imports.", "Dependencies are current, the build and tests pass, and no behaviour changed.", "",
        &[("List outdated dependencies", "Say which are safe to update and which are big jumps."), ("Update them one by one", "Build and test after each; revert one that breaks and note why."), ("Remove dead code and unused imports", "")]),
    ("builtin:research", "Research and shortlist {{thing}}", "general", "Research {{thing}}: find the real options, compare them on what matters, and shortlist the best three with reasons.", "A board with the shortlist of three, a comparison, and the sources for each claim.", "",
        &[("Work out what matters when choosing {{thing}}", "A short list of criteria."), ("Find and read the main options", "Note the source for every claim."), ("Compare them and shortlist three", "A table, then a clear pick and why.")]),
    ("builtin:draft", "Write a draft of {{doc}}", "general", "Write a first draft of {{doc}}: plain, well ordered, and ready for the user to edit.", "A complete draft of {{doc}} on the board, with a short list of what to check or decide.", "",
        &[("Outline {{doc}}", "Who it is for, the points in order."), ("Write the draft", "Plain words; mark anything unknown with [check]."), ("Read it back and fix it", "Cut padding; list open questions.")]),
];

fn builtin(b: &Built) -> Template {
    let items: Vec<Value> = b.6.iter().map(|(t, d)| json!({ "title": t, "detail": d })).collect();
    Template {
        id: b.0.into(), name: b.1.into(), kind: b.2.into(), description: b.3.into(), finish_line: Some(b.4.into()), test_command: Some(b.5.to_string()).filter(|s| !s.is_empty()),
        cap_usd: None, checkin_minutes: None, max_workers: None, lead_zone_id: None, worker_zone_id: None, worker_model: None, folder: None,
        items: Value::Array(items).to_string(), builtin: true, uses: 0, created_at: 0, updated_at: 0,
    }
}

/// Every `{{name}}` in the text a template fills in, in order.
pub fn blanks(t: &Template) -> Vec<String> {
    crate::runs::placeholders(&texts(t).join("\n"))
}

fn texts(t: &Template) -> Vec<String> {
    let mut v = vec![t.name.clone(), t.description.clone(), t.finish_line.clone().unwrap_or_default()];
    for it in items_of(t) {
        v.extend(["title", "detail"].iter().filter_map(|k| it.get(*k).and_then(Value::as_str).map(String::from)));
    }
    v
}

fn items_of(t: &Template) -> Vec<Value> {
    serde_json::from_str(&t.items).unwrap_or_default()
}

/// A template as the API shows it: items as an array, its blanks, and (for a used one) what its goals cost.
pub async fn view(db: &SqlitePool, t: &Template) -> Value {
    let mut v = serde_json::to_value(t).unwrap_or_default();
    v["items"] = Value::Array(items_of(t));
    v["blanks"] = json!(blanks(t));
    let uses: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM goals WHERE template_id = ?1").bind(&t.id).fetch_one(db).await.unwrap_or(0);
    v["uses"] = json!(uses);
    // What the finished goals made from it cost and took: the range, once two have finished.
    let done: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT COALESCE((SELECT SUM(cost_micros) FROM goal_items WHERE goal_id = g.id), 0), g.updated_at - g.created_at
           FROM goals g WHERE g.template_id = ?1 AND g.status = 'done' ORDER BY g.updated_at DESC LIMIT 10",
    )
    .bind(&t.id)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    if done.len() >= 2 {
        let range = |f: fn(&(i64, i64)) -> i64| (done.iter().map(f).min().unwrap_or(0), done.iter().map(f).max().unwrap_or(0));
        let (c, m) = (range(|d| d.0), range(|d| d.1));
        v["history"] = json!({ "finished": done.len(), "lowUsd": c.0 as f64 / 1e6, "highUsd": c.1 as f64 / 1e6, "lowMs": m.0, "highMs": m.1 });
    }
    v
}

pub async fn list(db: &SqlitePool) -> AppResult<Vec<Template>> {
    let mut all: Vec<Template> = BUILTIN.iter().map(builtin).collect();
    all.extend(sqlx::query_as::<_, Template>("SELECT * FROM goal_templates ORDER BY name COLLATE NOCASE").fetch_all(db).await?);
    Ok(all)
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Template> {
    if let Some(b) = BUILTIN.iter().find(|b| b.0 == id) {
        return Ok(builtin(b));
    }
    sqlx::query_as::<_, Template>("SELECT * FROM goal_templates WHERE id = ?1").bind(id).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("goal template {id}")))
}

/// Check a template and tidy its items to `[{title, detail}]`.
fn check(t: &mut Template) -> AppResult<()> {
    t.name = t.name.trim().to_string();
    if t.name.is_empty() {
        return Err(bad("give the template a name"));
    }
    if !matches!(t.kind.as_str(), "code" | "general") {
        return Err(bad("`kind` is code or general"));
    }
    if t.description.trim().is_empty() {
        return Err(bad("`description`: say what the goal is"));
    }
    if t.cap_usd.is_some_and(|c| !(c.is_finite() && c > 0.0)) {
        return Err(bad("`capUsd` must be more than 0, or left out for no cap"));
    }
    let raw: Vec<Value> = serde_json::from_str(&t.items).map_err(|_| bad("`items` is a list of {title, detail?}"))?;
    let tidy: Vec<Value> = raw
        .iter()
        .filter_map(|v| {
            let title = v.get("title").or_else(|| v.get("step")).and_then(Value::as_str).or_else(|| v.as_str())?.trim();
            let detail = v.get("detail").and_then(Value::as_str).unwrap_or("").trim();
            (!title.is_empty()).then(|| json!({ "title": title, "detail": detail }))
        })
        .collect();
    if tidy.len() != raw.len() {
        return Err(bad("every item needs a `title`"));
    }
    t.items = Value::Array(tidy).to_string();
    Ok(())
}

async fn write(db: &SqlitePool, t: &Template, new: bool) -> AppResult<()> {
    let sql = if new {
        "INSERT INTO goal_templates (name, kind, description, finish_line, test_command, cap_usd, checkin_minutes, max_workers, lead_zone_id, worker_zone_id, worker_model, folder, items, builtin, uses, created_at, updated_at, id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 0, 0, ?14, ?14, ?15)"
    } else {
        "UPDATE goal_templates SET name=?1, kind=?2, description=?3, finish_line=?4, test_command=?5, cap_usd=?6, checkin_minutes=?7, max_workers=?8, lead_zone_id=?9, worker_zone_id=?10, worker_model=?11, folder=?12, items=?13, updated_at=?14 WHERE id=?15"
    };
    sqlx::query(sql)
        .bind(&t.name).bind(&t.kind).bind(&t.description).bind(&t.finish_line).bind(&t.test_command).bind(t.cap_usd).bind(t.checkin_minutes).bind(t.max_workers)
        .bind(&t.lead_zone_id).bind(&t.worker_zone_id).bind(&t.worker_model).bind(&t.folder).bind(&t.items).bind(now_ts()).bind(&t.id)
        .execute(db)
        .await?;
    Ok(())
}

/// Overlay the body's fields on a template (camelCase, `items` as an array).
fn overlay(base: &Template, body: &Value) -> AppResult<Template> {
    let mut v = serde_json::to_value(base)?;
    v["items"] = Value::Array(items_of(base));
    for (k, val) in body.as_object().into_iter().flatten() {
        if !matches!(k.as_str(), "id" | "builtin" | "uses" | "createdAt" | "updatedAt" | "blanks" | "history") {
            v[k] = val.clone();
        }
    }
    let items = v["items"].to_string();
    v["items"] = Value::String(items);
    let mut t: Template = serde_json::from_value(v).map_err(|e| bad(&format!("not a template: {e}")))?;
    check(&mut t)?;
    Ok(t)
}

/// `POST /api/goal-templates`: a new template from `{name, description, ...}`. `from` copies a built-in or another one first.
pub async fn create(db: &SqlitePool, body: &Value) -> AppResult<Template> {
    let base = match body.get("from").and_then(Value::as_str) {
        Some(id) => get(db, id).await?,
        None => Template { id: String::new(), name: String::new(), kind: "code".into(), description: String::new(), finish_line: None, test_command: None, cap_usd: None, checkin_minutes: None, max_workers: None, lead_zone_id: None, worker_zone_id: None, worker_model: None, folder: None, items: "[]".into(), builtin: false, uses: 0, created_at: 0, updated_at: 0 },
    };
    let mut t = overlay(&base, body)?;
    t.id = new_id();
    t.builtin = false;
    write(db, &t, true).await?;
    get(db, &t.id).await
}

pub async fn update(db: &SqlitePool, id: &str, body: &Value) -> AppResult<Template> {
    let old = get(db, id).await?;
    if old.builtin {
        return Err(bad("a built-in template can't be changed; copy it (POST /api/goal-templates with {from: id}) and change the copy"));
    }
    let mut t = overlay(&old, body)?;
    t.id = old.id;
    write(db, &t, false).await?;
    get(db, id).await
}

pub async fn delete(db: &SqlitePool, id: &str) -> AppResult<()> {
    if get(db, id).await?.builtin {
        return Err(bad("a built-in template can't be deleted"));
    }
    sqlx::query("DELETE FROM goal_templates WHERE id = ?1").bind(id).execute(db).await?;
    Ok(())
}

/// `POST /api/goals/:id/template`: keep a goal's form and the plan's item titles (no results, branches or chats).
pub async fn save_goal(db: &SqlitePool, goal_id: &str, name: &str, keep_folder: bool) -> AppResult<Template> {
    crate::chat_lock::results::ensure_goal_open(db, goal_id).await?;
    let g = crate::goals::get(db, goal_id).await?;
    let items: Vec<Value> = crate::goals::items(db, goal_id).await?.iter().map(|i| json!({ "title": i.title, "detail": i.detail })).collect();
    let body = json!({
        "name": name, "kind": g.kind, "description": g.description, "finishLine": g.finish_line, "testCommand": g.test_command, "capUsd": g.cap_usd,
        "checkinMinutes": g.checkin_minutes, "maxWorkers": g.max_workers, "leadZoneId": g.lead_zone_id, "workerZoneId": g.worker_zone_id, "workerModel": g.worker_model,
        "folder": keep_folder.then_some(g.folder).filter(|f| !f.is_empty()), "items": items,
    });
    create(db, &body).await
}

/// Fill a goal's form from a template: what the caller gave wins; `{{blanks}}` come from `params` and every one must have a value.
/// Returns the plan items to start from.
pub fn apply(input: &mut GoalInput, t: &Template, params: &Value) -> AppResult<Vec<Value>> {
    let missing: Vec<String> = blanks(t).into_iter().filter(|b| params.get(b).and_then(Value::as_str).map_or(true, |s| s.trim().is_empty()) && params.get(b).map_or(true, |v| !v.is_number())).collect();
    if !missing.is_empty() {
        return Err(bad(&format!("fill in the blanks of this template (`params`): {}", missing.join(", "))));
    }
    let fill = |s: &str| crate::runs::render(s, &[], params);
    let empty = |s: &Option<String>| s.as_deref().map_or(true, |s| s.trim().is_empty());
    if input.description.trim().is_empty() {
        input.description = fill(&t.description);
    }
    if empty(&input.finish_line) { input.finish_line = t.finish_line.as_deref().map(fill); }
    if empty(&input.title) { input.title = Some(fill(&t.name)); }
    if input.folder.trim().is_empty() { input.folder = t.folder.clone().unwrap_or_default(); }
    if empty(&input.kind) { input.kind = Some(t.kind.clone()); }
    if empty(&input.test_command) { input.test_command = t.test_command.clone(); }
    if empty(&input.lead_zone_id) { input.lead_zone_id = t.lead_zone_id.clone(); }
    if empty(&input.worker_zone_id) { input.worker_zone_id = t.worker_zone_id.clone(); }
    if empty(&input.worker_model) { input.worker_model = t.worker_model.clone(); }
    input.cap_usd = input.cap_usd.or(t.cap_usd);
    input.checkin_minutes = input.checkin_minutes.or(t.checkin_minutes);
    input.max_workers = input.max_workers.or(t.max_workers);
    Ok(items_of(t).iter().map(|i| json!({ "step": fill(i["title"].as_str().unwrap_or("")), "detail": fill(i["detail"].as_str().unwrap_or("")) })).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    #[test]
    fn built_ins_are_five_and_their_blanks_are_found() {
        let all: Vec<Template> = BUILTIN.iter().map(builtin).collect();
        assert_eq!(all.len(), 5);
        assert!(all.iter().all(|t| t.builtin && !t.items_empty()));
        assert_eq!(blanks(&all[3]), vec!["thing"]);
        assert_eq!(blanks(&all[4]), vec!["doc"]);
        assert!(blanks(&all[0]).is_empty());
    }

    impl Template {
        fn items_empty(&self) -> bool { items_of(self).is_empty() }
    }

    #[test]
    fn blanks_are_filled_everywhere_and_must_all_have_a_value() {
        let t = builtin(&BUILTIN[3]);
        let mut input = GoalInput::default();
        let e = apply(&mut input, &t, &json!({})).unwrap_err().to_string();
        assert!(e.contains("thing"), "{e}");
        assert!(apply(&mut input, &t, &json!({ "thing": "  " })).is_err());
        let plan = apply(&mut input, &t, &json!({ "thing": "standing desks" })).unwrap();
        assert!(input.description.contains("standing desks") && !input.description.contains("{{"));
        assert_eq!(input.title.as_deref(), Some("Research and shortlist standing desks"));
        assert_eq!(input.kind.as_deref(), Some("general"));
        assert_eq!(plan.len(), 3);
        assert!(plan[0]["step"].as_str().unwrap().contains("standing desks"));
    }

    #[test]
    fn what_the_caller_gives_beside_a_template_wins() {
        let t = builtin(&BUILTIN[0]);
        let mut input = GoalInput { description: "mine".into(), cap_usd: Some(2.0), kind: Some("code".into()), ..Default::default() };
        apply(&mut input, &t, &json!({})).unwrap();
        assert_eq!((input.description.as_str(), input.cap_usd), ("mine", Some(2.0)));
        assert!(input.finish_line.is_some(), "an empty field comes from the template");
    }

    /// Braces in a goal's own words become a blank of its template: asked for, never left empty without a word.
    #[tokio::test]
    async fn braces_in_a_saved_goal_are_asked_for_or_kept() {
        let db = db().await;
        let t = create(&db, &json!({ "name": "Mine", "description": "Show {{x}} and {{}}", "items": [{ "title": "t {{ x }}" }] })).await.unwrap();
        assert!(apply(&mut GoalInput::default(), &t, &json!({})).unwrap_err().to_string().contains(": x"));
        let mut input = GoalInput::default();
        let plan = apply(&mut input, &t, &json!({ "x": "{{x}}" })).unwrap();
        assert_eq!((input.description.as_str(), &plan[0]["step"]), ("Show {{x}} and {{}}", &json!("t {{x}}")));
    }

    #[tokio::test]
    async fn make_change_copy_and_delete() {
        let db = db().await;
        assert_eq!(list(&db).await.unwrap().len(), 5);
        assert!(create(&db, &json!({ "name": "x" })).await.is_err(), "needs a description");
        let t = create(&db, &json!({ "name": "Mine", "description": "do {{x}}", "kind": "general", "items": [{ "title": "one" }, "two"], "capUsd": 3 })).await.unwrap();
        assert_eq!((blanks(&t), t.cap_usd, items_of(&t).len()), (vec!["x".to_string()], Some(3.0), 2));
        let t = update(&db, &t.id, &json!({ "name": "Renamed", "capUsd": null })).await.unwrap();
        assert_eq!((t.name.as_str(), t.cap_usd), ("Renamed", None));
        assert!(update(&db, "builtin:tidy", &json!({ "name": "z" })).await.is_err());
        assert!(delete(&db, "builtin:tidy").await.is_err());
        let copy = create(&db, &json!({ "from": "builtin:tidy", "name": "My tidy" })).await.unwrap();
        assert!(!copy.builtin && items_of(&copy).len() == 3);
        assert_eq!(list(&db).await.unwrap().len(), 7);
        delete(&db, &copy.id).await.unwrap();
        assert!(get(&db, &copy.id).await.is_err());
    }

    #[tokio::test]
    async fn a_template_change_is_logged_for_the_phone() {
        let db = db().await;
        let t = create(&db, &json!({ "name": "Mine", "description": "d" })).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sync_log WHERE tbl = 'goal_templates' AND row_id = ?1 AND deleted = 0").bind(&t.id).fetch_one(&db).await.unwrap();
        assert_eq!(n, 1);
        delete(&db, &t.id).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sync_log WHERE tbl = 'goal_templates' AND row_id = ?1 AND deleted = 1").bind(&t.id).fetch_one(&db).await.unwrap();
        assert_eq!(n, 1);
    }
}
