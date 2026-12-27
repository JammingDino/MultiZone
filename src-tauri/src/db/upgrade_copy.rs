//! One copy of the database from before the last upgrade, beside it: an
//! upgrade that goes wrong, or an older version of the app, can go back to it.
//! Its name starts like the database's, so `own_data` keeps agents off it too.

use super::MIGRATOR;
use crate::error::AppResult;
use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{ConnectOptions, Connection, SqlitePool};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const COPY: &str = "multizone.db-before-upgrade";
/// There while an upgrade is under way. Left by one that failed: the copy is then from before it, and stays.
const UNDER_WAY: &str = "multizone.db-upgrading";
/// There when the last upgrade made no copy: one that is there is from an earlier upgrade.
const NOT_COPIED: &str = "multizone.db-upgrade-not-copied";

/// An upgrade is on its way, copy and all (`updating`).
static UPGRADING: AtomicBool = AtomicBool::new(false);
pub fn upgrading() -> bool {
    UPGRADING.load(Ordering::Relaxed)
}

/// Kept this long: by then nobody goes back, and what was deleted since must not stay readable in it.
const KEEP: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

/// Room for the copy, for what the upgrade itself writes, and 5 GB besides.
fn room_for(size: u64, free: Option<u64>) -> bool {
    free.is_some_and(|f| f >= size.saturating_mul(2) + 5_000_000_000)
}

/// Before the migrations: copy the database if any of them is new to it. Never in the way of the upgrade itself.
pub async fn make(pool: &SqlitePool, db: &Path) {
    // No table: a new database.
    let Ok(done) = sqlx::query_scalar::<_, i64>("SELECT version FROM _sqlx_migrations").fetch_all(pool).await else { return };
    if done.is_empty() {
        return;
    }
    if MIGRATOR.iter().all(|m| done.contains(&m.version)) {
        forget_if_old(&db.with_file_name(COPY)).await;
        return;
    }
    UPGRADING.store(true, Ordering::Relaxed);
    let (copy, under_way) = (db.with_file_name(COPY), db.with_file_name(UNDER_WAY));
    // Half upgraded already: a copy of that is no way back. The mark alone says nothing: the copy was put back since.
    if under_way.exists() && (copy.exists() || db.with_file_name(NOT_COPIED).exists()) {
        return;
    }
    let skipped = || {
        let _ = std::fs::write(&under_way, "");
        let _ = std::fs::write(db.with_file_name(NOT_COPIED), "");
    };
    let size = std::fs::metadata(db).map_or(0, |m| m.len());
    let free = crate::goals::free_bytes(db.parent().unwrap_or(db)).await;
    if !room_for(size, free) {
        tracing::warn!("no copy of the database before this upgrade: it is {size} bytes, and {free:?} are free");
        skipped();
        return;
    }
    let part = db.with_file_name(format!("{COPY}.part"));
    let made: AppResult<()> = async {
        // Everything into the one file: the copy is of that alone.
        let (busy, ..): (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)").fetch_one(pool).await?;
        if busy != 0 {
            return Err(crate::error::AppError::Other("something else is reading the database".into()));
        }
        tokio::fs::copy(db, &part).await?;
        // On the disk before it has its name, or a power cut could leave a copy with nothing in it. Windows wants a file
        // that is open to write for that. Not on this thread: it can take a while, and `updating` has to get its turn.
        let f = tokio::fs::OpenOptions::new().write(true).open(&part).await?.into_std().await;
        tokio::task::spawn_blocking(move || {
            // A copied file can keep the date of the first one: its age counts from now.
            f.set_modified(std::time::SystemTime::now())?;
            f.sync_all()
        })
        .await
        .map_err(|e| crate::error::AppError::Other(e.to_string()))??;
        std::fs::rename(&part, &copy)?;
        std::fs::write(&under_way, "")?;
        let _ = std::fs::remove_file(db.with_file_name(NOT_COPIED));
        Ok(())
    }
    .await;
    if let Err(e) = made {
        let _ = std::fs::remove_file(&part);
        tracing::warn!("no copy of the database before this upgrade: {e}");
        skipped();
    }
}

/// The upgrade went well.
pub fn finished(db: &Path) {
    UPGRADING.store(false, Ordering::Relaxed);
    let _ = std::fs::remove_file(db.with_file_name(UNDER_WAY));
}

pub fn remove(folder: &Path) {
    for f in [COPY.to_string(), format!("{COPY}.part"), UNDER_WAY.to_string(), NOT_COPIED.to_string()] {
        let _ = std::fs::remove_file(folder.join(f));
    }
}

/// An ordinary start. shortcut: only at a start, so an app left open for weeks keeps it until the next one.
async fn forget_if_old(copy: &Path) {
    let age = std::fs::metadata(copy).ok().filter(|m| m.len() > 0).and_then(|m| m.modified().ok()?.elapsed().ok());
    if age.is_some_and(|a| a > KEEP) {
        delete(copy).await;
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
        let found = sqlx::query_scalar(&crate::chat_lock::seal::readable_sql()).bind(root).bind(crate::chat_lock::LOCKED_TITLE).fetch_one(&mut c).await;
        // Windows deletes no file that is still open.
        c.close().await?;
        Ok(found?)
    }
    .await;
    if !matches!(readable, Ok(false)) {
        delete(&copy).await;
    }
}

/// Delete it, also when something (a virus scanner, a backup) has it open for a moment.
async fn delete(file: &Path) {
    for wait in [50, 200, 1000, 3000, 0] {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && wait > 0 => tokio::time::sleep(std::time::Duration::from_millis(wait)).await,
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::error!("{} can't be deleted ({e}): emptied instead", file.display());
                if let Err(e) = std::fs::File::options().write(true).truncate(true).open(file) {
                    tracing::error!("nor emptied: {e}");
                }
            }
            _ => return,
        }
    }
}

/// How to go back, for the message that says the app can't start. `damaged`: to the copy alone, with this version.
pub fn how_to_go_back(folder: &Path, damaged: bool) -> Option<String> {
    let copy = folder.join(COPY);
    let there = std::fs::metadata(&copy).ok().filter(|m| m.len() > 0)?; // emptied where it could not be deleted
    let made: chrono::DateTime<chrono::Local> = there.modified().ok()?.into();
    let which = if folder.join(NOT_COPIED).exists() { "an earlier update, not the last one," } else { "the last update" };
    Some(format!(
        "Your data as it was before {which} ({}) is kept in:\n{}\n\nTo go back to it, move multizone.db, multizone.db-wal and multizone.db-shm out of that folder, \
         rename the copy to multizone.db, and open {}. What you did since then is not in the copy.",
        made.format("%-d %b %Y %H:%M"),
        copy.display(),
        if damaged { "MultiZone again" } else { "the version of MultiZone you had before" }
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
        assert!(!copy.exists() && how_to_go_back(dir.path(), false).is_none(), "a new database, and an ordinary start: no copy");
        db.close().await;

        let db = older(dir.path()).await;
        make(&db, &file).await;
        assert!(copy.exists() && how_to_go_back(dir.path(), false).unwrap().contains(COPY));
        let read = SqliteConnectOptions::new().filename(&copy).read_only(true).immutable(true);
        let title: String = sqlx::query_scalar("SELECT title FROM chats").fetch_one(&mut read.connect().await.unwrap()).await.unwrap();
        assert_eq!(title, "Secret plans", "what was still in the log is in it");

        // That upgrade failed part-way: the next start must not put the half-done one in its place.
        let before = std::fs::metadata(&copy).unwrap().modified().unwrap();
        sqlx::query("DELETE FROM chats").execute(&db).await.unwrap();
        make(&db, &file).await;
        assert_eq!(std::fs::metadata(&copy).unwrap().modified().unwrap(), before);
        // Gone back by hand: the copy is the database now, and the next upgrade needs one of its own.
        std::fs::remove_file(&copy).unwrap();
        make(&db, &file).await;
        assert!(copy.exists(), "the mark that is left is not in its way");
        finished(&file);
        make(&db, &file).await;
        assert_ne!(std::fs::metadata(&copy).unwrap().modified().unwrap(), before, "the next upgrade's takes its place");
        remove(dir.path());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().contains("upgrad")).count(), 0);
    }

    #[tokio::test]
    async fn the_copy_goes_after_a_week() {
        let dir = tempfile::tempdir().unwrap();
        let (file, copy) = (dir.path().join("multizone.db"), dir.path().join(COPY));
        let aged = |file: &Path, days: u64| {
            let then = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 24 * 60 * 60);
            std::fs::File::options().write(true).open(file).unwrap().set_modified(then).unwrap();
        };
        let db = older(dir.path()).await;
        aged(&file, 8);
        make(&db, &file).await;
        assert!(std::fs::metadata(&copy).unwrap().modified().unwrap().elapsed().unwrap() < KEEP, "its age counts from the upgrade");
        db.close().await;

        // Ordinary starts, with nothing to upgrade.
        let other = tempfile::tempdir().unwrap();
        let db = crate::db::init(other.path()).await.unwrap();
        aged(&copy, 6);
        make(&db, &file).await;
        assert!(copy.exists(), "still a way back");
        aged(&copy, 8);
        make(&db, &file).await;
        assert!(!copy.exists());
    }

    #[tokio::test]
    async fn an_older_copy_is_not_called_the_last_ones() {
        let dir = tempfile::tempdir().unwrap();
        let (file, copy) = (dir.path().join("multizone.db"), dir.path().join(COPY));
        let db = older(dir.path()).await;
        std::fs::write(&copy, "from an earlier upgrade").unwrap();
        // The copy can't be made: its place is taken by a folder.
        std::fs::create_dir(dir.path().join(format!("{COPY}.part"))).unwrap();
        make(&db, &file).await;
        finished(&file);
        assert_eq!(std::fs::read(&copy).unwrap(), b"from an earlier upgrade");
        assert!(how_to_go_back(dir.path(), false).unwrap().contains("before an earlier update, not the last one"));
        std::fs::remove_dir(dir.path().join(format!("{COPY}.part"))).unwrap();
        make(&db, &file).await;
        assert!(how_to_go_back(dir.path(), false).unwrap().contains("before the last update"));
    }

    #[tokio::test]
    async fn no_copy_without_what_is_still_in_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("multizone.db");
        let db = older(dir.path()).await;
        // A reader holds the log: not everything can be put into the one file.
        let mut other = SqliteConnectOptions::new().filename(&file).connect().await.unwrap();
        sqlx::query("BEGIN").execute(&mut other).await.unwrap();
        sqlx::query("SELECT COUNT(*) FROM chats").execute(&mut other).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('d', 'Late', 0, 0)").execute(&db).await.unwrap();
        // The reader never lets go, so the app's ten seconds of patience end the same way as a moment's.
        let brief = SqliteConnectOptions::new().filename(&file).busy_timeout(std::time::Duration::from_millis(100));
        let brief = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(brief).await.unwrap();
        make(&brief, &file).await;
        assert!(!dir.path().join(COPY).exists() && how_to_go_back(dir.path(), false).is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_copy_that_is_held_for_a_moment_still_goes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(COPY);
        std::fs::write(&file, "readable").unwrap();
        let may = |mode| std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        may(0o500);
        let (_, ()) = tokio::join!(delete(&file), async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            may(0o700);
        });
        assert!(!file.exists());
        std::fs::write(&file, "readable").unwrap();
        may(0o500);
        delete(&file).await;
        may(0o700);
        assert_eq!(std::fs::read(&file).unwrap(), b"", "never left readable");
        assert!(how_to_go_back(dir.path(), false).is_none(), "an empty one is no way back");
    }

    #[tokio::test]
    async fn a_copy_does_not_keep_a_locked_chat_readable() {
        let dir = tempfile::tempdir().unwrap();
        let (file, copy) = (dir.path().join("multizone.db"), dir.path().join(COPY));
        let db = older(dir.path()).await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('sealed', ?1, 0, 0)").bind(crate::chat_lock::LOCKED_TITLE).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('noted', ?1, 0, 0)").bind(crate::chat_lock::LOCKED_TITLE).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO work_notes (id, session_id, author_chat_id, author_name, text, created_at) VALUES ('w', 'noted', 'noted', 'n', 'Secret plans', 0)").execute(&db).await.unwrap();
        make(&db, &file).await;
        let made = std::fs::read(&copy).unwrap();
        forget_if_readable(&db, "sealed").await;
        assert!(copy.exists(), "it was encrypted there already");
        forget_if_readable(&db, "noted").await;
        assert!(!copy.exists(), "what its team wrote is readable in it");
        std::fs::write(&copy, made).unwrap();
        forget_if_readable(&db, "c").await;
        assert!(!copy.exists());
    }
}
