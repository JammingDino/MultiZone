//! A database SQLite finds damaged. It is never repaired or deleted here: the user may have it renamed, and start with a new one.

use crate::error::AppError;
use std::path::{Path, PathBuf};

/// Starts like the database's name, so `own_data` keeps agents off it too.
const ASIDE: &str = "multizone.db-damaged-";

/// SQLite's own word for it ("malformed", "not a database"), wherever in the start it came up. Locked, full, unreadable or
/// newer is not damaged.
pub fn is_damage(e: &AppError) -> bool {
    let mut next: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(e) = next {
        if let Some(sqlx::Error::Database(d)) = e.downcast_ref::<sqlx::Error>() {
            // The low byte is the kind, the rest says where.
            return d.code().and_then(|c| c.parse::<i64>().ok()).is_some_and(|c| matches!(c & 0xff, 11 | 26));
        }
        next = e.source();
    }
    false
}

/// A name for the damaged file that nothing there has.
pub fn free_name(folder: &Path) -> PathBuf {
    let day = chrono::Local::now().format("%Y-%m-%d");
    let taken = |name: &str| std::fs::read_dir(folder).into_iter().flatten().flatten().any(|f| f.file_name().to_string_lossy().starts_with(name));
    let name = (1..).map(|n| if n == 1 { format!("{ASIDE}{day}") } else { format!("{ASIDE}{day}-{n}") }).find(|n| !taken(n)).unwrap_or_default();
    folder.join(name)
}

/// Renames the database, its log and the copy from before the last upgrade, which the next one would replace: all, or none.
pub fn move_aside(folder: &Path, to: &Path) -> std::io::Result<()> {
    let named = |base: &Path, end: &str| PathBuf::from(format!("{}{end}", base.display()));
    let from = folder.join("multizone.db");
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    // The database last: a new one must never find the old log beside it.
    for end in ["-wal", "-shm", "-before-upgrade", ""] {
        let (a, b) = (named(&from, end), named(to, end));
        if !a.exists() && !end.is_empty() {
            continue;
        }
        if let Err(e) = rename(&a, &b) {
            for (a, b) in done.iter().rev() {
                let _ = rename(b, a);
            }
            return Err(e);
        }
        done.push((a, b));
    }
    Ok(())
}

/// Never over another file. Windows refuses while anything (a virus scanner) has it open: tried for a few seconds.
fn rename(a: &Path, b: &Path) -> std::io::Result<()> {
    if b.exists() {
        return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, format!("{} is there already", b.display())));
    }
    for wait in [100, 400, 1500] {
        match std::fs::rename(a, b) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(wait)),
            r => return r,
        }
    }
    std::fs::rename(a, b)
}

/// A damaged database is kept here. What the new one doesn't know (recordings, plans, outputs) may belong to it, so nothing is swept.
pub fn kept(folder: &Path) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|f| f.file_name().to_string_lossy().starts_with(ASIDE))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn start(dir: &Path) -> Result<sqlx::SqlitePool, AppError> {
        crate::db::init(dir).await
    }

    #[tokio::test]
    async fn a_damaged_database_is_told_from_every_other_trouble() {
        let dir = tempfile::tempdir().unwrap();
        start(dir.path()).await.unwrap().close().await;

        // Not a database at all, and one whose pages are overwritten. A folder each: a start that failed may still be closing its file.
        let mut bad = std::fs::read(dir.path().join("multizone.db")).unwrap();
        bad[100..8000].fill(0xee);
        for bytes in [vec![7u8; 20_000], bad] {
            let hurt = tempfile::tempdir().unwrap();
            std::fs::write(hurt.path().join("multizone.db"), bytes).unwrap();
            assert!(is_damage(&start(hurt.path()).await.unwrap_err()));
        }

        let db = start(dir.path()).await.unwrap();
        // From a newer version.
        sqlx::query("INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) VALUES (999999, 'x', 1, x'00', 0)").execute(&db).await.unwrap();
        assert!(!is_damage(&start(dir.path()).await.unwrap_err()));
        // Held by another program, and no room.
        let mut a = db.begin_with(crate::db::WRITE).await.unwrap();
        let mut b = db.acquire().await.unwrap();
        sqlx::query("PRAGMA busy_timeout = 1").execute(&mut *b).await.unwrap();
        assert!(!is_damage(&sqlx::query("DELETE FROM chats").execute(&mut *b).await.unwrap_err().into()));
        sqlx::query("PRAGMA max_page_count = 1").execute(&mut *a).await.unwrap();
        assert!(!is_damage(&sqlx::query("CREATE TABLE t AS SELECT zeroblob(9000000)").execute(&mut *a).await.unwrap_err().into()));
        assert!(!is_damage(&std::io::Error::from(std::io::ErrorKind::PermissionDenied).into()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let other = tempfile::tempdir().unwrap();
            std::fs::set_permissions(other.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
            assert!(!is_damage(&start(other.path()).await.unwrap_err()));
            std::fs::set_permissions(other.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    #[tokio::test]
    async fn a_damaged_database_is_kept_whole_beside_the_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        let fill = || for (n, words) in [("multizone.db", "bad"), ("multizone.db-wal", "log"), ("multizone.db-shm", "shm"), ("multizone.db-before-upgrade", "copy")] {
            std::fs::write(at(n), words).unwrap();
        };
        fill();
        let to = free_name(dir.path());
        assert!(!kept(dir.path()));
        move_aside(dir.path(), &to).unwrap();
        let read = |end: &str| std::fs::read_to_string(format!("{}{end}", to.display())).unwrap();
        assert_eq!([read(""), read("-wal"), read("-shm"), read("-before-upgrade")], ["bad", "log", "shm", "copy"]);
        assert!(kept(dir.path()) && !at("multizone.db").exists() && !at("multizone.db-wal").exists());

        // Again the same day: another name. A name that is taken changes nothing.
        fill();
        assert_ne!(free_name(dir.path()), to);
        assert!(move_aside(dir.path(), &to).is_err());
        assert_eq!((read(""), std::fs::read_to_string(at("multizone.db")).unwrap(), std::fs::read_to_string(at("multizone.db-wal")).unwrap()), ("bad".into(), "bad".into(), "log".into()));
        // The new one starts last: one still closing could write over a file made under its name.
        let next = free_name(dir.path());
        move_aside(dir.path(), &next).unwrap();
        start(dir.path()).await.expect("a new one").close().await;
        assert_eq!((read(""), std::fs::read_to_string(&next).unwrap()), ("bad".into(), "bad".into()));
    }
}
