//! Unattended runs queue per provider (docs/TRIGGERS.md, "Requests at once").
//!
//! A local model server answers one request at a time at full speed; three automations fired at once
//! make all three slow (docs/REAL_MODEL_CHECK.md part 3). So each model request of an unattended run
//! (a schedule, a trigger, a goal worker, and the sub-agents they start) takes a slot from the
//! provider's semaphore first. Per request rather than per run: a run that holds a slot while it
//! waits on a sub-agent of the same provider would deadlock at a limit of 1. The user's own chats
//! never come here, so typing is never queued behind a background run.

use crate::db::models::Provider;
use serde::{Deserialize, Deserializer};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// `Some(null)` and `Some(n)` apart from an absent key, for a partial provider update.
pub fn some_or_null<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<i64>>, D::Error> {
    Option::<i64>::deserialize(d).map(Some)
}

/// A local or private address: localhost, loopback, RFC 1918, link-local, tailnet (100.64-127.x), `.local`.
pub fn is_private(base_url: &str) -> bool {
    let rest = base_url.split("://").nth(1).unwrap_or(base_url);
    let auth = rest.split(['/', '?']).next().unwrap_or("");
    let auth = auth.rsplit('@').next().unwrap_or(auth);
    let host = if let Some(v6) = auth.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { auth.split(':').next().unwrap_or("") };
    let host = host.to_ascii_lowercase();
    if host == "localhost" || host == "::1" || host.ends_with(".local") || host.ends_with(".localhost") {
        return true;
    }
    let o: Vec<u8> = host.split('.').filter_map(|p| p.parse().ok()).collect();
    if o.len() != 4 || host.split('.').count() != 4 {
        return false;
    }
    matches!(o[0], 10 | 127) || (o[0] == 192 && o[1] == 168) || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 169 && o[1] == 254) || (o[0] == 100 && (64..=127).contains(&o[1]))
}

/// How many requests at once, `None` for no limit: the setting, else 1 for a private address.
pub fn limit(p: &Provider) -> Option<usize> {
    match p.max_parallel {
        Some(n) if n <= 0 => None,
        Some(n) => Some(n as usize),
        None => is_private(&p.base_url).then_some(1),
    }
}

fn sem(id: &str, n: usize) -> Arc<Semaphore> {
    static M: OnceLock<Mutex<HashMap<String, (usize, Arc<Semaphore>)>>> = OnceLock::new();
    let mut m = M.get_or_init(Default::default).lock().unwrap();
    let e = m.entry(id.to_string()).or_insert_with(|| (n, Arc::new(Semaphore::new(n))));
    if e.0 != n {
        *e = (n, Arc::new(Semaphore::new(n))); // a changed setting; requests in flight finish on the old one
    }
    e.1.clone()
}

/// A slot for one request, or `None` when the provider has no limit or the run is the user's own. When the slot is not free, the run
/// is marked "Waiting for <provider>" (a chat event, and the note of the goal item it works on) until it is.
pub async fn acquire(db: &SqlitePool, p: &Provider, unattended: bool, chat_id: &str, turn_id: &str, on_wait: &(dyn Fn(Option<&str>) + Sync)) -> Option<OwnedSemaphorePermit> {
    // The user's own chat skips the queue.
    let s = sem(&p.id, limit(p).filter(|_| unattended)?);
    if let Ok(permit) = s.clone().try_acquire_owned() {
        return Some(permit);
    }
    let note = format!("Waiting for {}", p.name);
    crate::events::record(db, chat_id, Some(turn_id), None, "queued", &note, None).await;
    let _ = sqlx::query("UPDATE goal_items SET note = ?2 WHERE chat_id = ?1 AND status = 'working'").bind(chat_id).bind(&note).execute(db).await;
    on_wait(Some(&p.name));
    let permit = s.acquire_owned().await.ok();
    on_wait(None);
    if permit.is_some() {
        crate::events::record(db, chat_id, Some(turn_id), None, "queue_done", "Got a slot", None).await;
    }
    clear_note(db, chat_id, &note).await;
    permit
}

/// Also for a stopped wait: the caller drops `acquire` mid-wait (no slot is taken then), so the note is cleared there.
pub async fn clear_note(db: &SqlitePool, chat_id: &str, note: &str) {
    let _ = sqlx::query("UPDATE goal_items SET note = NULL WHERE chat_id = ?1 AND note = ?2").bind(chat_id).bind(note).execute(db).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prov(url: &str, max: Option<i64>) -> Provider {
        Provider { id: url.into(), name: "P".into(), base_url: url.into(), api_key: None, default_model: None, created_at: 0, max_parallel: max, updated_at: 0 }
    }

    #[test]
    fn private_addresses_default_to_one() {
        for u in ["http://127.0.0.1:8000/v1", "http://localhost:1234/v1", "http://192.168.1.3/v1", "http://10.0.0.5:80", "http://100.67.198.76:8000/v1", "http://172.20.0.1/v1", "http://[::1]:8080/v1"] {
            assert_eq!(limit(&prov(u, None)), Some(1), "{u}");
        }
        for u in ["https://api.openai.com/v1", "https://100.200.1.1/v1", "https://172.32.0.1/v1", "cli://claude"] {
            assert_eq!(limit(&prov(u, None)), None, "{u}");
        }
        assert_eq!(limit(&prov("http://127.0.0.1/v1", Some(0))), None, "0 = no limit even when local");
        assert_eq!(limit(&prov("https://api.openai.com/v1", Some(2))), Some(2));
    }

    #[tokio::test]
    async fn limit_one_serialises_and_no_limit_runs_together() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE goal_items (chat_id TEXT, status TEXT, note TEXT)").execute(&db).await.unwrap();
        let local = prov("http://127.0.0.1:1/serial", None);
        let first = acquire(&db, &local, true, "c1", "t", &|_| {}).await;
        assert!(first.is_some());
        // The second unattended run waits behind the first.
        let (db2, l2) = (db.clone(), local.clone());
        let second = tokio::spawn(async move { acquire(&db2, &l2, true, "c2", "t", &|_| {}).await.is_some() });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(!second.is_finished(), "queued behind the first");
        // The user's own chat is not queued behind it.
        assert!(acquire(&db, &local, false, "c3", "t", &|_| {}).await.is_none());
        drop(first);
        assert!(second.await.unwrap());
        // No limit: nothing to wait for, and nothing handed out.
        let cloud = prov("https://api.example.com/v1", None);
        assert!(acquire(&db, &cloud, true, "c1", "t", &|_| {}).await.is_none());
    }

    #[tokio::test]
    async fn a_stopped_wait_leaves_no_stuck_slot_and_no_note() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE goal_items (chat_id TEXT, status TEXT, note TEXT)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO goal_items VALUES ('c2', 'working', NULL)").execute(&db).await.unwrap();
        let local = prov("http://127.0.0.1:1/stop", None);
        let first = acquire(&db, &local, true, "c1", "t", &|_| {}).await;
        // Stop = the waiting call is dropped, as the turn's select does.
        let waiting = tokio::time::timeout(std::time::Duration::from_millis(100), acquire(&db, &local, true, "c2", "t", &|_| {})).await;
        assert!(waiting.is_err());
        let note: Option<String> = sqlx::query_scalar("SELECT note FROM goal_items").fetch_one(&db).await.unwrap();
        assert_eq!(note.as_deref(), Some("Waiting for P"));
        clear_note(&db, "c2", "Waiting for P").await;
        let note: Option<String> = sqlx::query_scalar("SELECT note FROM goal_items").fetch_one(&db).await.unwrap();
        assert_eq!(note, None);
        drop(first);
        // The next run proceeds at once.
        assert!(tokio::time::timeout(std::time::Duration::from_millis(500), acquire(&db, &local, true, "c3", "t", &|_| {})).await.unwrap().is_some());
    }
}
