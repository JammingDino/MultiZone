//! The weekly goals summary (docs/designs/goals-p4-learning.md, step 3). Monday to Sunday in local time,
//! worked out on request from the item rows: no stored copy and no model call.

use crate::error::{AppError, AppResult};
use chrono::{Datelike, Duration, IsoWeek, Local, NaiveDate, TimeZone, Weekday};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter};

/// The scheduled-runs row that carries the Monday notice.
pub const SCHEDULE_ID: &str = "goals-weekly";

fn label(w: IsoWeek) -> String {
    format!("{}-W{:02}", w.year(), w.week())
}

fn monday(week: Option<&str>) -> AppResult<NaiveDate> {
    let bad = || AppError::Invalid("week is like 2026-W51".into());
    match week.filter(|w| !w.is_empty()) {
        None => {
            let t = Local::now().date_naive();
            Ok(t - Duration::days(t.weekday().num_days_from_monday() as i64))
        }
        Some(w) => {
            let (y, n) = w.split_once("-W").ok_or_else(bad)?;
            NaiveDate::from_isoywd_opt(y.parse().map_err(|_| bad())?, n.parse().map_err(|_| bad())?, Weekday::Mon).ok_or_else(bad)
        }
    }
}

/// Local midnight as ms (a midnight a clock change skips starts an hour later).
fn midnight(d: NaiveDate) -> i64 {
    let at = d.and_hms_opt(0, 0, 0).unwrap();
    Local.from_local_datetime(&at).earliest().or_else(|| Local.from_local_datetime(&(at + Duration::hours(1))).earliest()).map_or(0, |t| t.timestamp_millis())
}

type Row = (String, String, String, String, String, i64, i64, Option<i64>, Option<i64>, Option<i64>);

/// The summary of one week (default this one) for every goal, or for `goal` alone.
pub async fn summary(db: &SqlitePool, goal: Option<&str>, week: Option<&str>) -> AppResult<Value> {
    let start = monday(week)?;
    let (from, to) = (midnight(start), midnight(start + Duration::days(7)));
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT i.goal_id, g.title, i.id, i.title, i.status, i.attempts, i.active_ms, i.cost_micros, i.est_low_ms, i.est_high_ms
           FROM goal_items i JOIN goals g ON g.id = i.goal_id
          WHERE i.status IN ('merged', 'done', 'failed') AND i.finished_at >= ?1 AND i.finished_at < ?2 AND (?3 IS NULL OR i.goal_id = ?3)",
    )
    .bind(from)
    .bind(to)
    .bind(goal)
    .fetch_all(db)
    .await?;
    let open: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM goal_items WHERE status IN ('pending', 'working') AND goal_id NOT IN (SELECT id FROM goals WHERE status = 'cancelled') AND (?1 IS NULL OR goal_id = ?1)").bind(goal).fetch_one(db).await?;
    let cards: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM goal_cards WHERE answered_at IS NULL AND kind IN ('item', 'question') AND (?1 IS NULL OR goal_id = ?1)").bind(goal).fetch_one(db).await?;
    let done = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM goals WHERE status = 'done' AND finished_at >= ?1 AND finished_at < ?2 AND (?3 IS NULL OR id = ?3)")
        .bind(from)
        .bind(to)
        .bind(goal)
        .fetch_one(db)
        .await?;

    let (mut finished, mut failed, mut micros, mut active, mut fix, mut limit) = (0, 0, 0i64, 0i64, 0, 0);
    let (mut scored, mut in_range, mut over) = (0, 0, Vec::new());
    let mut unpriced = false; // some of it has no price, so the sums are the least it cost
    let mut priciest: Option<(&Row, i64)> = None;
    let mut per: Vec<(String, String, i64, i64, i64, i64)> = Vec::new(); // goal, title, micros, ms, finished, failed
    for r in &rows {
        let ok = r.4 != "failed";
        let cost = r.7.unwrap_or(0);
        unpriced |= r.7.is_none();
        if ok { finished += 1 } else { failed += 1 }
        micros += cost;
        active += r.6;
        fix += (r.5 - 1).max(0);
        if !ok && r.5 >= 3 {
            limit += 1;
        }
        if priciest.map_or(cost > 0, |p| cost > p.1) {
            priciest = Some((r, cost));
        }
        if ok && r.6 > 0 {
            if let (Some(lo), Some(hi)) = (r.8, r.9) {
                scored += 1;
                if (lo..=hi).contains(&r.6) {
                    in_range += 1;
                }
                let mid = (lo + hi) as f64 / 2.0;
                if mid > 0.0 {
                    over.push((r.6 as f64 - mid) / mid);
                }
            }
        }
        let i = per.iter().position(|p| p.0 == r.0).unwrap_or_else(|| {
            per.push((r.0.clone(), r.1.clone(), 0, 0, 0, 0));
            per.len() - 1
        });
        per[i].2 += cost;
        per[i].3 += r.6;
        if ok { per[i].4 += 1 } else { per[i].5 += 1 }
    }
    // The lead's spend: chat_usage keeps no dates, so each goal's lead cost is shared by the items that ended
    // (shortcut: this week's share of them, so the weeks add up to the whole; a lead that spent unevenly shows evenly).
    let (mut lead, mut lead_unpriced) = (0i64, false);
    for p in per.iter_mut() {
        let (chat, ended): (Option<String>, i64) = sqlx::query_as(
            "SELECT g.lead_chat_id,
                    (SELECT COUNT(*) FROM goal_items WHERE goal_id = g.id AND status IN ('merged', 'done', 'failed') AND finished_at IS NOT NULL)
               FROM goals g WHERE g.id = ?1",
        )
        .bind(&p.0)
        .fetch_one(db)
        .await?;
        let cost = crate::goals::chat_spend(db, chat.as_deref().unwrap_or("")).await;
        lead_unpriced |= cost.unpriced;
        let share = if ended > 0 { cost.micros * (p.4 + p.5) / ended } else { 0 };
        p.2 += share;
        lead += share;
    }
    micros += lead;
    unpriced |= lead_unpriced;
    // A goal of a locked chat keeps its numbers, not its words.
    let mut shut = std::collections::HashSet::new();
    for p in per.iter_mut() {
        if let Ok(g) = crate::goals::get(db, &p.0).await {
            if crate::chat_lock::results::goal_shut(db, &g).await {
                p.1 = crate::chat_lock::results::GOAL_LOCKED.into();
                shut.insert(p.0.clone());
            }
        }
    }
    per.sort_by_key(|p| std::cmp::Reverse(p.2));
    let usd = |m: i64| (m as f64 / 1e4).round() / 1e2;
    let this = label(Local::now().date_naive().iso_week());
    let (prev, next) = (label((start - Duration::days(7)).iso_week()), label((start + Duration::days(7)).iso_week()));
    Ok(json!({
        "week": label(start.iso_week()), "from": from, "to": to, "prev": prev, "next": (label(start.iso_week()) < this).then_some(next),
        "finished": finished, "failed": failed, "open": open, "goalsDone": done, "cardsWaiting": cards,
        "spentUsd": usd(micros), "unpriced": unpriced, "leadUsd": usd(lead), "leadUnpriced": lead_unpriced, "activeMs": active, "fixRounds": fix, "hitTryLimit": limit,
        "priciest": priciest.map(|(r, c)| json!({ "goalId": r.0, "goal": if shut.contains(&r.0) { crate::chat_lock::results::GOAL_LOCKED } else { &r.1 }, "itemId": r.2, "title": if shut.contains(&r.0) { "Locked" } else { &r.3 }, "usd": usd(c) })),
        "estimate": { "scored": scored, "inRange": in_range, "timeOverPct": (!over.is_empty()).then(|| (over.iter().sum::<f64>() / over.len() as f64 * 100.0).round() as i64) },
        "goals": per.iter().map(|p| json!({ "goalId": p.0, "title": p.1, "spentUsd": usd(p.2), "activeMs": p.3, "finished": p.4, "failed": p.5 })).collect::<Vec<_>>(),
    }))
}

/// The notice's words, from numbers only.
pub fn words(s: &Value) -> (String, String) {
    let n = |k: &str| s[k].as_i64().unwrap_or(0);
    let mut body = format!("{} finished", n("finished"));
    if n("failed") > 0 {
        body.push_str(&format!(", {} failed", n("failed")));
    }
    match (s["spentUsd"].as_f64().unwrap_or(0.0), s["unpriced"] == true) {
        (0.0, true) => {}
        (usd, more) => body.push_str(&format!(", ${usd:.2}{} spent", if more { "+" } else { "" })),
    }
    if n("cardsWaiting") > 0 {
        body.push_str(&format!(". {} waiting for you", crate::goals::count(n("cardsWaiting"), "card")));
    }
    ("Goals last week".into(), body)
}

/// The Monday notice: last week's numbers to the windows and the paired phone, as a goal's notice goes.
/// A week with nothing in it sends nothing.
pub async fn weekly(app: &AppHandle, db: &SqlitePool) -> AppResult<()> {
    let last = label((Local::now().date_naive() - Duration::days(7)).iso_week());
    let s = summary(db, None, Some(&last)).await?;
    if s["finished"].as_i64().unwrap_or(0) + s["failed"].as_i64().unwrap_or(0) == 0 {
        return Ok(());
    }
    let (title, body) = words(&s);
    let _ = app.emit("goals-changed", json!({ "id": "", "notify": { "title": title, "body": body } }));
    Ok(())
}

/// Make the clock row match `goalWeeklySummary` (on by default) and `goalWeeklyAt` (HH:MM, 08:00): Mondays.
pub async fn ensure_schedule(db: &SqlitePool) {
    let on = crate::limit_resume::app_setting(db, "goalWeeklySummary").await.as_bool().unwrap_or(true);
    let at = crate::limit_resume::app_setting(db, "goalWeeklyAt").await.as_str().map(str::to_string).filter(|t| chrono::NaiveTime::parse_from_str(t, "%H:%M").is_ok()).unwrap_or_else(|| "08:00".into());
    let have: Option<(bool, Option<String>)> = sqlx::query_as("SELECT enabled, time_of_day FROM scheduled_runs WHERE id = ?1").bind(SCHEDULE_ID).fetch_optional(db).await.ok().flatten();
    if match &have { Some((e, t)) => *e == on && t.as_deref() == Some(&at), None => !on } {
        return;
    }
    let input = crate::schedule::ScheduleInput {
        id: Some(SCHEDULE_ID.into()),
        name: "Goals: weekly summary".into(),
        prompt: "Send last week's goals summary".into(),
        repeat: Some("weekly".into()),
        weekdays: Some(vec![1]),
        time_of_day: Some(at),
        enabled: Some(on),
        ..Default::default()
    };
    if let Err(e) = crate::schedule::upsert(db, input).await {
        tracing::warn!("weekly goals summary schedule: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, created_at, updated_at) VALUES ('g', 'Goal', 'd', '', 'b', 'gb', 0, 0)").execute(&db).await.unwrap();
        db
    }

    fn at(y: i32, m: u32, d: u32, h: u32) -> i64 {
        Local.from_local_datetime(&NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, 0, 0).unwrap()).earliest().unwrap().timestamp_millis()
    }

    async fn item(db: &SqlitePool, id: &str, status: &str, fin: i64, attempts: i64, ms: i64, micros: i64, est: Option<(i64, i64)>) {
        sqlx::query("INSERT INTO goal_items (id, goal_id, position, title, status, attempts, created_at, updated_at, finished_at, active_ms, cost_micros, est_low_ms, est_high_ms) VALUES (?1, 'g', 0, ?1, ?2, ?3, 0, 0, ?4, ?5, ?6, ?7, ?8)")
            .bind(id).bind(status).bind(attempts).bind(fin).bind(ms).bind(micros).bind(est.map(|e| e.0)).bind(est.map(|e| e.1))
            .execute(db).await.unwrap();
    }

    #[tokio::test]
    async fn an_empty_week_is_all_zeros() {
        let s = summary(&db().await, None, Some("2026-W51")).await.unwrap();
        assert_eq!((s["finished"].as_i64(), s["failed"].as_i64(), s["spentUsd"].as_f64()), (Some(0), Some(0), Some(0.0)));
        assert!(s["priciest"].is_null() && s["estimate"]["timeOverPct"].is_null());
        assert_eq!((s["prev"].as_str(), s["from"].as_i64()), (Some("2026-W50"), Some(at(2026, 12, 14, 0))));
        assert!(summary(&db().await, None, Some("nonsense")).await.is_err());
    }

    #[tokio::test]
    async fn the_week_runs_monday_to_sunday_in_local_time() {
        let db = db().await;
        // 2026-W51 is Mon 14 Dec to Sun 20 Dec.
        item(&db, "before", "merged", at(2026, 12, 14, 0) - 1, 1, 1000, 1_000_000, None).await;
        item(&db, "first", "merged", at(2026, 12, 14, 0), 1, 1000, 1_000_000, None).await;
        item(&db, "last", "done", at(2026, 12, 21, 0) - 1, 1, 1000, 2_000_000, None).await;
        item(&db, "after", "merged", at(2026, 12, 21, 0), 1, 1000, 1_000_000, None).await;
        let s = summary(&db, None, Some("2026-W51")).await.unwrap();
        assert_eq!((s["finished"].as_i64(), s["spentUsd"].as_f64()), (Some(2), Some(3.0)));
        assert_eq!(s["priciest"]["itemId"], "last");
    }

    #[tokio::test]
    async fn failed_items_fix_rounds_and_the_estimate_score() {
        let db = db().await;
        let t = at(2026, 12, 15, 12);
        item(&db, "a", "merged", t, 1, 60_000, 0, Some((50_000, 70_000))).await; // in range, on the middle
        item(&db, "b", "merged", t, 2, 180_000, 0, Some((50_000, 70_000))).await; // one fix round, far over
        item(&db, "c", "failed", t, 3, 900_000, 500_000, None).await; // hit the limit
        let s = summary(&db, Some("g"), Some("2026-W51")).await.unwrap();
        assert_eq!((s["finished"].as_i64(), s["failed"].as_i64()), (Some(2), Some(1)));
        assert_eq!((s["fixRounds"].as_i64(), s["hitTryLimit"].as_i64()), (Some(3), Some(1)));
        assert_eq!((s["estimate"]["scored"].as_i64(), s["estimate"]["inRange"].as_i64()), (Some(2), Some(1)));
        assert_eq!(s["estimate"]["timeOverPct"].as_i64(), Some(100)); // (0% + 200%) / 2
        assert_eq!(s["goals"][0]["failed"].as_i64(), Some(1));
        assert!(summary(&db, Some("other"), Some("2026-W51")).await.unwrap()["finished"] == 0);
        // What a cancelled goal had left isn't open: nobody is going to do it.
        item(&db, "d", "pending", 0, 0, 0, 0, None).await;
        assert_eq!(summary(&db, None, Some("2026-W51")).await.unwrap()["open"], 1);
        sqlx::query("UPDATE goals SET status = 'cancelled' WHERE id = 'g'").execute(&db).await.unwrap();
        assert_eq!(summary(&db, None, Some("2026-W51")).await.unwrap()["open"], 0);
    }

    #[tokio::test]
    async fn the_lead_is_shared_by_the_weeks_items_and_done_uses_the_finish_time() {
        let db = db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('L', 't', 0, 0)").execute(&db).await.unwrap();
        // A quarter of it by a sub-agent of the lead's.
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('L-sub', 't', 'L', 'z', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chat_usage (chat_id, reported_cost_micros, updated_at) VALUES ('L', 3000000, 0), ('L-sub', 1000000, 0)").execute(&db).await.unwrap();
        // Done in W51 although touched again in W52.
        sqlx::query("UPDATE goals SET lead_chat_id = 'L', status = 'done', finished_at = ?1, updated_at = ?2 WHERE id = 'g'").bind(at(2026, 12, 15, 9)).bind(at(2026, 12, 22, 9)).execute(&db).await.unwrap();
        item(&db, "a", "merged", at(2026, 12, 15, 12), 1, 1000, 1_000_000, None).await;
        item(&db, "b", "merged", at(2026, 12, 8, 12), 1, 1000, 0, None).await;
        let s = summary(&db, Some("g"), Some("2026-W51")).await.unwrap();
        assert_eq!((s["leadUsd"].as_f64(), s["spentUsd"].as_f64(), s["goalsDone"].as_i64()), (Some(2.0), Some(3.0), Some(1)));
        assert_eq!(summary(&db, Some("g"), Some("2026-W52")).await.unwrap()["goalsDone"].as_i64(), Some(0));
    }
}
