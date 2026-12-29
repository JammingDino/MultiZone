//! The paired-device registry.
//!
//! One row per device that has been through pairing, holding a SHA-256 of the
//! token it was given and never the token itself. Two consequences worth
//! stating, because they are the reason this is a table rather than a longer
//! list of accepted secrets:
//!
//! - **A copy of the database is not a set of working credentials.** The
//!   desktop never needs to reproduce a token it has already handed out, so it
//!   does not keep one.
//! - **Revoking is per device.** A lost phone is a timestamp on one row; the
//!   tablet and the second laptop do not notice. Rotating the single static
//!   token, which is what the app could do before this, signed out everything.

use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct PairedDevice {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub created_at: i64,
    pub last_seen_at: Option<i64>,
    pub last_seen_ip: Option<String>,
    pub revoked_at: Option<i64>,
}

/// Note what is missing: `token_hash`. Authentication matches on it in a
/// `WHERE` clause and nothing ever needs to read it back, so the type that
/// crosses into the API and the frontend has no field to leak.
pub const DEVICE_COLS: &str =
    "id, name, platform, created_at, last_seen_at, last_seen_ip, revoked_at";

/// How the caller of a request proved it was allowed to make it.
///
/// The API used to have one answer to this and therefore did not need to ask.
/// It matters now because a route can reasonably behave differently for a
/// device than for the machine's own static token — the static token is what a
/// local script and the in-process `app_control` tool use, and a device holding
/// a token minted over the network is not the same claim.
#[derive(Debug, Clone)]
pub enum DeviceAuth {
    /// The static bearer token from Settings.
    Static,
    /// A paired device, identified.
    Device(Box<PairedDevice>),
    /// A browser tab on this machine, signed in by the app itself (0.21) —
    /// see `remote::local`. Only ever accepted on the loopback listener. Carries
    /// a hash of the session token, so each tab is its own holder of chat
    /// unlocks (`chat_lock::Holder`).
    LocalBrowser(String),
}

impl DeviceAuth {
    pub fn device_id(&self) -> Option<&str> {
        match self {
            DeviceAuth::Static | DeviceAuth::LocalBrowser(_) => None,
            DeviceAuth::Device(d) => Some(&d.id),
        }
    }
}

/// SHA-256, hex. The token is high-entropy and machine-generated, so this is
/// not a password hash and does not want to be a slow one: there is no
/// dictionary to run against a 256-bit random value, and a per-request KDF on
/// the auth path would be a cost paid on every call to buy nothing.
pub fn hash_token(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// A freshly minted device token. Returned exactly once, at pairing.
pub struct MintedDevice {
    pub device: PairedDevice,
    pub token: String,
}

/// Register a device and mint its token.
pub async fn register(
    db: &SqlitePool,
    name: &str,
    platform: &str,
    address: Option<&str>,
) -> AppResult<MintedDevice> {
    // Two v4 UUIDs: 256 bits, which is what makes the fast hash above the right
    // call. `simple` so the token survives being handed around as a header
    // value without anyone having to think about it.
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let id = new_id();
    let now = now_ts();
    let name = clean_name(name);
    let platform = clean_platform(platform);

    sqlx::query(
        "INSERT INTO paired_devices (id, name, platform, token_hash, created_at, last_seen_at, last_seen_ip, revoked_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, NULL)",
    )
    .bind(&id)
    .bind(&name)
    .bind(&platform)
    .bind(hash_token(&token))
    .bind(now)
    .bind(address)
    .execute(db)
    .await?;

    let device = sqlx::query_as::<_, PairedDevice>(&format!(
        "SELECT {DEVICE_COLS} FROM paired_devices WHERE id = ?1"
    ))
    .bind(&id)
    .fetch_one(db)
    .await?;

    Ok(MintedDevice { device, token })
}

/// A browser (`platform = 'web'`, the web app) unused this long is signed out
/// (web app phase 1): a tab left paired on a machine you no longer use. Phones
/// and other apps stay paired until revoked.
pub const BROWSER_IDLE_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// A working token, with the cutoff for browsers bound as `?2`.
const LIVE: &str = "revoked_at IS NULL AND NOT (platform = 'web' AND COALESCE(last_seen_at, created_at) < ?2)";

/// Resolve a presented bearer token to a live device, or `None`.
///
/// The lookup is by hash of what the caller sent, so the query's timing depends
/// on a value the caller already knows and leaks nothing about the stored one.
pub async fn authenticate(db: &SqlitePool, token: &str) -> Option<PairedDevice> {
    authenticate_at(db, token, now_ts()).await
}

async fn authenticate_at(db: &SqlitePool, token: &str, now: i64) -> Option<PairedDevice> {
    if token.trim().is_empty() {
        return None;
    }
    sqlx::query_as::<_, PairedDevice>(&format!(
        "SELECT {DEVICE_COLS} FROM paired_devices
         WHERE token_hash = ?1 AND {LIVE}"
    ))
    .bind(hash_token(token))
    .bind(now - BROWSER_IDLE_MS)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

/// Revoked by someone, not a browser signed out for being idle, with [`BROWSER_IDLE_MS`] bound as `?2`.
const REVOKED: &str = "revoked_at IS NOT NULL AND NOT (platform = 'web' AND revoked_at - COALESCE(last_seen_at, created_at) > ?2)";

/// Whether this token's device was revoked by someone, also once it is off the
/// list ([`forget`]). A browser signed out for being idle was not, and neither
/// is a token the database can't answer about.
pub async fn is_revoked(db: &SqlitePool, token: &str) -> bool {
    sqlx::query_scalar::<_, i64>(&format!(
        "SELECT 1 FROM paired_devices WHERE token_hash = ?1 AND {REVOKED}
         UNION SELECT 1 FROM forgotten_devices WHERE token_hash = ?1"
    ))
    .bind(hash_token(token))
    .bind(BROWSER_IDLE_MS)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .is_some()
}

/// Mark browsers past [`BROWSER_IDLE_MS`] revoked, so the device list shows
/// them signed out. Their tokens already stopped working ([`LIVE`]).
async fn sign_out_idle_browsers(db: &SqlitePool, now: i64) -> AppResult<()> {
    sqlx::query(
        "UPDATE paired_devices SET revoked_at = ?1
         WHERE platform = 'web' AND revoked_at IS NULL AND COALESCE(last_seen_at, created_at) < ?2",
    )
    .bind(now)
    .bind(now - BROWSER_IDLE_MS)
    .execute(db)
    .await?;
    Ok(())
}

/// Whether device `id` still holds a working token: paired and not revoked.
/// For a stream that outlives the request that authenticated it.
pub async fn is_live(db: &SqlitePool, id: &str) -> bool {
    sqlx::query_scalar::<_, i64>(&format!("SELECT 1 FROM paired_devices WHERE id = ?1 AND {LIVE}"))
        .bind(id)
        .bind(now_ts() - BROWSER_IDLE_MS)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .is_some()
}

/// How stale `last_seen_at` is allowed to get before the auth path writes.
///
/// The question the column answers is "was this device around today", and a
/// write on every request would be a database write per request of a streaming
/// chat to answer it more precisely than anyone asked.
const LAST_SEEN_INTERVAL_MS: i64 = 60_000;

pub async fn touch(db: &SqlitePool, device: &PairedDevice, address: Option<&str>) {
    let now = now_ts();
    if device.last_seen_at.is_some_and(|t| now - t < LAST_SEEN_INTERVAL_MS) {
        return;
    }
    let _ = sqlx::query(
        "UPDATE paired_devices SET last_seen_at = ?2, last_seen_ip = COALESCE(?3, last_seen_ip)
         WHERE id = ?1",
    )
    .bind(&device.id)
    .bind(now)
    .bind(address)
    .execute(db)
    .await;
}

pub async fn list(db: &SqlitePool) -> AppResult<Vec<PairedDevice>> {
    sign_out_idle_browsers(db, now_ts()).await?;
    Ok(sqlx::query_as::<_, PairedDevice>(&format!(
        "SELECT {DEVICE_COLS} FROM paired_devices ORDER BY revoked_at IS NOT NULL, created_at DESC"
    ))
    .fetch_all(db)
    .await?)
}

/// Revoke a device. Its token stops working on the next request it makes.
///
/// Idempotent, and deliberately not a delete: a user who taps revoke wants to
/// see that it happened, and a row that vanishes looks the same as a tap that
/// missed.
pub async fn revoke(db: &SqlitePool, id: &str) -> AppResult<PairedDevice> {
    sqlx::query(
        "UPDATE paired_devices SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
    )
    .bind(id)
    .bind(now_ts())
    .execute(db)
    .await?;

    sqlx::query_as::<_, PairedDevice>(&format!(
        "SELECT {DEVICE_COLS} FROM paired_devices WHERE id = ?1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("no paired device {id}")))
}

/// Remove a revoked device from the list entirely. Refuses a live one, because
/// "forget" reads like "revoke" and must not quietly be a weaker version of it:
/// deleting the row of a device that still holds a working token would leave
/// the token working with nothing on screen to revoke.
///
/// Of a device someone revoked, the token's hash stays, for good and alone: a
/// phone that was off all along must still hear "revoked" when it is back.
pub async fn forget(db: &SqlitePool, id: &str) -> AppResult<()> {
    let revoked: Option<Option<i64>> =
        sqlx::query_scalar("SELECT revoked_at FROM paired_devices WHERE id = ?1")
            .bind(id)
            .fetch_optional(db)
            .await?;
    match revoked {
        None => return Err(AppError::NotFound(format!("no paired device {id}"))),
        Some(None) => {
            return Err(AppError::Invalid(
                "sign the device out before removing it — otherwise it stays signed in with nothing left to sign out".into(),
            ))
        }
        Some(Some(_)) => {}
    }
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query(&format!("INSERT OR IGNORE INTO forgotten_devices SELECT token_hash FROM paired_devices WHERE id = ?1 AND {REVOKED}"))
        .bind(id)
        .bind(BROWSER_IDLE_MS)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM paired_devices WHERE id = ?1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn rename(db: &SqlitePool, id: &str, name: &str) -> AppResult<PairedDevice> {
    // A blank rename is a slip, not a wish for "Unnamed device": keep the old name.
    if name.chars().all(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::Invalid("a device's name can't be blank".into()));
    }
    sqlx::query("UPDATE paired_devices SET name = ?2 WHERE id = ?1")
        .bind(id)
        .bind(clean_name(name))
        .execute(db)
        .await?;
    sqlx::query_as::<_, PairedDevice>(&format!(
        "SELECT {DEVICE_COLS} FROM paired_devices WHERE id = ?1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("no paired device {id}")))
}

/// A device names itself at pairing time, and the name is drawn in the device
/// list — so it is untrusted display text. Trimmed, bounded, and stripped of
/// control characters, which is the whole of the threat here. The pairing card
/// and the log of attempts clean what an asking device calls itself with it too.
pub fn clean_name(name: &str) -> String {
    let cleaned: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    if cleaned.is_empty() {
        "Unnamed device".to_string()
    } else {
        cleaned
    }
}

fn clean_platform(platform: &str) -> String {
    let p = platform.trim().to_lowercase();
    match p.as_str() {
        "android" | "ios" | "web" | "desktop" | "linux" | "macos" | "windows" => p,
        _ => "other".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_revoked_or_forgotten_device_is_not_live() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO paired_devices (id, name, token_hash, created_at) VALUES ('d', 'p', 'h', 0)").execute(&db).await.unwrap();
        assert!(is_live(&db, "d").await);
        revoke(&db, "d").await.unwrap();
        assert!(!is_live(&db, "d").await);
        assert!(!is_live(&db, "never-paired").await);
    }

    #[tokio::test]
    async fn only_a_device_someone_revoked_is_told_so() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let phone = register(&db, "Pixel", "android", None).await.unwrap();
        let web = register(&db, "Chrome", "web", None).await.unwrap();
        assert!(!is_revoked(&db, &phone.token).await);
        assert!(!is_revoked(&db, "never-paired").await);
        revoke(&db, &phone.device.id).await.unwrap();
        assert!(is_revoked(&db, &phone.token).await);
        sign_out_idle_browsers(&db, web.device.created_at + BROWSER_IDLE_MS + 1).await.unwrap();
        assert!(!is_revoked(&db, &web.token).await, "idle is not revoked");
    }

    /// A phone that was off when it was signed out and removed still hears "revoked" when it is back; nothing else of it is kept.
    #[tokio::test]
    async fn a_device_removed_from_the_list_is_still_told_it_was_revoked() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let phone = register(&db, "Pixel", "android", None).await.unwrap();
        let web = register(&db, "Chrome", "web", None).await.unwrap();
        revoke(&db, &phone.device.id).await.unwrap();
        sign_out_idle_browsers(&db, web.device.created_at + BROWSER_IDLE_MS + 1).await.unwrap();
        for id in [&phone.device.id, &web.device.id] {
            forget(&db, id).await.unwrap();
        }
        assert!(list(&db).await.unwrap().is_empty());
        assert!(is_revoked(&db, &phone.token).await);
        assert!(authenticate(&db, &phone.token).await.is_none());
        assert!(!is_revoked(&db, &web.token).await, "idle is not revoked");
    }

    #[tokio::test]
    async fn a_blank_rename_is_refused_and_keeps_the_name() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO paired_devices (id, name, token_hash, created_at) VALUES ('d', 'Phone', 'h', 0)").execute(&db).await.unwrap();
        assert!(matches!(rename(&db, "d", "  \t ").await, Err(AppError::Invalid(_))));
        assert_eq!(list(&db).await.unwrap()[0].name, "Phone");
        assert_eq!(rename(&db, "d", " Tablet ").await.unwrap().name, "Tablet");
    }

    #[tokio::test]
    async fn a_browser_unused_for_30_days_is_signed_out_but_a_phone_is_not() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let web = register(&db, "Chrome", "web", None).await.unwrap();
        let phone = register(&db, "Pixel", "android", None).await.unwrap();
        let t0 = web.device.created_at;
        let day = 24 * 60 * 60 * 1000;
        assert!(authenticate_at(&db, &web.token, t0 + 29 * day).await.is_some(), "29 days: still in");
        assert!(authenticate_at(&db, &web.token, t0 + 31 * day).await.is_none(), "31 days unused: out");
        assert!(authenticate_at(&db, &phone.token, t0 + 400 * day).await.is_some(), "a phone stays paired");
        // Use counts from the last time it was seen, not from pairing.
        sqlx::query("UPDATE paired_devices SET last_seen_at = ?1 WHERE id = ?2").bind(t0 + 20 * day).bind(&web.device.id).execute(&db).await.unwrap();
        assert!(authenticate_at(&db, &web.token, t0 + 45 * day).await.is_some());
        assert!(authenticate_at(&db, &web.token, t0 + 51 * day).await.is_none());
        // The list shows it signed out, and is_live agrees.
        sign_out_idle_browsers(&db, t0 + 51 * day).await.unwrap();
        let rows = list(&db).await.unwrap();
        assert!(rows.iter().find(|d| d.id == web.device.id).unwrap().revoked_at.is_some());
        assert!(rows.iter().find(|d| d.id == phone.device.id).unwrap().revoked_at.is_none());
        assert!(!is_live(&db, &web.device.id).await);
    }

    #[test]
    fn hashing_is_stable_and_not_the_token() {
        let h = hash_token("abc");
        assert_eq!(h, hash_token("abc"));
        assert_ne!(h, hash_token("abd"));
        assert!(!h.contains("abc"));
        assert_eq!(h.len(), 64);
    }

    #[test]
    fn an_empty_name_still_shows_up_in_the_list() {
        assert_eq!(clean_name("   "), "Unnamed device");
        assert_eq!(clean_name(" Pixel 8 "), "Pixel 8");
    }

    /// A device chooses its own name, so the device list renders text that came
    /// off the network. Control characters are the part of that which is this
    /// layer's problem, and they are cheaper to drop once here than to remember
    /// to escape at every place the name is drawn.
    #[test]
    fn a_hostile_name_is_defanged_rather_than_rejected() {
        assert_eq!(clean_name("Pix\u{7}el\n8"), "Pixel8");
        assert_eq!(clean_name(&"x".repeat(200)).chars().count(), 60);
    }

    #[test]
    fn an_unknown_platform_is_kept_as_other_rather_than_refused() {
        assert_eq!(clean_platform("Android"), "android");
        assert_eq!(clean_platform("SailfishOS"), "other");
    }
}
