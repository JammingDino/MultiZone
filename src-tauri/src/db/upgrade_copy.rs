//! One copy of the database from before the last upgrade, beside it: an
//! upgrade that goes wrong, or an older version of the app, can go back to it.
//! Its name starts like the database's, so `own_data` keeps agents off it too.

use super::MIGRATOR;
use crate::error::AppResult;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, SqlitePool};
use std::path::{Path, PathBuf};

const COPY: &str = "multizone.db-before-upgrade";
/// There while an upgrade is under way. Left by one that failed: the copy is then from before it, and stays.
const UNDER_WAY: &str = "multizone.db-upgrading";

/// Room for the copy, for what the upgrade itself writes, and 5 GB besides.
fn room_for(size: u64, free: Option<u64>) -> bool {
    free.is_some_and(|f| f >= size.saturating_mul(2) + 5_000_000_000)
}

/// Before the migrations: copy the database if any of them is new to it. Never in the way of the upgrade itself.
pub async fn make(pool: &SqlitePool, db: &Path) {
    // No table: a new database.
    let Ok(done) = sqlx::query_scalar::<_, i64>("SELECT version FROM _sqlx_migrations").fetch_all(pool).await else { return };
    if done.is_empty() || MIGRATOR.iter().all(|m| done.contains(&m.version)) {
        return;
    }
    let (copy, under_way) = (db.with_file_name(COPY), db.with_file_name(UNDER_WAY));
    if under_way.exists() && copy.exists() {
        return;
    }
    let size = std::fs::metadata(db).map_or(0, |m| m.len());
    let free = crate::goals::free_bytes(db.parent().unwrap_or(db)).await;
    if !room_for(size, free) {
        tracing::warn!("no copy of the database before this upgrade: it is {size} bytes, and {free:?} are free");
        return;
    }
    let part = db.with_file_name(format!("{COPY}.part"));
    let made: AppResult<()> = async {
        // Everything into the one file: the copy is of that alone.
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(pool).await?;
        tokio::fs::copy(db, &part).await?;
        std::fs::rename(&part, &copy)?;
        std::fs::write(&under_way, "")?;
        Ok(())
    }
    .await;
    if let Err(e) = made {
        let _ = std::fs::remove_file(&part);
        tracing::warn!("no copy of the database before this upgrade: {e}");
    }
}

/// The upgrade went well.
pub fn finished(db: &Path) {
    let _ = std::fs::remove_file(db.with_file_name(UNDER_WAY));
}

pub fn remove(folder: &Path) {
    for f in [COPY.to_string(), format!("{COPY}.part"), UNDER_WAY.to_string()] {
        let _ = std::fs::remove_file(folder.join(f));
    }
}

/// A chat is being encrypted: a copy that still holds it readable goes.
pub async fn forget_if_readable(db: &SqlitePool, root: &str) {
    let copy: PathBuf = db.connect_options().get_filename().with_file_name(COPY);
    if !copy.exists() {
        return;
    }
    let readable: AppResult<bool> = async {
        let mut c = SqliteConnectOptions::new().filename(&copy).read_only(true).immutable(true).connect().await?;
        Ok(sqlx::query_scalar(&crate::chat_lock::seal::readable_sql()).bind(root).bind(crate::chat_lock::LOCKED_TITLE).fetch_one(&mut c).await?)
    }
    .await;
    if !matches!(readable, Ok(false)) {
        let _ = std::fs::remove_file(&copy);
    }
}

/// How to go back, for the message that says the app can't start.
pub fn how_to_go_back(folder: &Path) -> Option<String> {
    let copy = folder.join(COPY);
    let made: chrono::DateTime<chrono::Local> = std::fs::metadata(&copy).ok()?.modified().ok()?.into();
    Some(format!(
        "Your data as it was before the last update ({}) is kept in:\n{}\n\nTo go back to it, move multizone.db, multizone.db-wal and multizone.db-shm out of that folder, \
         rename the copy to multizone.db, and open the version of MultiZone you had before. What you did since then is not in the copy.",
        made.format("%-d %b %Y %H:%M"),
        copy.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_made_only_with_plenty_of_room() {
        let gb = 1_000_000_000;
        assert!(room_for(2 * gb, Some(9 * gb)));
        assert!(!room_for(2 * gb, Some(8 * gb)) && !room_for(1, None));
    }

    /// A database from before the newest migration, with a chat in it.
    async fn older(dir: &Path) -> SqlitePool {
        let db = crate::db::init(dir).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'Secret plans', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("DELETE FROM _sqlx_migrations WHERE version = (SELECT MAX(version) FROM _sqlx_migrations)").execute(&db).await.unwrap();
        db
    }

    #[tokio::test]
    async fn an_upgrade_keeps_one_copy_from_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let (file, copy) = (dir.path().join("multizone.db"), dir.path().join(COPY));
        let db = crate::db::init(dir.path()).await.unwrap();
        make(&db, &file).await;
        assert!(!copy.exists() && how_to_go_back(dir.path()).is_none(), "a new database, and an ordinary start: no copy");
        db.close().await;

        let db = older(dir.path()).await;
        make(&db, &file).await;
        assert!(copy.exists() && how_to_go_back(dir.path()).unwrap().contains(COPY));
        let read = SqliteConnectOptions::new().filename(&copy).read_only(true).immutable(true);
        let title: String = sqlx::query_scalar("SELECT title FROM chats").fetch_one(&mut read.connect().await.unwrap()).await.unwrap();
        assert_eq!(title, "Secret plans", "what was still in the log is in it");

        // That upgrade failed part-way: the next start must not put the half-done one in its place.
        let before = std::fs::metadata(&copy).unwrap().modified().unwrap();
        sqlx::query("DELETE FROM chats").execute(&db).await.unwrap();
        make(&db, &file).await;
        assert_eq!(std::fs::metadata(&copy).unwrap().modified().unwrap(), before);
        finished(&file);
        make(&db, &file).await;
        assert_ne!(std::fs::metadata(&copy).unwrap().modified().unwrap(), before, "the next upgrade's takes its place");
        remove(dir.path());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().contains("upgrad")).count(), 0);
    }

    #[tokio::test]
    async fn a_copy_does_not_keep_a_locked_chat_readable() {
        let dir = tempfile::tempdir().unwrap();
        let (file, copy) = (dir.path().join("multizone.db"), dir.path().join(COPY));
        let db = older(dir.path()).await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('sealed', ?1, 0, 0)").bind(crate::chat_lock::LOCKED_TITLE).execute(&db).await.unwrap();
        make(&db, &file).await;
        forget_if_readable(&db, "sealed").await;
        assert!(copy.exists(), "it was encrypted there already");
        forget_if_readable(&db, "c").await;
        assert!(!copy.exists());
    }
}
