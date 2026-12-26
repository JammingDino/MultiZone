//! Long command and MCP results, kept whole on disk for the model to `read`: a folder per chat inside the app's data folder.
//! A chat's folder is part of the chat: encrypted with it while it is locked (`chat_lock::seal`) and deleted with it ([`remove`], [`sweep`]).

use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// A name of its own: a search from a folder above passes it over by name (`filesystem::SKIP_DIRS`).
pub const DIR: &str = "multizone-chat-outputs";
/// In a call's config: the chats whose results it may read, its own first. Always written by [`allow`], so a zone can't bring one.
pub const CHATS_KEY: &str = "output_chats";

static ROOT: OnceLock<PathBuf> = OnceLock::new();

pub fn set_root(data_dir: &Path) {
    let _ = ROOT.set(data_dir.join(DIR));
}

/// Set before any chat runs; unit tests get a folder of their own process.
pub fn root() -> &'static Path {
    ROOT.get_or_init(|| std::env::temp_dir().join(format!("mz-outputs-{}", std::process::id())).join(DIR))
}

/// None for an id that is no plain name (one from another device could be a path).
pub fn folder(chat: &str) -> Option<PathBuf> {
    let plain = !chat.is_empty() && chat.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    plain.then(|| root().join(chat))
}

/// Save a result with its chat; only the user's own account can open it. Returns the path.
pub fn keep(chat: Option<&str>, tag: &str, text: &str) -> io::Result<String> {
    use io::Write;
    let dir = chat.and_then(folder).ok_or_else(|| io::Error::other("there is no chat to keep it with"))?;
    // The id: two results of one millisecond are two files.
    let path = dir.join(format!("{tag}-{}-{}.txt", chrono::Utc::now().timestamp_millis(), &crate::commands::new_id()[..8]));
    let (mut make, mut open) = (std::fs::DirBuilder::new(), std::fs::OpenOptions::new());
    make.recursive(true);
    open.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        make.mode(0o700);
        open.mode(0o600);
    }
    make.create(&dir)?;
    // Half a result, on a full disk, is not kept.
    open.open(&path)?.write_all(text.as_bytes()).inspect_err(|_| drop(std::fs::remove_file(&path)))?;
    Ok(path.to_string_lossy().into_owned())
}

/// Let calls with this config read what `chat`, its lead and their sub-agents kept, and for a branch what the chat it was taken
/// from did: its messages point there. Nothing under another chat's lock.
pub async fn allow(zone_config: &mut Value, db: &SqlitePool, chat: &str) {
    let hidden = crate::chat_lock::hidden_chats_json_for(db, chat).await;
    let near: Vec<String> = match hidden {
        Ok(hidden) => sqlx::query_scalar(
            "WITH RECURSIVE up(id) AS (
               SELECT ?1 UNION SELECT c.parent_chat_id FROM chats c JOIN up ON c.id = up.id WHERE c.parent_chat_id IS NOT NULL
             ), near(id) AS (
               SELECT id FROM up UNION SELECT c.id FROM chats c JOIN near n ON c.parent_chat_id = n.id WHERE c.initiated_by_zone_id IS NOT NULL
             )
             SELECT id FROM near WHERE id != ?1 AND id NOT IN (SELECT value FROM json_each(?2)) AND id NOT IN (SELECT id FROM chats WHERE deleting_at IS NOT NULL)",
        )
        .bind(chat)
        .bind(hidden)
        .fetch_all(db)
        .await
        .unwrap_or_default(),
        Err(_) => vec![],
    };
    if !zone_config.is_object() {
        *zone_config = json!({});
    }
    zone_config[CHATS_KEY] = std::iter::once(chat.to_string()).chain(near).collect();
}

fn chats(zone_config: &Value) -> impl Iterator<Item = &str> {
    zone_config.get(CHATS_KEY).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str)
}

/// The chat a call with this config runs in.
pub fn own(zone_config: &Value) -> Option<&str> {
    chats(zone_config).next()
}

/// The folders a call with this config may read.
pub fn roots(zone_config: &Value) -> impl Iterator<Item = PathBuf> + '_ {
    chats(zone_config).filter_map(folder).filter(|d| d.is_dir())
}

/// Is this where chats' results are kept?
pub fn within(path: &Path) -> bool {
    use crate::own_data::real;
    real(path).starts_with(real(root()))
}

/// Why a call with this config may not open the path, when it is a result kept with another chat, or with one that is gone.
pub fn refuse(path: &Path, zone_config: &Value) -> Option<String> {
    use crate::own_data::real;
    (within(path) && !roots(zone_config).any(|r| real(path).starts_with(real(&r)))).then(|| {
        "This saved output is no longer kept: it belonged to another chat, or to one that was deleted. Run the command again if you need it.".into()
    })
}

/// Seatbelt rules for the same: a sandboxed command reads what this config may, and writes none of it. They go last in a profile.
pub fn seatbelt(zone_config: &Value) -> String {
    let real = |p: &Path| crate::sandbox::quote(&crate::own_data::real(p).to_string_lossy());
    let mut out = format!("(deny file-read-data file-write* (subpath {}))\n", real(root()));
    // Not `roots`: a terminal opened now may ask for a result saved later.
    chats(zone_config).filter_map(folder).for_each(|d| out.push_str(&format!("(allow file-read-data (subpath {}))\n", real(&d))));
    out + &crate::own_data::pin([crate::own_data::real(root()).as_path()])
}

/// Every file a chat keeps.
pub fn files(chat: &str) -> Vec<PathBuf> {
    let (mut out, mut dirs) = (vec![], Vec::from_iter(folder(chat)));
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => dirs.push(e.path()),
                Ok(t) if t.is_file() => out.push(e.path()),
                _ => {}
            }
        }
    }
    out
}

/// The chat was deleted.
pub fn remove(chat: &str) {
    if let Some(dir) = folder(chat) {
        gone(&dir);
    }
}

fn gone(dir: &Path) {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => tracing::warn!("could not remove a deleted chat's saved outputs, will retry: {e}"),
        _ => {}
    }
}

/// Remove what deleted chats kept, whichever way they went, also what a command still ending wrote after.
pub async fn sweep(db: &SqlitePool, root: &Path) -> Result<(), sqlx::Error> {
    // The folders first: a chat is there before its folder.
    let dirs: Vec<_> = std::fs::read_dir(root).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).collect();
    if dirs.is_empty() {
        return Ok(());
    }
    let chats: std::collections::HashSet<String> = sqlx::query_scalar::<_, String>("SELECT id FROM chats").fetch_all(db).await?.into_iter().collect();
    dirs.iter().filter(|d| !d.file_name().to_str().is_some_and(|n| chats.contains(n))).for_each(|d| gone(&d.path()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::filesystem::{read_for_test, search_file_text};

    async fn chats(rows: &[(&str, Option<&str>, bool)]) -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        for (id, parent, agent) in rows {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES (?1, 't', ?2, ?3, 0, 0)")
                .bind(id).bind(parent).bind(agent.then_some("z")).execute(&db).await.unwrap();
        }
        db
    }

    /// Its lead and their sub-agents read a chat's results, a branch those of the chat it was taken from; nobody else, whatever folder
    /// they were given, and a search from above passes them by.
    #[tokio::test]
    async fn saved_results_open_for_their_own_chat_and_its_agents_only() {
        let db = chats(&[("o-lead", None, false), ("o-a", Some("o-lead"), true), ("o-b", Some("o-lead"), true), ("o-branch", Some("o-lead"), false), ("o-other", None, false)]).await;
        let from = |id: &'static str| (id, keep(Some(id), "out", &format!("words of {id}")).unwrap());
        let made = ["o-lead", "o-a", "o-b", "o-branch", "o-other"].map(from);
        let above = root().parent().unwrap().to_string_lossy().into_owned();
        let sees = |me: &'static str| {
            let (db, made, above) = (db.clone(), made.clone(), above.clone());
            async move {
                let mut cfg = json!({ "file_system": { "allowed_roots": [root()] }, CHATS_KEY: ["o-other"] });
                allow(&mut cfg, &db, me).await;
                assert_eq!(own(&cfg), Some(me));
                let all = search_file_text(&json!({ "query": "words of" }), &cfg, Some(&above)).await.unwrap();
                assert!(!all.contains("words of o-"), "a search from above: {all}");
                let mut seen = vec![];
                for (id, file) in &made {
                    let text = read_for_test(&json!({ "path": file }), &cfg, Some(&above)).await;
                    let found = search_file_text(&json!({ "path": file, "query": "words of" }), &cfg, None).await.unwrap();
                    let there = search_file_text(&json!({ "query": "words of" }), &cfg, folder(id).unwrap().to_str()).await.unwrap();
                    let words = format!("words of {id}");
                    if text == words {
                        assert!(found.contains(&words) && there.contains(&words));
                        seen.push(*id);
                    } else {
                        for out in [text, found, there] {
                            assert!(out.contains("no longer kept") && !out.contains(&words), "{me} reading {id}: {out}");
                        }
                    }
                }
                seen
            }
        };
        assert_eq!(sees("o-lead").await, ["o-lead", "o-a", "o-b"]);
        assert_eq!(sees("o-a").await, ["o-lead", "o-a", "o-b"]);
        assert_eq!(sees("o-branch").await, ["o-lead", "o-a", "o-b", "o-branch"]);
        assert_eq!(sees("o-other").await, ["o-other"]);
        // A sub-agent with a lock of its own is out of its lead's reach.
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = 'o-a'").execute(&db).await.unwrap();
        assert_eq!(sees("o-lead").await, ["o-lead", "o-b"]);
        assert_eq!(sees("o-a").await, ["o-lead", "o-a", "o-b"], "not the other way round");
        // A branch whose chat is gone is told so.
        sqlx::query("UPDATE chats SET parent_chat_id = NULL WHERE id = 'o-branch'").execute(&db).await.unwrap();
        assert_eq!(sees("o-branch").await, ["o-branch"]);
        made.iter().for_each(|(id, _)| remove(id));
        let mut cfg = json!({});
        allow(&mut cfg, &db, "o-branch").await;
        assert!(read_for_test(&json!({ "path": made[0].1 }), &cfg, None).await.contains("no longer kept"));
    }

    #[tokio::test]
    async fn saved_results_go_when_their_chat_is_gone() {
        let db = chats(&[("s-here", None, false), ("s-gone", None, false)]).await;
        let dir = tempfile::tempdir().unwrap();
        for id in ["s-here", "s-gone"] {
            std::fs::create_dir_all(dir.path().join(id).join("deeper")).unwrap();
            std::fs::write(dir.path().join(id).join("out.txt"), "x").unwrap();
        }
        sqlx::query("DELETE FROM chats WHERE id = 's-gone'").execute(&db).await.unwrap();
        sweep(&db, dir.path()).await.unwrap();
        assert!(dir.path().join("s-here/out.txt").exists() && !dir.path().join("s-gone").exists());
        db.close().await;
        assert!(sweep(&db, dir.path()).await.is_err());
        assert!(dir.path().join("s-here/out.txt").exists(), "unsure, it removes nothing");

        let db = chats(&[]).await;
        let file = keep(Some("s-direct"), "out", "x").unwrap();
        crate::commands::chats::after_delete(&db, "s-direct").await;
        assert!(!Path::new(&file).exists());
    }

    #[test]
    fn an_id_that_is_a_path_gets_no_folder() {
        for bad in ["", ".", "..", "../x", "a/b", "a\\b", "C:"] {
            assert!(folder(bad).is_none() && keep(Some(bad), "out", "x").is_err(), "{bad:?}");
        }
        assert!(keep(None, "out", "x").is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_sandboxed_command_reads_its_own_chats_results_only() {
        if crate::sandbox::nested() {
            return;
        }
        let [mine, other] = ["b-mine", "b-other"].map(|id| keep(Some(id), "out", &format!("words of {id}")).unwrap());
        // The folder above is the project, so everything round them is writable.
        let above = crate::own_data::real(root().parent().unwrap());
        let profile = crate::sandbox::profile_for(above.to_str(), &json!({ CHATS_KEY: ["b-mine"] })).unwrap();
        let sh = |script: &str| {
            let o = std::process::Command::new("/usr/bin/sandbox-exec").args(["-p", &profile, "/bin/sh", "-c", script]).current_dir(&above)
                .env("MINE", &mine).env("OTHER", &other).env("DIR", DIR).output().unwrap();
            String::from_utf8_lossy(&o.stdout).into_owned()
        };
        assert_eq!(sh("cat \"$MINE\"; echo x >> \"$MINE\"; echo made > beside.txt && cat beside.txt"), "words of b-minemade\n");
        for s in ["cat \"$OTHER\"", "ls \"$DIR\"", "cat \"$DIR\"/*/*", "mv \"$DIR\" moved && cat moved/*/*", "cp -R \"$DIR\" copy; cat copy/*/*", "ln \"$OTHER\" l; cat l"] {
            assert!(!sh(s).contains("other"), "{s}");
        }
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "words of b-mine");
        ["b-mine", "b-other"].into_iter().for_each(remove);
    }

    #[cfg(unix)]
    #[test]
    fn only_the_users_own_account_can_open_a_saved_result() {
        use std::os::unix::fs::PermissionsExt;
        let file = PathBuf::from(keep(Some("p-chat"), "out", "x").unwrap());
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&file), mode(file.parent().unwrap()), mode(root())), (0o600, 0o700, 0o700));
        remove("p-chat");
    }
}
