//! Goal estimates (docs/designs/goals-p4-learning.md, step 2): how long and how much an item will take,
//! worked out from similar items that already finished. Plain sums over rows the app keeps; no model call.

use crate::error::AppResult;
use crate::goals::{Goal, GoalItem};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashSet;

/// Fewer similar finished items than this: no number.
pub const MIN_BASIS: usize = 3;
/// The closest items used.
const CLOSEST: usize = 8;
/// Items guessed once from old data count for half.
const BACKFILL_WEIGHT: f64 = 0.5;

const STOP: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "into", "add", "make", "all", "any", "are", "not", "use", "new", "one", "its", "then", "when", "also", "each", "will", "can", "have", "has", "should", "need", "needs",
];

/// A finished item, as history.
#[derive(Debug, Clone)]
pub struct Past {
    words: HashSet<String>,
    model: Option<String>,
    ms: i64,
    micros: Option<i64>,
    failed: bool,
    weight: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Est {
    /// Finished similar items the time range rests on.
    pub basis: usize,
    pub ms: Option<(i64, i64)>,
    pub micros: Option<(i64, i64)>,
    /// Share of the similar items (0-1) that failed; None when none did.
    pub fail_share: Option<f64>,
}

impl Est {
    pub fn ready(&self) -> bool {
        self.ms.is_some()
    }
    pub fn json(&self) -> Value {
        let Some((lo, hi)) = self.ms else { return json!({ "basis": self.basis }) };
        let usd = self.micros.map(|(a, b)| (a as f64 / 1e6, b as f64 / 1e6));
        json!({ "lowMs": lo, "highMs": hi, "lowUsd": usd.map(|u| u.0), "highUsd": usd.map(|u| u.1), "basis": self.basis, "failShare": self.fail_share })
    }
    /// The middle of the cost range, what is stored when the item starts.
    pub fn mid_micros(&self) -> Option<i64> {
        self.micros.map(|(a, b)| (a + b) / 2)
    }
}

fn words(text: &str) -> HashSet<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 3 && !STOP.contains(w)).map(str::to_string).collect()
}

/// The p-th percentile (0-1) of weighted values: the first value whose running weight reaches p of the total.
fn percentile(mut v: Vec<(i64, f64)>, p: f64) -> i64 {
    v.sort_by_key(|x| x.0);
    let total: f64 = v.iter().map(|x| x.1).sum();
    let mut run = 0.0;
    for (x, w) in &v {
        run += w;
        if run >= p * total - 1e-9 {
            return *x;
        }
    }
    v.last().map_or(0, |x| x.0)
}

fn range(v: Vec<(i64, f64)>) -> (i64, i64) {
    (percentile(v.clone(), 0.25), percentile(v, 0.75))
}

/// Estimate one item (its title and detail as `text`) from `past`. Past items are the same kind already.
pub fn estimate(text: &str, model: Option<&str>, past: &[Past]) -> Est {
    let mine = words(text);
    let mut near: Vec<(usize, bool, &Past)> = past
        .iter()
        .filter_map(|p| {
            let shared = p.words.intersection(&mine).count();
            (shared > 0).then(|| (shared, model.is_some() && p.model.as_deref() == model, p))
        })
        .collect();
    near.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    near.truncate(CLOSEST);
    let done: Vec<&Past> = near.iter().map(|n| n.2).filter(|p| !p.failed && p.ms > 0).collect();
    let failed = near.iter().filter(|n| n.2.failed).count();
    let fail_share = (failed > 0).then(|| failed as f64 / near.len() as f64);
    if done.len() < MIN_BASIS {
        return Est { basis: done.len(), fail_share, ..Default::default() };
    }
    let ms = range(done.iter().map(|p| (p.ms, p.weight)).collect());
    let costs: Vec<(i64, f64)> = done.iter().filter_map(|p| p.micros.map(|m| (m, p.weight))).collect();
    let micros = (costs.len() >= MIN_BASIS).then(|| range(costs));
    Est { basis: done.len(), ms: Some(ms), micros, fail_share }
}

/// Every finished item of this kind (merged, done or failed), newest 3000.
pub async fn history(db: &SqlitePool, kind: &str) -> Vec<Past> {
    let rows: Vec<(String, Option<String>, Option<String>, i64, Option<i64>, String, bool)> = sqlx::query_as(
        "SELECT i.title, i.detail, i.model_used, i.active_ms, i.cost_micros, i.status, i.backfilled
           FROM goal_items i JOIN goals g ON g.id = i.goal_id
          WHERE g.kind = ?1 AND i.status IN ('merged', 'done', 'failed') ORDER BY i.finished_at DESC LIMIT 3000",
    )
    .bind(kind)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    rows.into_iter()
        .map(|(title, detail, model, ms, micros, status, backfilled)| Past {
            words: words(&format!("{title} {}", detail.unwrap_or_default())),
            model,
            ms,
            micros,
            failed: status == "failed",
            weight: if backfilled { BACKFILL_WEIGHT } else { 1.0 },
        })
        .collect()
}

/// What the lead usually costs per item: its spend over every goal's items, in micro-dollars.
pub async fn lead_micros_per_item(db: &SqlitePool) -> i64 {
    let leads: Vec<String> = sqlx::query_scalar("SELECT lead_chat_id FROM goals WHERE status IN ('done', 'capped') AND lead_chat_id IS NOT NULL").fetch_all(db).await.unwrap_or_default();
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM goal_items i JOIN goals g ON g.id = i.goal_id WHERE g.status IN ('done', 'capped')").fetch_one(db).await.unwrap_or(0);
    if n > 0 { crate::usage_history::cost_of(db, &leads).await.micros / n } else { 0 }
}

/// The goal's total over the items still to do: time shared among `workers`, plus the lead's usual share.
/// `partial` when some items have no estimate; nothing at all when none has.
pub fn total(ests: &[Est], workers: i64, lead_micros: i64, cap_left: Option<f64>) -> Value {
    let ready: Vec<&Est> = ests.iter().filter(|e| e.ready()).collect();
    if ready.is_empty() {
        return json!({ "estimated": 0, "of": ests.len() });
    }
    let w = workers.max(1);
    let (lo_ms, hi_ms) = ready.iter().fold((0, 0), |a, e| (a.0 + e.ms.unwrap().0, a.1 + e.ms.unwrap().1));
    let lead = lead_micros * ready.len() as i64;
    let costed: Vec<(i64, i64)> = ready.iter().filter_map(|e| e.micros).collect();
    let usd = (!costed.is_empty()).then(|| {
        let (a, b) = costed.iter().fold((lead, lead), |a, c| (a.0 + c.0, a.1 + c.1));
        (a as f64 / 1e6, b as f64 / 1e6)
    });
    // Over the cap when the middle of the range passes what is left of it; a warning only.
    let over = matches!((usd, cap_left), (Some((a, b)), Some(left)) if (a + b) / 2.0 > left);
    json!({
        "lowMs": lo_ms / w, "highMs": hi_ms / w, "lowUsd": usd.map(|u| u.0), "highUsd": usd.map(|u| u.1),
        "estimated": ready.len(), "of": ests.len(), "partial": ready.len() < ests.len(), "capLeftUsd": cap_left, "overCap": over,
    })
}

/// A goal's unfinished items with their estimates, and the total: `{items: [Est], total}`.
pub async fn for_goal(db: &SqlitePool, goal: &Goal, items: &[GoalItem], spent: f64) -> (Vec<Option<Est>>, Value) {
    if matches!(goal.status.as_str(), "done" | "cancelled") {
        return (items.iter().map(|_| None).collect(), Value::Null); // nothing more will run
    }
    let past = history(db, &goal.kind).await;
    let per: Vec<Option<Est>> = items
        .iter()
        .map(|i| matches!(i.status.as_str(), "pending" | "working").then(|| one(&past, i, goal)))
        .collect();
    let todo: Vec<Est> = per.iter().flatten().cloned().collect();
    let workers = crate::goals::worker_limit(goal.general(), Some(goal.max_workers), 12);
    let left = goal.cap_usd.map(|c| (c - spent).max(0.0));
    (per, if todo.is_empty() { Value::Null } else { total(&todo, workers, lead_micros_per_item(db).await, left) })
}

/// One item's estimate against loaded history; the item's own model, then the goal's.
pub fn one(past: &[Past], it: &GoalItem, goal: &Goal) -> Est {
    let text = format!("{} {}", it.title, it.detail.as_deref().unwrap_or_default());
    estimate(&text, it.model.as_deref().or(goal.worker_model.as_deref()), past)
}

/// `POST /api/goals/estimate`: a plan that isn't a goal yet.
pub async fn for_plan(db: &SqlitePool, body: &Value) -> AppResult<Value> {
    let kind = match body.get("kind").and_then(Value::as_str) {
        Some("general") => "general",
        _ => "code",
    };
    let model = body.get("model").and_then(Value::as_str).filter(|m| !m.is_empty());
    let raw: Vec<Value> = body.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    if raw.is_empty() {
        return Err(crate::error::AppError::Invalid("give items: [{title, detail?}]".into()));
    }
    let past = history(db, kind).await;
    let ests: Vec<Est> = raw
        .iter()
        .map(|v| {
            let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default();
            estimate(&format!("{} {}", s("title"), s("detail")), v.get("model").and_then(Value::as_str).or(model), &past)
        })
        .collect();
    let workers = crate::goals::worker_limit(kind == "general", body.get("maxWorkers").and_then(Value::as_i64), 12);
    let cap = body.get("capUsd").and_then(Value::as_f64).filter(|c| *c > 0.0);
    Ok(json!({ "items": ests.iter().map(Est::json).collect::<Vec<_>>(), "total": total(&ests, workers, lead_micros_per_item(db).await, cap) }))
}

fn mins(ms: i64) -> String {
    let m = (ms as f64 / 60_000.0).round() as i64;
    if m >= 90 { format!("{:.1} h", m as f64 / 60.0) } else { format!("{} min", m.max(1)) }
}

/// One read-only line per unfinished item for the lead's check-in, so it can split a big item or warn the user.
pub fn lead_lines(items: &[GoalItem], ests: &[Option<Est>]) -> String {
    let mut s = String::new();
    for (i, e) in items.iter().zip(ests) {
        let Some(e) = e.as_ref().filter(|e| e.ready()) else { continue };
        let (lo, hi) = e.ms.unwrap();
        s.push_str(&format!("{}. about {}-{}", i.position, mins(lo), mins(hi)));
        if let Some((a, b)) = e.micros {
            s.push_str(&format!(", ${:.2}-{:.2}", a as f64 / 1e6, b as f64 / 1e6));
        }
        s.push_str(&format!(" (from {} like it", e.basis));
        if let Some(f) = e.fail_share {
            s.push_str(&format!("; {}% of those failed", (f * 100.0).round()));
        }
        s.push_str(")\n");
    }
    if s.is_empty() { s } else { format!("\nEstimates from past items (a guide only; split an item that looks big):\n{s}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn past(text: &str, ms: i64, micros: i64, failed: bool, model: &str) -> Past {
        Past { words: words(text), model: Some(model.into()), ms, micros: Some(micros), failed, weight: 1.0 }
    }

    #[test]
    fn too_little_history_gives_no_number() {
        let h = [past("fix failing login tests", 60_000, 100_000, false, "m"), past("fix login bug", 90_000, 200_000, false, "m")];
        let e = estimate("Fix the login tests", None, &h);
        assert!(!e.ready() && e.basis == 2);
        assert_eq!(e.json(), json!({ "basis": 2 }));
        assert!(!estimate("Paint the fence", None, &h).ready(), "nothing alike");
    }

    #[test]
    fn three_like_items_give_a_range_and_failures_are_a_risk_not_time() {
        let h = [
            past("fix login tests", 10 * 60_000, 400_000, false, "m"),
            past("fix login redirect", 20 * 60_000, 600_000, false, "m"),
            past("fix login form", 30 * 60_000, 800_000, false, "m"),
            past("fix login timeout", 999 * 60_000, 9_000_000, true, "m"),
            past("write poem", 1, 1, false, "m"),
        ];
        let e = estimate("fix the login page", None, &h);
        assert_eq!(e.basis, 3);
        assert_eq!(e.ms, Some((10 * 60_000, 30 * 60_000)));
        assert_eq!(e.micros, Some((400_000, 800_000)));
        assert_eq!(e.fail_share, Some(0.25));
    }

    #[test]
    fn the_closest_eight_decide_and_the_same_model_breaks_ties() {
        let mut h: Vec<Past> = (0..8).map(|i| past("fix login tests now", 10_000 * (i + 1), 1, false, "other")).collect();
        h.push(past("unrelated login", 5_000_000, 1, false, "m"));
        let e = estimate("fix login tests", Some("m"), &h);
        assert_eq!(e.ms.map(|r| r.1 < 100_000), Some(true), "the loosely alike one is left out");
        let a = estimate("login", Some("m"), &[past("login a", 1000, 1, false, "x"), past("login b", 2000, 1, false, "x"), past("login c", 3000, 1, false, "x"), past("login d", 4000, 1, false, "m")]);
        assert_eq!(a.basis, 4);
    }

    #[test]
    fn old_guessed_items_count_for_less() {
        let mut h = vec![past("fix login", 100, 1, false, "m"), past("fix login", 100, 1, false, "m"), past("fix login", 100, 1, false, "m")];
        for _ in 0..3 {
            let mut p = past("fix login", 1_000_000, 1, false, "m");
            p.weight = BACKFILL_WEIGHT;
            h.push(p);
        }
        assert_eq!(estimate("fix login", None, &h).ms.unwrap().0, 100);
    }

    #[test]
    fn a_total_shares_time_adds_the_lead_and_warns_over_the_cap() {
        let e = Est { basis: 3, ms: Some((60_000, 120_000)), micros: Some((1_000_000, 2_000_000)), fail_share: None };
        let t = total(&[e.clone(), e, Est { basis: 1, ..Default::default() }], 2, 100_000, Some(2.0));
        assert_eq!((t["lowMs"].as_i64(), t["highMs"].as_i64()), (Some(60_000), Some(120_000)));
        assert_eq!((t["lowUsd"].as_f64(), t["highUsd"].as_f64()), (Some(2.2), Some(4.2)));
        assert_eq!((t["partial"].as_bool(), t["overCap"].as_bool()), (Some(true), Some(true)));
        assert_eq!(total(&[Est::default()], 1, 0, None), json!({ "estimated": 0, "of": 1 }));
    }

    #[tokio::test]
    async fn history_reads_finished_items_of_one_kind() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, created_at, updated_at, kind) VALUES ('g', 't', 'd', '', 'b', 'gb', 0, 0, 'general')").execute(&db).await.unwrap();
        for (i, st) in ["done", "failed", "pending"].iter().enumerate() {
            sqlx::query("INSERT INTO goal_items (id, goal_id, position, title, status, created_at, updated_at, finished_at, active_ms) VALUES (?1, 'g', ?2, 'research cameras', ?3, 0, 0, ?2, 5000)")
                .bind(format!("i{i}")).bind(i as i64).bind(st).execute(&db).await.unwrap();
        }
        assert_eq!(history(&db, "general").await.len(), 2);
        assert!(history(&db, "code").await.is_empty());
        let out = for_plan(&db, &json!({ "kind": "general", "items": [{ "title": "research cameras" }] })).await.unwrap();
        assert_eq!(out["items"][0], json!({ "basis": 1 }));
        assert!(for_plan(&db, &json!({})).await.is_err());
    }
}
