pub mod damaged;
pub mod models;
pub mod upgrade_copy;
#[cfg(test)]
mod upgrade_tests;

use crate::error::{AppError, AppResult};
use sha2::{Digest, Sha384};
use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::Path;
use std::time::Duration;

/// How every transaction here begins (a test below keeps it so). A plain one takes the write lock only at its first
/// write, and SQLite refuses that at once ("database is locked", no busy timeout) if anything else wrote since
/// the read; this one waits its turn up front.
pub const WRITE: &str = "BEGIN IMMEDIATE";

/// `pub(crate)` so tests elsewhere can build a migrated in-memory pool against
/// the real schema rather than a hand-written approximation of it.
pub(crate) static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Whether text taken out of the two search indexes (messages; the second brain's) is wiped from them or only marked deleted. SQLite remembers it, and
/// wiping makes each delete slower, so it is on only inside the transaction that deletes a chat.
pub async fn wipe_search_words(tx: &mut sqlx::SqliteConnection, on: bool) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO messages_fts(messages_fts, rank) VALUES ('secure-delete', ?1)").bind(on).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO kb_chunks_fts(kb_chunks_fts, rank) VALUES ('secure-delete', ?1)").bind(on).execute(tx).await?;
    Ok(())
}

/// Quitting: the database as only the caller has it from now on. What others are writing is finished first; whatever they
/// would write later is refused, or an answer's last step could come in readable after its locked chat was encrypted.
pub async fn only_ours(db: &SqlitePool) -> SqlitePool {
    // Opened before the other is closed: without it nothing could be encrypted at all.
    let ours = SqlitePoolOptions::new().connect_with(db.connect_options().as_ref().clone()).await;
    let Ok(ours) = ours else { return db.clone() };
    let closed = async {
        db.close().await;
        // sqlx 0.8.6 answers while a connection may still be in use: each idle one it closes counts as one given back.
        while db.size() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    // Not for ever: a long read (a backup) writes nothing.
    let _ = tokio::time::timeout(Duration::from_millis(200), closed).await;
    ours
}

/// Fold the write-ahead log into the database and empty it: it still holds the text a chat had before it was
/// encrypted or deleted. shortcut: given up after a second when others are busy; the log is then overwritten as the
/// app goes on writing. Try again later if that turns out to be common.
pub async fn empty_log(db: &SqlitePool) {
    let done: Result<(), sqlx::Error> = async {
        let mut c = db.acquire().await?;
        // Everyone who writes waits behind this one, so not for the usual ten seconds.
        sqlx::query("PRAGMA busy_timeout = 1000").execute(&mut *c).await?;
        let folded = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&mut *c).await;
        sqlx::query("PRAGMA busy_timeout = 10000").execute(&mut *c).await?;
        folded.map(|_| ())
    }
    .await;
    if let Err(e) = done {
        tracing::warn!("could not empty the database's log: {e}");
    }
}

fn sha384(s: &str) -> Vec<u8> {
    Sha384::digest(s.as_bytes()).to_vec()
}

/// Repair migration checksums that differ from ours only in line endings.
///
/// `sqlx::migrate!` hashes each migration's raw bytes at compile time and
/// records that hash in `_sqlx_migrations` when the migration first runs. Git's
/// `core.autocrlf` means two machines can check the same commit out with
/// different line endings, so binaries built on different machines embed
/// different checksums for byte-identical SQL. The second binary then refuses
/// to open the first one's database and `init` fails with
/// `Migrate(VersionMismatch(v))` — which, happening inside Tauri's `setup()`,
/// looks to the user like the window opening and instantly closing.
///
/// `.gitattributes` pins `*.sql` to LF so builds agree from now on, but
/// databases created by earlier builds still carry the old checksums. For every
/// applied migration whose stored checksum disagrees with ours, we re-hash our
/// embedded SQL under both conventions. A match proves the SQL is identical
/// apart from line endings, so the stored value is safe to rewrite in place.
///
/// A checksum matching neither convention means the migration's content genuinely
/// changed after being applied. That is left untouched so `run()` still reports
/// it — silently accepting it would hide a real schema divergence.
async fn repair_line_ending_checksums(pool: &SqlitePool) -> AppResult<()> {
    // Absent on a fresh database, where there is nothing to repair.
    let table: Option<(String,)> =
        sqlx::query_as("SELECT name FROM sqlite_master WHERE type='table' AND name='_sqlx_migrations'")
            .fetch_optional(pool)
            .await?;
    if table.is_none() {
        return Ok(());
    }

    for m in MIGRATOR.iter() {
        let stored: Option<(Vec<u8>,)> =
            sqlx::query_as("SELECT checksum FROM _sqlx_migrations WHERE version = ?")
                .bind(m.version)
                .fetch_optional(pool)
                .await?;
        // Not applied yet: `run()` will apply it and record our checksum.
        let Some((stored,)) = stored else { continue };
        if stored == m.checksum.as_ref() {
            continue;
        }

        let lf = m.sql.replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        if stored == sha384(&lf) || stored == sha384(&crlf) {
            sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = ?")
                .bind(m.checksum.as_ref())
                .bind(m.version)
                .execute(pool)
                .await?;
            tracing::warn!(
                "migration {} ({}): repaired a checksum that differed only in line endings",
                m.version,
                m.description
            );
        }
    }
    Ok(())
}

/// Refuse a database written by a newer build, in words that name the remedy.
///
/// sqlx already refuses it — `run()` reports `VersionMissing` for a migration
/// the database has applied and this binary has never heard of — but it says
/// "migration 37 was previously applied but is missing in the resolved
/// migrations", which describes sqlx's bookkeeping rather than the user's
/// situation. The situation is that they are holding an old copy.
///
/// Reachable in ordinary use now that the updater ships: a rollback, a machine
/// restored from a backup, a second install someone never updated, or simply
/// opening the older build still sitting in Downloads. Refusing is correct and
/// stays; only the sentence changes.
///
/// Checked before the migrator runs so the message is ours rather than
/// whichever migration sqlx happened to trip on first.
async fn check_not_from_newer_build(pool: &SqlitePool) -> AppResult<()> {
    // Absent on a fresh database, which is by definition not from the future.
    let table: Option<(String,)> =
        sqlx::query_as("SELECT name FROM sqlite_master WHERE type='table' AND name='_sqlx_migrations'")
            .fetch_optional(pool)
            .await?;
    if table.is_none() {
        return Ok(());
    }

    // MAX over an empty table is one NULL row, not zero rows.
    let applied: Option<i64> = sqlx::query_scalar("SELECT MAX(version) FROM _sqlx_migrations")
        .fetch_one(pool)
        .await?;
    let Some(applied) = applied else {
        return Ok(());
    };

    let ours = MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0);
    if applied > ours {
        return Err(AppError::DatabaseFromNewerBuild {
            running: env!("CARGO_PKG_VERSION").to_string(),
            ours,
            applied,
        });
    }
    Ok(())
}

pub async fn init(app_data_dir: &Path) -> AppResult<SqlitePool> {
    let db_path = app_data_dir.join("multizone.db");

    // Use filename() directly to avoid Windows path issues with sqlite:// URL formatting.
    let options = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true)
        .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
        // WAL permits one writer at a time. With perspective zones now writing
        // concurrently with the primary turn, make a blocked writer wait for the
        // lock instead of failing immediately with SQLITE_BUSY.
        .busy_timeout(Duration::from_secs(10))
        // What is deleted or encrypted is wiped from the file, not left readable in its free pages.
        // shortcut: a stray copy can stay in a page SQLite rebuilt earlier; "Compact the database" clears those.
        .pragma("secure_delete", "ON")
        .foreign_keys(true);

    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        // Each open connection keeps a page cache (up to 2 MB). The default lets an idle one
        // sit for 10 minutes after a burst; a minute is plenty and reopening costs about a millisecond.
        .idle_timeout(Duration::from_secs(60))
        .connect_with(options)
        .await?;

    // Both run before the migrator: the first because it rejects the whole
    // database on the first checksum it disagrees with, the second so a
    // downgrade is reported in our words rather than sqlx's.
    repair_line_ending_checksums(&pool).await?;
    check_not_from_newer_build(&pool).await?;

    upgrade_copy::make(&pool, &db_path).await;
    MIGRATOR.run(&pool).await?;
    crate::sandbox::store_real_folders(&pool).await?;
    if let Err(e) = crate::usage_history::keep_sums(&pool).await {
        tracing::warn!("spending limits after the update: {e}"); // tried again at the next start
    }
    upgrade_copy::finished(&db_path);

    Ok(pool)
}

#[cfg(test)]
mod tests {
    use crate::db::models::Chat;
    use sqlx::sqlite::SqlitePoolOptions;

    /// Every transaction in this app writes, so each takes its turn up front, whatever its first statement is ([`super::WRITE`]).
    #[test]
    fn every_transaction_waits_its_turn_up_front() {
        fn plain(dir: &std::path::Path, found: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let path = e.unwrap().path();
                if path.is_dir() {
                    plain(&path, found);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    let src = std::fs::read_to_string(&path).unwrap();
                    found.extend(src.lines().zip(1..).filter(|(l, _)| l.contains(concat!(".begin", "()"))).map(|(_, n)| format!("{}:{n}", path.display())));
                }
            }
        }
        let mut found = vec![];
        plain(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")), &mut found);
        assert!(found.is_empty(), "begin these with `begin_with(crate::db::WRITE)`: {found:?}");
    }

    /// Regression guard for the send-breaking bug: every `SELECT ... FROM chats`
    /// that maps into the `Chat` struct must list ALL of the struct's columns,
    /// including the branching columns added in migration 013. The send path
    /// (`run_send`) does this query before persisting the user message, so a
    /// short column list silently broke message sending entirely.
    #[tokio::test]
    async fn chat_query_needs_all_struct_columns() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1','t',0,0)")
            .execute(&pool)
            .await
            .unwrap();

        // The old list (missing parent_chat_id / branched_from_message_id) must
        // FAIL to decode into Chat — this is exactly what broke sending.
        let old_cols = "id, title, zone_id, project_id, project_context_enabled, perspective_mode, smart_routing, created_at, updated_at";
        let old = sqlx::query_as::<_, Chat>(&format!("SELECT {old_cols} FROM chats WHERE id='c1'"))
            .fetch_one(&pool)
            .await;
        assert!(old.is_err(), "short column list should fail to decode Chat");

        // The real constant the app queries with — NOT a copy of it. This test
        // previously re-typed the list here, so when a column was added to `Chat`
        // and to only one of the two CHAT_COLS constants that existed, the test
        // still passed while every send failed to decode a Chat row. Referencing
        // the shipped constant is the whole point of the guard.
        let new = sqlx::query_as::<_, Chat>(&format!(
            "SELECT {} FROM chats WHERE id='c1'",
            crate::commands::chats::CHAT_COLS
        ))
        .fetch_one(&pool)
        .await;
        assert!(new.is_ok(), "CHAT_COLS should decode Chat: {new:?}");
    }

    /// A database from a newer build is refused, and refused in words that name
    /// the remedy.
    ///
    /// The situation is reachable in ordinary use now that the updater ships —
    /// a rollback, a restored backup, an older copy still in Downloads — and it
    /// used to surface as "migration 37 was previously applied but is missing in
    /// the resolved migrations", which describes sqlx's bookkeeping rather than
    /// what the person should do.
    #[tokio::test]
    async fn a_database_from_a_newer_build_is_refused_by_name() {
        let pool = migrated_pool().await;
        let ours = super::MIGRATOR.iter().map(|m| m.version).max().unwrap();

        // Exactly what a newer build leaves behind: a migration row this binary
        // has never heard of.
        sqlx::query(
            "INSERT INTO _sqlx_migrations
               (version, description, installed_on, success, checksum, execution_time)
             VALUES (?1, 'from the future', CURRENT_TIMESTAMP, 1, X'00', 0)",
        )
        .bind(ours + 1)
        .execute(&pool)
        .await
        .unwrap();

        let err = super::check_not_from_newer_build(&pool)
            .await
            .expect_err("a newer database must be refused");

        let msg = err.to_string();
        assert!(
            msg.contains("older than the data on this device"),
            "the message should name the cause, got: {msg}"
        );
        assert!(
            msg.contains("Install a newer MultiZone"),
            "the message should name the remedy, got: {msg}"
        );
        assert!(
            msg.contains("not been changed") || msg.contains("not been lost"),
            "the message should say the data is safe, got: {msg}"
        );
        assert!(
            !msg.contains("resolved migrations"),
            "sqlx's wording should not reach the user, got: {msg}"
        );
    }

    /// The guard must not fire on the ordinary cases, or it would refuse every
    /// launch: a database at our own revision, and a fresh one with no table.
    #[tokio::test]
    async fn an_ordinary_database_passes_the_downgrade_guard() {
        let pool = migrated_pool().await;
        assert!(super::check_not_from_newer_build(&pool).await.is_ok());

        let fresh = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        assert!(
            super::check_not_from_newer_build(&fresh).await.is_ok(),
            "a database with no _sqlx_migrations table is new, not from the future"
        );
    }

    async fn migrated_pool() -> sqlx::SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        super::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    /// Rewrite migration 1's stored checksum to the value a build machine with
    /// the opposite line-ending convention would have written — exactly the
    /// state that made the installed app die during `setup()` with
    /// `Migrate(VersionMismatch(1))`.
    async fn drift_v1_checksum(pool: &sqlx::SqlitePool) {
        let m = super::MIGRATOR.iter().find(|m| m.version == 1).unwrap();
        let lf = m.sql.replace("\r\n", "\n");
        let flipped = if m.sql.contains("\r\n") {
            lf
        } else {
            lf.replace('\n', "\r\n")
        };
        let sum = super::sha384(&flipped);
        assert_ne!(
            sum,
            m.checksum.as_ref().to_vec(),
            "flipping line endings must change the checksum, or this test proves nothing"
        );
        sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = 1")
            .bind(sum)
            .execute(pool)
            .await
            .unwrap();
    }

    /// A database written by a build whose checkout used the other line-ending
    /// convention must be repaired in place rather than rejected.
    #[tokio::test]
    async fn repairs_line_ending_checksum_drift() {
        let pool = migrated_pool().await;
        drift_v1_checksum(&pool).await;

        assert!(
            super::MIGRATOR.run(&pool).await.is_err(),
            "drifted checksum should be rejected before repair"
        );

        super::repair_line_ending_checksums(&pool).await.unwrap();

        super::MIGRATOR
            .run(&pool)
            .await
            .expect("repaired database should migrate cleanly");
    }

    /// The repair must stay narrow: a migration whose SQL genuinely changed
    /// after being applied is a real schema divergence, and silently rewriting
    /// its checksum would hide it.
    #[tokio::test]
    async fn leaves_genuine_content_changes_alone() {
        let pool = migrated_pool().await;
        sqlx::query("UPDATE _sqlx_migrations SET checksum = ? WHERE version = 1")
            .bind(super::sha384("CREATE TABLE something_else (id TEXT);"))
            .execute(&pool)
            .await
            .unwrap();

        super::repair_line_ending_checksums(&pool).await.unwrap();

        assert!(
            super::MIGRATOR.run(&pool).await.is_err(),
            "a genuine content change must still be reported"
        );
    }
}
