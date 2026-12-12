//! Secrets that must not sit in the database as plain text: an IMAP app
//! password, a Google refresh token (docs/TRIGGERS.md, docs/GOOGLE.md §4).
//!
//! On macOS they go to the login keychain, one generic password per key under
//! the service "MultiZone" (with the profile's name for a test profile, so a
//! harness instance never reads the real app's). Elsewhere (the phone, Linux,
//! Windows) and with `MULTIZONE_SECRETS=db` they fall back to the `secrets`
//! table. shortcut: the fallback is plain text like provider keys; seal it with
//! the phone-keystore approach when that lands.

use crate::error::AppResult;
#[cfg(target_os = "macos")]
use crate::error::AppError;
use sqlx::SqlitePool;

fn use_keychain() -> bool {
    cfg!(target_os = "macos") && std::env::var("MULTIZONE_SECRETS").map_or(true, |v| v != "db")
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn service() -> String {
    match crate::util::profile() {
        Some(p) => format!("MultiZone ({p})"),
        None => "MultiZone".into(),
    }
}

pub async fn set(db: &SqlitePool, key: &str, value: &str) -> AppResult<()> {
    if use_keychain() {
        #[cfg(target_os = "macos")]
        {
            let (s, k, v) = (service(), key.to_string(), value.to_string());
            return tokio::task::spawn_blocking(move || {
                security_framework::passwords::set_generic_password(&s, &k, v.as_bytes())
            })
            .await
            .map_err(|e| AppError::Other(e.to_string()))?
            .map_err(|e| AppError::Other(format!("couldn't save to the keychain: {e}")));
        }
    }
    sqlx::query("INSERT INTO secrets (key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at")
        .bind(key)
        .bind(value)
        .bind(crate::commands::now_ts())
        .execute(db)
        .await?;
    Ok(())
}

pub async fn get(db: &SqlitePool, key: &str) -> AppResult<Option<String>> {
    if use_keychain() {
        #[cfg(target_os = "macos")]
        {
            let (s, k) = (service(), key.to_string());
            let got = tokio::task::spawn_blocking(move || security_framework::passwords::get_generic_password(&s, &k))
                .await
                .map_err(|e| AppError::Other(e.to_string()))?;
            return Ok(got.ok().map(|b| String::from_utf8_lossy(&b).into_owned()));
        }
    }
    Ok(sqlx::query_scalar("SELECT value FROM secrets WHERE key = ?1").bind(key).fetch_optional(db).await?)
}

pub async fn delete(db: &SqlitePool, key: &str) -> AppResult<()> {
    if use_keychain() {
        #[cfg(target_os = "macos")]
        {
            let (s, k) = (service(), key.to_string());
            let _ = tokio::task::spawn_blocking(move || security_framework::passwords::delete_generic_password(&s, &k)).await;
            return Ok(());
        }
    }
    sqlx::query("DELETE FROM secrets WHERE key = ?1").bind(key).execute(db).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_database_fallback_round_trips() {
        std::env::set_var("MULTIZONE_SECRETS", "db");
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        assert_eq!(get(&db, "k").await.unwrap(), None);
        set(&db, "k", "one").await.unwrap();
        set(&db, "k", "two").await.unwrap();
        assert_eq!(get(&db, "k").await.unwrap().as_deref(), Some("two"));
        delete(&db, "k").await.unwrap();
        assert_eq!(get(&db, "k").await.unwrap(), None);
    }

    /// The real keychain, under a throwaway service name. Run alone:
    /// `cargo test --lib keychain_round_trip -- --ignored` (writes, reads and
    /// deletes one item in the login keychain).
    #[cfg(target_os = "macos")]
    #[tokio::test]
    #[ignore]
    async fn keychain_round_trip() {
        std::env::remove_var("MULTIZONE_SECRETS");
        std::env::set_var("MULTIZONE_PROFILE", "keychain-test");
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        set(&db, "probe", "s3cret").await.unwrap();
        assert_eq!(get(&db, "probe").await.unwrap().as_deref(), Some("s3cret"));
        let in_db: Option<String> = sqlx::query_scalar("SELECT value FROM secrets").fetch_optional(&db).await.unwrap();
        assert_eq!(in_db, None, "nothing in the database");
        delete(&db, "probe").await.unwrap();
        assert_eq!(get(&db, "probe").await.unwrap(), None);
    }
}
