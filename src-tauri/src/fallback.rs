//! Fallback zones that come back on their own (0.22, review O).
//!
//! A zone whose provider stops answering hands its turn to its fallback zone
//! (`zones.fallback_zone_id`, 0.14.1). Until now that was decided afresh every
//! turn: each new message tried the dead provider first, paid its retry budget,
//! then failed over again — and nothing ever said the main zone was back,
//! because nothing looked.
//!
//! Now a failover marks the zone *down*. While it is down, turns start on the
//! fallback straight away, and one background probe per zone asks the main
//! provider a cheap question (its model list) with a growing gap between
//! asks. The first answer clears the mark, so the next turn is the main
//! zone's again. A running turn is never moved: the switch back happens at a
//! turn boundary, the same place the failover itself is decided.
//!
//! The state is in memory on purpose. After a restart the main zone is tried
//! first, which is the right question to ask again anyway.

use crate::commands::now_ts;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::Notify;

/// Emitted whenever a zone goes down or comes back; the window re-reads
/// `GET /api/zone-fallbacks`.
pub const EVENT: &str = "zone-fallback-changed";

/// First wait before probing, doubled per failed probe up to `MAX_PROBE_GAP`.
const FIRST_PROBE_GAP: Duration = Duration::from_secs(5);
/// A provider down for an hour is asked every five minutes, not every second.
const MAX_PROBE_GAP: Duration = Duration::from_secs(300);
/// A probe is a model list; one that takes longer than this is no answer.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// A zone standing down, and the zone answering in its place.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Down {
    pub zone_id: String,
    pub zone_name: String,
    pub fallback_zone_id: String,
    pub fallback_name: String,
    /// When it failed over (ms).
    pub since: i64,
    /// What the main provider said when it failed.
    pub error: String,
    /// Failed probes so far.
    pub probes: u32,
    pub last_probe_at: Option<i64>,
    pub last_probe_error: Option<String>,
    /// When the background probe asks next (ms).
    pub next_probe_at: i64,
    /// The usage limit it stands down for lifts then (ms); `None` for any other failure.
    #[serde(skip)]
    limit_until: Option<i64>,
    #[serde(skip)]
    wake: Arc<Notify>,
}

fn state() -> &'static Mutex<HashMap<String, Down>> {
    static S: OnceLock<Mutex<HashMap<String, Down>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// The gap before probe number `probes + 1`.
pub fn probe_gap(probes: u32) -> Duration {
    FIRST_PROBE_GAP
        .saturating_mul(1u32 << probes.min(16))
        .min(MAX_PROBE_GAP)
}

/// Did the probe find the provider answering? Any HTTP reply that is not "busy"
/// or "broken" counts — a server without a `/models` route answering 404 is
/// still a server that is up. No reply at all (refused, timed out) is down.
pub fn answered(status: Option<u16>) -> bool {
    matches!(status, Some(s) if s != 429 && s < 500)
}

/// The fallback zone a turn on `zone_id` should start on, if the zone is down.
pub fn standing_in(zone_id: &str) -> Option<String> {
    state().lock().ok()?.get(zone_id).map(|d| d.fallback_zone_id.clone())
}

/// The zone that answers for `zone_id` now, and when the first usage limit among those standing down before it lifts (ms).
pub fn answering(zone_id: &str, now: i64) -> (String, Option<i64>) {
    state().lock().map(|m| answering_in(&m, zone_id, now)).unwrap_or_else(|_| (zone_id.into(), None))
}

fn answering_in(map: &HashMap<String, Down>, zone_id: &str, now: i64) -> (String, Option<i64>) {
    let (mut id, mut first) = (zone_id, None);
    // Two zones can name each other: no longer a walk than there are zones down.
    for _ in 0..map.len() {
        let Some(d) = map.get(id) else { break };
        first = first.into_iter().chain(d.limit_until.filter(|t| *t > now)).min();
        id = &d.fallback_zone_id;
    }
    (id.into(), first)
}

/// Every zone that is down, for the API and the chat notice.
pub fn list() -> Vec<Down> {
    let mut v: Vec<Down> = state().lock().map(|m| m.values().cloned().collect()).unwrap_or_default();
    v.sort_by_key(|d| d.since);
    v
}

/// Fold one probe's result into the state. True when the zone is back (and
/// no longer marked down).
fn record_probe(map: &mut HashMap<String, Down>, zone_id: &str, result: Result<(), String>, now: i64) -> bool {
    match result {
        Ok(()) => map.remove(zone_id).is_some(),
        Err(e) => {
            if let Some(d) = map.get_mut(zone_id) {
                d.probes += 1;
                d.last_probe_at = Some(now);
                d.last_probe_error = Some(e);
                d.next_probe_at = now + probe_gap(d.probes).as_millis() as i64;
            }
            false
        }
    }
}

/// Mark a zone down, first probed at `not_before` when given (a plan limit's
/// reset). False when it already was.
fn insert_down(map: &mut HashMap<String, Down>, zone: (&str, &str), fallback: (&str, &str), error: &str, now: i64, not_before: Option<i64>) -> bool {
    if map.contains_key(zone.0) {
        return false;
    }
    map.insert(
        zone.0.to_string(),
        Down {
            zone_id: zone.0.into(),
            zone_name: zone.1.into(),
            fallback_zone_id: fallback.0.into(),
            fallback_name: fallback.1.into(),
            since: now,
            error: error.chars().take(300).collect(),
            probes: 0,
            last_probe_at: None,
            last_probe_error: None,
            next_probe_at: not_before.unwrap_or(now + probe_gap(0).as_millis() as i64),
            limit_until: not_before,
            wake: Arc::new(Notify::new()),
        },
    );
    true
}

/// A zone failed over. Marks it down and starts its probe, unless it already
/// has one (a second chat failing over on the same zone changes nothing).
/// `not_before`: no probe before then (see `limit_resume::stand_down`).
pub fn mark_down(app: &AppHandle, db: &sqlx::SqlitePool, http: &reqwest::Client, zone: (&str, &str), fallback: (&str, &str), error: &str, not_before: Option<i64>) {
    let now = now_ts();
    {
        let Ok(mut map) = state().lock() else { return };
        if !insert_down(&mut map, zone, fallback, error, now, not_before) {
            return;
        }
    }
    let _ = app.emit(EVENT, serde_json::json!({ "zoneId": zone.0, "down": true }));
    let (app, db, http, zone_id) = (app.clone(), db.clone(), http.clone(), zone.0.to_string());
    tauri::async_runtime::spawn(async move {
        loop {
            let Some((gap, wake)) = state().lock().ok().and_then(|m| {
                m.get(&zone_id).map(|d| ((d.next_probe_at - now_ts()).max(0) as u64, d.wake.clone()))
            }) else {
                return; // back, or returned by hand
            };
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(gap)) => {}
                _ = wake.notified() => {}
            }
            if standing_in(&zone_id).is_none() {
                return;
            }
            probe_now(&app, &db, &http, &zone_id).await;
        }
    });
}

/// Ask the zone's provider now. True when it answered and the zone is back.
pub async fn probe_now(app: &AppHandle, db: &sqlx::SqlitePool, http: &reqwest::Client, zone_id: &str) -> bool {
    if standing_in(zone_id).is_none() {
        return true;
    }
    let result = match crate::commands::messages::load_zone_and_provider(db, zone_id).await {
        Ok((_, provider)) => {
            crate::llm::client::LlmClient::new(http, &provider.base_url, provider.api_key.as_deref())
                .probe(PROBE_TIMEOUT)
                .await
        }
        Err(e) => Err(e.to_string()),
    };
    let back = state().lock().map(|mut m| record_probe(&mut m, zone_id, result, now_ts())).unwrap_or(false);
    let _ = app.emit(EVENT, serde_json::json!({ "zoneId": zone_id, "down": !back }));
    back
}

/// Stop standing in for the zone without asking it: the next turn tries it
/// first, and fails over again if it is still down.
pub fn return_now(app: &AppHandle, zone_id: &str) -> bool {
    let removed = state().lock().map(|mut m| m.remove(zone_id)).ok().flatten();
    if let Some(d) = &removed {
        d.wake.notify_one();
        let _ = app.emit(EVENT, serde_json::json!({ "zoneId": zone_id, "down": false }));
    }
    removed.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down(id: &str) -> Down {
        Down {
            zone_id: id.into(),
            zone_name: "Main".into(),
            fallback_zone_id: "fb".into(),
            fallback_name: "Fallback".into(),
            since: 0,
            error: "connection refused".into(),
            probes: 0,
            last_probe_at: None,
            last_probe_error: None,
            next_probe_at: 5_000,
            limit_until: None,
            wake: Arc::new(Notify::new()),
        }
    }

    #[test]
    fn a_failed_probe_waits_longer_and_an_answer_switches_back() {
        let mut map = HashMap::from([("z".to_string(), down("z"))]);
        assert!(!record_probe(&mut map, "z", Err("refused".into()), 10_000));
        let d = &map["z"];
        assert_eq!((d.probes, d.next_probe_at), (1, 20_000), "the second probe waits 10s");
        assert!(!record_probe(&mut map, "z", Err("refused".into()), 20_000));
        assert_eq!(map["z"].next_probe_at, 40_000, "then 20s");
        assert!(record_probe(&mut map, "z", Ok(()), 40_000), "an answer is the way back");
        assert!(map.is_empty());
        // A zone nobody marked down is not "back".
        assert!(!record_probe(&mut map, "other", Ok(()), 0));
    }

    /// A plan limit known only from the error's words: a CLI's probe reads
    /// only the plan report, so asked at once it would hand the zone straight
    /// back into the limit. It waits for the reset instead.
    #[test]
    fn a_limit_failover_is_not_probed_before_its_reset() {
        let mut map = HashMap::new();
        let words = "You've hit your limit · resets 9pm";
        let hold = crate::limit_resume::reset_of(words, None, 1_000);
        assert!(insert_down(&mut map, ("z", "Main"), ("fb", "Fallback"), words, 1_000, hold));
        assert_eq!(Some(map["z"].next_probe_at), hold);
        assert!(map["z"].next_probe_at >= 1_000 + 30 * 60_000);
        assert!(!insert_down(&mut map, ("z", "Main"), ("fb", "Fallback"), "x", 2_000, None), "already down");
        assert!(insert_down(&mut map, ("y", "Main"), ("fb", "Fallback"), "refused", 1_000, None));
        assert_eq!(map["y"].next_probe_at, 6_000, "any other failure is asked in 5s");
    }

    #[test]
    fn who_answers_and_the_first_limit_to_lift() {
        let on = |id: &str, to: &str, until| Down { fallback_zone_id: to.into(), limit_until: until, ..down(id) };
        let map = HashMap::from([("a".to_string(), on("a", "b", Some(9_000))), ("b".to_string(), on("b", "c", Some(7_000)))]);
        assert_eq!(answering_in(&map, "a", 1_000), ("c".into(), Some(7_000)));
        assert_eq!(answering_in(&map, "a", 8_000), ("c".into(), Some(9_000)), "one that has lifted is no wait");
        assert_eq!(answering_in(&map, "c", 1_000), ("c".into(), None), "not down: itself");
        // Down for another reason: nothing says when it is back.
        assert_eq!(answering_in(&HashMap::from([("a".to_string(), on("a", "b", None))]), "a", 1_000), ("b".into(), None));
        let round = HashMap::from([("a".to_string(), on("a", "b", None)), ("b".to_string(), on("b", "a", None))]);
        assert_eq!(answering_in(&round, "a", 0).0, "a");
    }

    #[test]
    fn probes_back_off_to_a_ceiling() {
        assert_eq!(probe_gap(0), Duration::from_secs(5));
        assert_eq!(probe_gap(3), Duration::from_secs(40));
        assert_eq!(probe_gap(30), MAX_PROBE_GAP);
    }

    #[test]
    fn only_a_real_answer_counts_as_up() {
        assert!(answered(Some(200)));
        assert!(answered(Some(404)), "a server with no /models route is still up");
        assert!(answered(Some(401)));
        assert!(!answered(Some(429)));
        assert!(!answered(Some(503)));
        assert!(!answered(None), "refused or timed out");
    }
}
