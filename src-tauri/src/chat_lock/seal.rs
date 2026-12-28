//! Encrypting a locked chat (0.21, decided 30 Nov): "lock the actual locked
//! files … so that a phone can't read them and you can't just read them with
//! the database viewer".
//!
//! **What is encrypted.** While a chat is locked and nobody has it open, each of
//! its messages' `content`, `reasoning` and `tool_calls`, its attachments'
//! `file_name` and extracted `content`, its title and compaction summary, and
//! its attachment files and saved long command results on disk are ciphertext. That covers the chat's branches
//! and sub-agent chats too — the same members [`super::LOCKED_CTE`] puts under
//! the lock. An encrypted message is not valid JSON, so the `messages_fts`
//! triggers drop its row and search has nothing to find; decrypting writes the
//! JSON back and the triggers index it again. The title column holds
//! [`super::LOCKED_TITLE`] while the real one is in `sealed_title`. The rows
//! elsewhere that quote a member chat are encrypted with it (2 Dec, [`QUOTES`]):
//! its plans (their Markdown copy on disk is deleted and written again on
//! unlock), research runs, memories kept in or remembered from it, what the
//! second brain noted from it, and the details in its event log (what each step
//! was asked to do). The second brain's own copy of its words is deleted.
//!
//! **Keys.** Each lock root has an X25519 key pair (`chats.lock_public`). Its
//! secret is never stored as it is: it is wrapped under a key derived from the
//! chat's own password (`lock_secret`, PBKDF2 as for the hash, separate salt,
//! then ChaCha20-Poly1305), and sealed to the app key (`lock_secret_app`). The
//! app key is a key pair too (`app_lock.public_key`), its secret wrapped under
//! the app password (`app_lock.secret`). So:
//! - *locking needs no password* — an agent locks over the API, and the window
//!   locks with the app password without asking for it — because encrypting
//!   only needs the public key;
//! - *unlocking needs the password*: it unwraps the root secret (an AEAD, so a
//!   wrong password cannot produce a wrong key), which opens every value;
//! - *changing the app password* re-wraps the one app secret; no chat is
//!   re-encrypted;
//! - *a forgotten password loses the chat*. The app password still opens a
//!   per-chat lock, but only one locked while an app password existed (or
//!   opened with its own password since then), because only that one has its
//!   secret sealed to the app key.
//!
//! **Values.** `mzenc:v1:` + base64(ephemeral public ‖ nonce ‖ ciphertext):
//! ECIES with X25519, HKDF-SHA256 and ChaCha20-Poly1305, one ephemeral key per
//! encrypting pass and a random nonce per value. Files start with
//! [`FILE_MAGIC`] and carry the same blob. The marker is per value, which is
//! what makes a crash safe: a pass that stops half way leaves some values
//! encrypted and some not, every one of them recognisable, and the next pass
//! carries on. Every value is decrypted again before it is written, each table
//! is updated in one transaction, each file is replaced by a rename, and an
//! update only lands if the row still holds what was read, so a write that
//! came in meanwhile is never overwritten.
//!
//! **When.** Decrypted when a holder unlocks with the password; encrypted
//! again once no holder has it open (lock, "Lock now", idle relock, the window
//! hidden, the screen locked, a restart). In between the data is in the clear
//! for every holder — the phone and the window share one database — and the
//! access checks in `chat_lock` decide who may read it, as before. The
//! encrypting is [`super::seal_closed_with`], run by a sweeper every minute and
//! woken by every close; it waits while a turn is still running in the chat.

use super::{b64, derive, ITERATIONS, LOCKED_TITLE};
use crate::error::{AppError, AppResult};
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hkdf::Hkdf;
use sha2::Sha256;
use sqlx::{Row, SqlitePool};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use x25519_dalek::{PublicKey, StaticSecret};

pub type Key = [u8; 32];

pub const PREFIX: &str = "mzenc:v1:";
/// No text attachment starts with a NUL, and no image format does with this.
pub const FILE_MAGIC: &[u8] = b"\0MZENC1\0";
const TMP_SUFFIX: &str = ".mzlock-tmp";
const WRAP_SCHEME: &str = "pbkdf2-sha256-chacha20poly1305";
const BLOB_HEAD: usize = 32 + 12;

fn failed() -> AppError {
    AppError::Other("chat lock: encrypting a value did not round-trip; nothing was written".into())
}

fn kdf(shared: &[u8], eph: &Key, to: &Key) -> ChaCha20Poly1305 {
    let mut salt = [0u8; 64];
    salt[..32].copy_from_slice(eph);
    salt[32..].copy_from_slice(to);
    let mut k = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&salt), shared)
        .expand(b"multizone chat lock v1", &mut k)
        .expect("32 bytes is a valid HKDF length");
    ChaCha20Poly1305::new(&k.into())
}

/// A fresh key pair: (secret, public).
pub fn new_keypair() -> (Key, Key) {
    let secret = StaticSecret::from(rand::random::<Key>());
    let public = PublicKey::from(&secret).to_bytes();
    (secret.to_bytes(), public)
}

pub fn public_of(secret: &Key) -> Key {
    PublicKey::from(&StaticSecret::from(*secret)).to_bytes()
}

pub fn is_sealed(v: &str) -> bool {
    v.starts_with(PREFIX)
}

/// Encrypts to one public key; one ephemeral key for the whole pass.
pub struct Sealer {
    eph: Key,
    cipher: ChaCha20Poly1305,
}

impl Sealer {
    pub fn to(public: &Key) -> AppResult<Sealer> {
        let eph_secret = StaticSecret::from(rand::random::<Key>());
        let eph = PublicKey::from(&eph_secret).to_bytes();
        let shared = eph_secret.diffie_hellman(&PublicKey::from(*public));
        if !shared.was_contributory() {
            return Err(AppError::Other("chat lock: the stored public key is not a usable key".into()));
        }
        Ok(Sealer { eph, cipher: kdf(shared.as_bytes(), &eph, public) })
    }

    /// ephemeral public ‖ nonce ‖ ciphertext, opened again before it is returned.
    pub fn seal_bytes(&self, plain: &[u8]) -> AppResult<Vec<u8>> {
        let nonce: [u8; 12] = rand::random();
        let n = Nonce::from_slice(&nonce);
        let ct = self.cipher.encrypt(n, plain).map_err(|_| failed())?;
        if self.cipher.decrypt(n, ct.as_slice()).ok().as_deref() != Some(plain) {
            return Err(failed());
        }
        let mut out = Vec::with_capacity(BLOB_HEAD + ct.len());
        out.extend_from_slice(&self.eph);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    pub fn seal(&self, plain: &str) -> AppResult<String> {
        Ok(format!("{PREFIX}{}", b64().encode(self.seal_bytes(plain.as_bytes())?)))
    }

    /// `v` encrypted, unless it already is (or is absent).
    fn seal_opt(&self, v: &Option<String>) -> AppResult<Option<String>> {
        match v {
            Some(s) if !is_sealed(s) => self.seal(s).map(Some),
            other => Ok(other.clone()),
        }
    }
}

/// Decrypts with a root's secret, deriving each pass's key once.
pub struct Opener {
    secret: StaticSecret,
    public: Key,
    ciphers: HashMap<Key, ChaCha20Poly1305>,
}

impl Opener {
    pub fn new(secret: &Key) -> Opener {
        Opener { secret: StaticSecret::from(*secret), public: public_of(secret), ciphers: HashMap::new() }
    }

    pub fn open_bytes(&mut self, blob: &[u8]) -> Option<Vec<u8>> {
        if blob.len() < BLOB_HEAD + 16 {
            return None;
        }
        let eph: Key = blob[..32].try_into().ok()?;
        let (secret, public) = (&self.secret, &self.public);
        let cipher = self
            .ciphers
            .entry(eph)
            .or_insert_with(|| kdf(secret.diffie_hellman(&PublicKey::from(eph)).as_bytes(), &eph, public));
        cipher.decrypt(Nonce::from_slice(&blob[32..BLOB_HEAD]), &blob[BLOB_HEAD..]).ok()
    }

    /// The plaintext of an encrypted value; `None` when it is not one, or does
    /// not open with this key.
    pub fn open(&mut self, v: &str) -> Option<String> {
        let blob = b64().decode(v.strip_prefix(PREFIX)?).ok()?;
        String::from_utf8(self.open_bytes(&blob)?).ok()
    }

    /// For a column: decrypted where it can be, as it was otherwise; counts
    /// what would not open.
    fn open_opt(&mut self, v: &Option<String>, failures: &mut usize) -> Option<String> {
        match v {
            Some(s) if is_sealed(s) => match self.open(s) {
                Some(p) => Some(p),
                None => {
                    *failures += 1;
                    v.clone()
                }
            },
            other => other.clone(),
        }
    }
}

// ─── Wrapping a secret under a password ───────────────────────────────────────

/// `secret` under a key derived from `password`: `scheme$iters$salt$nonce$ct`.
/// Slow (the PBKDF2): call off the async workers.
pub fn wrap(secret: &Key, password: &str) -> String {
    let salt: [u8; 16] = rand::random();
    let nonce: [u8; 12] = rand::random();
    let kek = derive(password.as_bytes(), &salt, ITERATIONS);
    let ct = ChaCha20Poly1305::new(&kek.into())
        .encrypt(Nonce::from_slice(&nonce), secret.as_slice())
        .expect("encrypting 32 bytes cannot fail");
    format!("{WRAP_SCHEME}${ITERATIONS}${}${}${}", b64().encode(salt), b64().encode(nonce), b64().encode(ct))
}

/// The secret, if `password` is the one it was wrapped under. Slow.
pub fn unwrap(stored: &str, password: &str) -> Option<Key> {
    let mut parts = stored.split('$');
    let (Some(WRAP_SCHEME), Some(iters), Some(salt), Some(nonce), Some(ct), None) =
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let iters = iters.parse::<u32>().ok().filter(|i| *i > 0)?;
    let (salt, nonce, ct) = (b64().decode(salt).ok()?, b64().decode(nonce).ok()?, b64().decode(ct).ok()?);
    if nonce.len() != 12 {
        return None;
    }
    let kek = derive(password.as_bytes(), &salt, iters);
    let plain = ChaCha20Poly1305::new(&kek.into()).decrypt(Nonce::from_slice(&nonce), ct.as_slice()).ok()?;
    plain.try_into().ok()
}

pub fn encode_key(k: &Key) -> String {
    b64().encode(k)
}

pub fn decode_key(s: &str) -> Option<Key> {
    b64().decode(s).ok()?.try_into().ok()
}

// ─── A lock root's data ───────────────────────────────────────────────────────

/// `t`: the chat and every descendant under its lock — the same members
/// `LOCKED_CTE` gives it. A descendant with a lock of its own is its own root.
pub(crate) const MEMBERS: &str = "WITH RECURSIVE t(id) AS (
       SELECT ?1
       UNION
       SELECT c.id FROM chats c JOIN t ON c.parent_chat_id = t.id WHERE c.lock_kind IS NULL
     )";

/// An attachment row of a member (`a`), by its chat or its message's chat.
fn mine(a: &str) -> String {
    format!("({a}.chat_id IN t OR {a}.message_id IN (SELECT id FROM messages WHERE chat_id IN t))")
}

pub(crate) fn sealed_sql(col: &str) -> String {
    format!("substr({col}, 1, {}) = '{PREFIX}'", PREFIX.len())
}

fn plain_sql(col: &str) -> String {
    format!("({col} IS NOT NULL AND substr({col}, 1, {}) != '{PREFIX}')", PREFIX.len())
}

/// The files on disk behind an attachment path: the file, or a PDF's pages.
fn files_at(path: &str) -> Vec<PathBuf> {
    let p = Path::new(path);
    if p.is_file() {
        return vec![p.to_path_buf()];
    }
    let Ok(dir) = std::fs::read_dir(p) else { return Vec::new() };
    dir.filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|f| f.is_file() && !f.to_string_lossy().ends_with(TMP_SUFFIX))
        .collect()
}

/// The long command results the members keep ([`crate::tools::outputs`]).
async fn kept_outputs(db: &SqlitePool, root: &str) -> AppResult<Vec<PathBuf>> {
    let members: Vec<String> = sqlx::query_scalar(&format!("{MEMBERS} SELECT id FROM t")).bind(root).fetch_all(db).await?;
    Ok(members.iter().flat_map(|c| crate::tools::outputs::files(c)).filter(|f| !f.to_string_lossy().ends_with(TMP_SUFFIX)).collect())
}

/// Told by its first bytes: some of these files are large, and the sweep asks every minute.
fn is_sealed_file(f: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; FILE_MAGIC.len()];
    std::fs::File::open(f).and_then(|mut r| r.read_exact(&mut head)).is_ok() && head == FILE_MAGIC
}

/// Write `bytes` over `f` by a rename, so a crash leaves the old file or the
/// new one, never half of either.
fn replace(f: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = tmp_of(f);
    let write = || {
        use std::io::Write;
        let mut w = std::fs::File::create(&tmp)?;
        #[cfg(unix)]
        if let Ok(was) = std::fs::metadata(f) {
            w.set_permissions(was.permissions())?;
        }
        w.write_all(bytes)?;
        w.sync_all()?;
        std::fs::rename(&tmp, f)
    };
    // On a full disk, no half of it stays beside the file.
    write().inspect_err(|_| drop(std::fs::remove_file(&tmp)))
}

fn tmp_of(f: &Path) -> PathBuf {
    let mut tmp = f.as_os_str().to_owned();
    tmp.push(TMP_SUFFIX);
    tmp.into()
}

async fn public_key(db: &SqlitePool, root: &str) -> AppResult<Option<Key>> {
    let v: Option<Option<String>> =
        sqlx::query_scalar("SELECT lock_public FROM chats WHERE id = ?1").bind(root).fetch_optional(db).await?;
    Ok(v.flatten().as_deref().and_then(decode_key))
}

/// Other tables that quote a member chat: (table, its rows under the lock,
/// the columns that say anything). Each value carries its own marker, so a
/// row is picked up while any of them is in the clear (or encrypted).
/// Whatever writes one of these while its chat is closed must leave an encrypted value alone.
pub(super) const QUOTES: &[(&str, &str, &[&str])] = &[
    ("plans", "chat_id IN t", &["title", "goal", "context", "steps", "doc_path"]),
    ("research_runs", "chat_id IN t", &["question", "queries", "sources", "sub_questions", "notes"]),
    ("memories", "((scope = 'chat' AND scope_id IN t) OR origin_chat_id IN t)", &["content", "title", "label"]),
    // Not `guest_steer`: it holds only a message's id, and SQL reads it as JSON (remote/share.rs).
    ("session_events", "chat_id IN t AND kind != 'guest_steer'", &["label", "detail"]),
    ("call_replay", "id IN (SELECT id FROM messages WHERE chat_id IN t)", &["data"]),
    ("brain_facts", "chat_id IN t", &["text"]),
    ("brain_mentions", "src_kind = 'chat' AND src_id IN t", &["text"]),
    ("context_pins", "chat_id IN t", &["note"]),
    ("reviews", "chat_id IN t", &["findings", "fix_prompt", "error"]),
    ("compete_runs", "chat_id IN t", &["task", "test_command", "baseline", "candidates", "ranking", "reason", "review", "error"]),
    ("staged_edits", "chat_id IN t", &["path", "display_path", "content"]),
    ("pending_messages", "chat_id IN t", &["text", "hidden"]),
    // By the session, not the author: a sub-agent locked on its own must not hide its notes from the lead that reads them.
    ("work_notes", "session_id IN t", &["text"]),
    ("browser_shots", "chat_id IN t", &["url", "title"]),
    // The goal the chat leads, not one it works for: that is its lead's.
    ("goals", "lead_chat_id IN t", &["title", "description", "goal_branch", "test_command", "finish_line", "note"]),
    ("goal_items", "goal_id IN (SELECT id FROM goals WHERE lead_chat_id IN t)", &["title", "detail", "branch", "note"]),
    ("goal_cards", "goal_id IN (SELECT id FROM goals WHERE lead_chat_id IN t)", &["title", "body", "question", "comment"]),
    ("checkpoint_files", "checkpoint_id IN (SELECT id FROM checkpoints WHERE chat_id IN t)", &["path", "display_path", "link", "led_to"]),
];

/// Pass the pictures of the agent browser's steps (`browser_shots.image`, bytes marked like a file) through `f`, one at a
/// time: they are large. `sealed`: those that are encrypted, or those that aren't. `None` from `f` leaves one as it is.
async fn pass_shots(
    tx: &mut sqlx::SqliteConnection, root: &str, sealed: bool, mut f: impl FnMut(Vec<u8>) -> AppResult<Option<Vec<u8>>>,
) -> AppResult<()> {
    for id in sqlx::query_scalar::<_, String>(&shots_sql(sealed)).bind(root).bind(FILE_MAGIC).fetch_all(&mut *tx).await? {
        let image: Vec<u8> = sqlx::query_scalar("SELECT image FROM browser_shots WHERE id = ?1").bind(&id).fetch_one(&mut *tx).await?;
        if let Some(image) = f(image)? {
            sqlx::query("UPDATE browser_shots SET image = ?2 WHERE id = ?1").bind(&id).bind(image).execute(&mut *tx).await?;
        }
    }
    Ok(())
}

/// `?2` is [`FILE_MAGIC`].
fn shots_sql(sealed: bool) -> String {
    format!("{MEMBERS} SELECT id FROM browser_shots WHERE chat_id IN t AND substr(image, 1, length(?2)) {} ?2", if sealed { "=" } else { "!=" })
}

/// Pass the [`QUOTES`] values of `root`'s rows that `which` picks
/// (`plain_sql` or `sealed_sql`) through `f`; a row is only updated if it
/// still holds what was read.
async fn pass_quotes(
    tx: &mut sqlx::SqliteConnection,
    root: &str,
    which: fn(&str) -> String,
    mut f: impl FnMut(&Option<String>) -> AppResult<Option<String>>,
) -> AppResult<()> {
    for (table, members, cols) in QUOTES {
        let any = cols.iter().map(|c| which(c)).collect::<Vec<_>>().join(" OR ");
        let rows = sqlx::query(&format!("{MEMBERS} SELECT rowid, {} FROM {table} WHERE {members} AND ({any})", cols.join(", ")))
            .bind(root)
            .fetch_all(&mut *tx)
            .await?;
        let n = cols.len();
        let set = cols.iter().enumerate().map(|(i, c)| format!("{c} = ?{}", i + 2)).collect::<Vec<_>>().join(", ");
        let same = cols.iter().enumerate().map(|(i, c)| format!("{c} IS ?{}", i + 2 + n)).collect::<Vec<_>>().join(" AND ");
        // A value that is unique in its table and was written again meanwhile stays encrypted: it must not keep the whole chat shut.
        let update = format!("UPDATE OR IGNORE {table} SET {set} WHERE rowid = ?1 AND {same}");
        for row in rows {
            let old = (1..=n).map(|i| row.try_get::<Option<String>, _>(i)).collect::<Result<Vec<_>, _>>()?;
            let mut q = sqlx::query(&update).bind(row.try_get::<i64, _>(0)?);
            for v in &old {
                q = q.bind(f(v)?);
            }
            for v in old {
                q = q.bind(v);
            }
            q.execute(&mut *tx).await?;
        }
    }
    Ok(())
}

/// The plan documents (`plans.doc_path`) of `root`'s plans whose path is in
/// the clear (`plain`) or encrypted: (plan id, path).
async fn plan_docs(db: &SqlitePool, root: &str, plain: bool) -> AppResult<Vec<(String, String)>> {
    let which = if plain { plain_sql("doc_path") } else { sealed_sql("doc_path") };
    Ok(sqlx::query_as(&format!("{MEMBERS} SELECT id, doc_path FROM plans WHERE chat_id IN t AND {which}"))
        .bind(root)
        .fetch_all(db)
        .await?)
}

type MsgRow = (String, Option<String>, Option<String>, Option<String>);
type AttRow = (String, Option<String>, Option<String>);
type ChatRow = (String, String, Option<String>, Option<String>, Option<String>);

/// Is anything of `?1` and what is under its lock in the clear (`?2`: the title of a locked chat)?
pub fn readable_sql() -> String {
    let quotes: String = QUOTES
        .iter()
        .map(|(table, members, cols)| {
            let any = cols.iter().map(|c| plain_sql(c)).collect::<Vec<_>>().join(" OR ");
            format!(" OR EXISTS (SELECT 1 FROM {table} WHERE {members} AND ({any}))")
        })
        .collect();
    format!(
        "{MEMBERS} SELECT EXISTS (SELECT 1 FROM chats WHERE id IN t AND title != ?2)
          OR EXISTS (SELECT 1 FROM messages WHERE chat_id IN t AND ({} OR {} OR {})){quotes} OR {}",
        plain_sql("content"),
        plain_sql("reasoning"),
        plain_sql("tool_calls"),
        super::results::any_sql(false),
    )
}

/// A file `root` shares only with other locked chats, some under another key: neither key can encrypt it for
/// both, so `root` gets an encrypted copy of its own and leaves the file to them.
async fn split_shared_files(db: &SqlitePool, root: &str, same_key: &[&String], other_key: &[&String], s: &Sealer) -> AppResult<Option<AppError>> {
    let mut stuck = None;
    let users = format!(
        "SELECT 1 FROM attachments b WHERE b.storage_path = a.storage_path AND NOT IFNULL({}, 0)
            AND COALESCE(b.chat_id, (SELECT chat_id FROM messages WHERE id = b.message_id), '')",
        mine("b")
    );
    let paths: Vec<String> = sqlx::query_scalar(&format!(
        "{MEMBERS} SELECT DISTINCT a.storage_path FROM attachments a WHERE {}
           AND EXISTS ({users} IN (SELECT value FROM json_each(?2)))
           AND NOT EXISTS ({users} NOT IN (SELECT value FROM json_each(?2) UNION SELECT value FROM json_each(?3)))",
        mine("a"),
    ))
    .bind(root)
    .bind(serde_json::to_string(other_key)?)
    .bind(serde_json::to_string(same_key)?)
    .fetch_all(db)
    .await?;
    for path in paths {
        let (old, files) = (Path::new(&path), files_at(&path));
        // Encrypted already: under whose key is not known here.
        if files.is_empty() || files.iter().any(|f| is_sealed_file(f)) {
            continue;
        }
        let ext = old.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let new = old.with_file_name(format!("{}{ext}", crate::commands::new_id()));
        let copy = || -> AppResult<()> {
            if old.is_dir() {
                std::fs::create_dir(&new)?;
            }
            for f in &files {
                let mut out = FILE_MAGIC.to_vec();
                out.extend(s.seal_bytes(&std::fs::read(f)?)?);
                let to = if old.is_dir() { new.join(f.file_name().unwrap_or_default()) } else { new.clone() };
                replace(&to, &out)?;
            }
            Ok(())
        };
        let done = match copy() {
            Ok(()) => sqlx::query(&format!("{MEMBERS} UPDATE attachments AS a SET storage_path = ?2 WHERE a.storage_path = ?3 AND {}", mine("a")))
                .bind(root)
                .bind(new.to_string_lossy())
                .bind(&path)
                .execute(db)
                .await
                .map(drop)
                .map_err(AppError::from),
            Err(e) => Err(e),
        };
        if let Err(e) = done {
            tracing::warn!("chat lock: could not encrypt a copy of {path}: {e}");
            stuck.get_or_insert(e);
            let _ = if old.is_dir() { std::fs::remove_dir_all(&new) } else { std::fs::remove_file(&new) };
        }
    }
    Ok(stuck)
}

/// Encrypt whatever of `root`'s data is still in the clear. Nothing to do for
/// a root with no key yet (locked before 0.21, until its password is typed).
/// `same_key`: the other closed chats whose lock has this key (a standalone copy and its source).
/// Returns why a file of it is still readable, when the rest was encrypted.
/// `other_key`: the locked chats, open or closed, whose lock has another.
pub async fn seal_root(db: &SqlitePool, root: &str, same_key: &[&String], other_key: &[&String]) -> AppResult<Option<AppError>> {
    let Some(public) = public_key(db, root).await? else { return Ok(None) };
    let s = Sealer::to(&public)?;
    let mut stuck = split_shared_files(db, root, same_key, other_key, &s).await?;

    // A file another chat outside the lock also uses (a branch made before the
    // lock) stays as it is: that chat shows the same file in the clear anyway,
    // and encrypting it would break it there. One in `same_key` opens it with its own unlock.
    let paths: Vec<String> = sqlx::query_scalar(&format!(
        "{MEMBERS} SELECT DISTINCT a.storage_path FROM attachments a WHERE {}
           AND NOT EXISTS (SELECT 1 FROM attachments b WHERE b.storage_path = a.storage_path AND NOT IFNULL({}, 0)
                            AND IFNULL(b.chat_id, '') NOT IN (SELECT value FROM json_each(?2)))",
        mine("a"),
        mine("b"),
    ))
    .bind(root)
    .bind(serde_json::to_string(same_key)?)
    .fetch_all(db)
    .await?;
    // One unreadable file must not keep the rest of the chat in the clear.
    for f in paths.iter().flat_map(|p| files_at(p)).chain(kept_outputs(db, root).await?) {
        let _ = std::fs::remove_file(tmp_of(&f)); // left by a crash
        if is_sealed_file(&f) {
            continue;
        }
        let sealed = std::fs::read(&f).map_err(AppError::from).and_then(|data| {
            let mut out = FILE_MAGIC.to_vec();
            out.extend(s.seal_bytes(&data)?);
            Ok(replace(&f, &out)?)
        });
        if let Err(e) = sealed {
            tracing::warn!("chat lock: could not encrypt {}: {e}", f.display());
            stuck.get_or_insert(e);
        }
    }

    // A plan's Markdown copy is named and filled from the plan: it goes, and
    // unsealing writes it again from the row. Only inside the plans folder.
    for (_, doc) in plan_docs(db, root, true).await? {
        if crate::plans::docs_root().is_some_and(|r| Path::new(&doc).starts_with(r)) {
            match std::fs::remove_file(&doc) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    tracing::warn!("chat lock: could not remove plan document {doc}: {e}")
                }
                _ => {}
            }
        }
    }

    // Before the rows, so that a crash between them leaves it to be done again.
    let readable: bool = sqlx::query_scalar(&readable_sql()).bind(root).bind(LOCKED_TITLE).fetch_one(db).await?;
    if readable {
        crate::db::upgrade_copy::forget_if_readable(db, root).await;
    }

    let mut tx = db.begin_with(crate::db::WRITE).await?;
    if readable {
        // Its next pass would do it too, half a minute from now.
        sqlx::query(&format!(
            "{MEMBERS} DELETE FROM kb_documents WHERE project_id = ?2 AND ((kind = 'chat' AND source_id IN t)
               OR (kind = 'memory' AND source_id IN (SELECT id FROM memories WHERE (scope = 'chat' AND scope_id IN t) OR origin_chat_id IN t)))"
        ))
        .bind(root)
        .bind(crate::brain::BRAIN_ID)
        .execute(&mut *tx)
        .await?;
    }
    pass_quotes(&mut tx, root, plain_sql, |v| s.seal_opt(v)).await?;
    super::results::pass(&mut tx, root, true, &mut |v| s.seal(v).map(Some)).await?;
    pass_shots(&mut tx, root, false, |plain| Ok(Some([FILE_MAGIC, &s.seal_bytes(&plain)?].concat()))).await?;
    let rows: Vec<MsgRow> = sqlx::query_as(&format!(
        "{MEMBERS} SELECT id, content, reasoning, tool_calls FROM messages
          WHERE chat_id IN t AND ({} OR {} OR {})",
        plain_sql("content"),
        plain_sql("reasoning"),
        plain_sql("tool_calls"),
    ))
    .bind(root)
    .fetch_all(&mut *tx)
    .await?;
    for (id, content, reasoning, tool_calls) in rows {
        sqlx::query(
            "UPDATE messages SET content = ?1, reasoning = ?2, tool_calls = ?3
              WHERE id = ?4 AND content IS ?5 AND reasoning IS ?6 AND tool_calls IS ?7",
        )
        .bind(s.seal_opt(&content)?)
        .bind(s.seal_opt(&reasoning)?)
        .bind(s.seal_opt(&tool_calls)?)
        .bind(&id)
        .bind(&content)
        .bind(&reasoning)
        .bind(&tool_calls)
        .execute(&mut *tx)
        .await?;
    }
    let rows: Vec<AttRow> = sqlx::query_as(&format!(
        "{MEMBERS} SELECT a.id, a.file_name, a.content FROM attachments a WHERE {} AND ({} OR {})",
        mine("a"),
        plain_sql("a.file_name"),
        plain_sql("a.content"),
    ))
    .bind(root)
    .fetch_all(&mut *tx)
    .await?;
    for (id, name, content) in rows {
        sqlx::query("UPDATE attachments SET file_name = ?1, content = ?2 WHERE id = ?3 AND file_name IS ?4 AND content IS ?5")
            .bind(s.seal_opt(&name)?)
            .bind(s.seal_opt(&content)?)
            .bind(&id)
            .bind(&name)
            .bind(&content)
            .execute(&mut *tx)
            .await?;
    }
    // A title or summary written while it was encrypted is the newer one, so
    // it replaces the encrypted copy.
    let rows: Vec<ChatRow> = sqlx::query_as(&format!(
        "{MEMBERS} SELECT id, title, context_summary, sealed_title, sealed_summary FROM chats
          WHERE id IN t AND (title != ?2 OR context_summary IS NOT NULL)"
    ))
    .bind(root)
    .bind(LOCKED_TITLE)
    .fetch_all(&mut *tx)
    .await?;
    for (id, title, summary, sealed_title, sealed_summary) in rows {
        let sealed_title = if title != LOCKED_TITLE { Some(s.seal(&title)?) } else { sealed_title };
        let sealed_summary = match &summary {
            Some(v) => Some(s.seal(v)?),
            None => sealed_summary,
        };
        sqlx::query(
            "UPDATE chats SET title = ?1, context_summary = NULL, sealed_title = ?2, sealed_summary = ?3
              WHERE id = ?4 AND title IS ?5 AND context_summary IS ?6",
        )
        .bind(LOCKED_TITLE)
        .bind(sealed_title)
        .bind(sealed_summary)
        .bind(&id)
        .bind(&title)
        .bind(&summary)
        .execute(&mut *tx)
        .await?;
    }
    if readable {
        // Both search indexes rewritten whole, in the same write: stricter than FTS5's secure-delete for this chat's rows, and
        // quicker from about 130 messages on (T445).
        for index in ["messages_fts", "kb_chunks_fts"] {
            sqlx::query(&format!("INSERT INTO {index}({index}) VALUES ('optimize')")).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    if readable {
        crate::db::empty_log(db).await;
    }
    Ok(stuck)
}

/// What [`unseal_root`] left encrypted.
#[derive(Clone, Copy, Default)]
pub struct Left {
    /// Values its own key does not open: damaged, or from a key that is gone. Nothing will ever open them.
    pub unreadable: usize,
    /// A file could not be read or written just now (a full disk): the key still opens it, so the key must stay.
    pub stuck: bool,
}

/// Decrypt everything of `root`'s that `secret` opens; what does not open is
/// left as it is, so nothing is lost by trying.
pub async fn unseal_root(db: &SqlitePool, root: &str, secret: &Key) -> AppResult<Left> {
    let mut o = Opener::new(secret);
    let mut failures = 0;
    let mut stuck = false;

    let paths: Vec<String> =
        sqlx::query_scalar(&format!("{MEMBERS} SELECT DISTINCT a.storage_path FROM attachments a WHERE {}", mine("a")))
            .bind(root)
            .fetch_all(db)
            .await?;
    for f in paths.iter().flat_map(|p| files_at(p)).chain(kept_outputs(db, root).await?) {
        let done = std::fs::read(&f).and_then(|data| match data.strip_prefix(FILE_MAGIC).map(|blob| o.open_bytes(blob)) {
            Some(Some(plain)) => replace(&f, &plain),
            Some(None) => Ok(failures += 1),
            None => Ok(()),
        });
        if let Err(e) = done {
            tracing::warn!("chat lock: could not decrypt {}: {e}", f.display());
            stuck = true;
        }
    }

    let docs = plan_docs(db, root, false).await?;
    let queued: Vec<String> = sqlx::query_scalar(&format!("{MEMBERS} SELECT id FROM pending_messages WHERE chat_id IN t AND {}", sealed_sql("text")))
        .bind(root)
        .fetch_all(db)
        .await?;
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    pass_quotes(&mut tx, root, sealed_sql, |v| Ok(o.open_opt(v, &mut failures))).await?;
    super::results::pass(&mut tx, root, false, &mut |v| Ok(o.open(v))).await?;
    pass_shots(&mut tx, root, true, |sealed| {
        let plain = sealed.strip_prefix(FILE_MAGIC).and_then(|blob| o.open_bytes(blob));
        failures += usize::from(plain.is_none());
        Ok(plain)
    })
    .await?;
    let rows: Vec<MsgRow> = sqlx::query_as(&format!(
        "{MEMBERS} SELECT id, content, reasoning, tool_calls FROM messages
          WHERE chat_id IN t AND ({} OR {} OR {})",
        sealed_sql("content"),
        sealed_sql("reasoning"),
        sealed_sql("tool_calls"),
    ))
    .bind(root)
    .fetch_all(&mut *tx)
    .await?;
    for (id, content, reasoning, tool_calls) in rows {
        sqlx::query(
            "UPDATE messages SET content = ?1, reasoning = ?2, tool_calls = ?3
              WHERE id = ?4 AND content IS ?5 AND reasoning IS ?6 AND tool_calls IS ?7",
        )
        .bind(o.open_opt(&content, &mut failures))
        .bind(o.open_opt(&reasoning, &mut failures))
        .bind(o.open_opt(&tool_calls, &mut failures))
        .bind(&id)
        .bind(&content)
        .bind(&reasoning)
        .bind(&tool_calls)
        .execute(&mut *tx)
        .await?;
    }
    let rows: Vec<AttRow> = sqlx::query_as(&format!(
        "{MEMBERS} SELECT a.id, a.file_name, a.content FROM attachments a WHERE {} AND ({} OR {})",
        mine("a"),
        sealed_sql("a.file_name"),
        sealed_sql("a.content"),
    ))
    .bind(root)
    .fetch_all(&mut *tx)
    .await?;
    for (id, name, content) in rows {
        sqlx::query("UPDATE attachments SET file_name = ?1, content = ?2 WHERE id = ?3 AND file_name IS ?4 AND content IS ?5")
            .bind(o.open_opt(&name, &mut failures))
            .bind(o.open_opt(&content, &mut failures))
            .bind(&id)
            .bind(&name)
            .bind(&content)
            .execute(&mut *tx)
            .await?;
    }
    let rows: Vec<ChatRow> = sqlx::query_as(&format!(
        "{MEMBERS} SELECT id, title, context_summary, sealed_title, sealed_summary FROM chats
          WHERE id IN t AND (sealed_title IS NOT NULL OR sealed_summary IS NOT NULL)"
    ))
    .bind(root)
    .fetch_all(&mut *tx)
    .await?;
    for (id, title, summary, sealed_title, sealed_summary) in rows {
        // Restored over the placeholder only: a newer value written meanwhile wins.
        let (title_out, sealed_title_out) = match sealed_title.as_deref() {
            Some(v) if title == LOCKED_TITLE => match o.open(v) {
                Some(p) => (p, None),
                None => {
                    failures += 1;
                    (title.clone(), sealed_title.clone())
                }
            },
            _ => (title.clone(), None),
        };
        let (summary_out, sealed_summary_out) = match sealed_summary.as_deref() {
            Some(v) if summary.is_none() => match o.open(v) {
                Some(p) => (Some(p), None),
                None => {
                    failures += 1;
                    (None, sealed_summary.clone())
                }
            },
            _ => (summary.clone(), None),
        };
        sqlx::query(
            "UPDATE chats SET title = ?1, sealed_title = ?2, context_summary = ?3, sealed_summary = ?4
              WHERE id = ?5 AND title IS ?6 AND context_summary IS ?7",
        )
        .bind(title_out)
        .bind(sealed_title_out)
        .bind(summary_out)
        .bind(sealed_summary_out)
        .bind(&id)
        .bind(&title)
        .bind(&summary)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let still: Vec<String> = plan_docs(db, root, false).await?.into_iter().map(|(id, _)| id).collect();
    for (plan, _) in docs.iter().filter(|(id, _)| !still.contains(id)) {
        crate::plans::refresh_doc(db, plan).await;
    }
    crate::commands::pending::bring_back(db, Some(&queued)).await;
    if failures > 0 {
        tracing::warn!("chat lock: {failures} encrypted value(s) under {root} did not open with its key; left as they are");
    }
    Ok(Left { unreadable: failures, stuck })
}

/// Whether any of `chat_id`'s data (as a lock root) is encrypted. Its key must
/// not change while any is: whatever is still encrypted would stop opening.
pub async fn has_sealed(db: &SqlitePool, chat_id: &str) -> AppResult<bool> {
    let n: i64 = sqlx::query_scalar(&format!(
        "{MEMBERS} SELECT
           (SELECT COUNT(*) FROM messages WHERE chat_id IN t AND ({} OR {} OR {}))
         + (SELECT COUNT(*) FROM attachments a WHERE {} AND ({} OR {}))
         + (SELECT COUNT(*) FROM chats WHERE id IN t AND (sealed_title IS NOT NULL OR sealed_summary IS NOT NULL))",
        sealed_sql("content"),
        sealed_sql("reasoning"),
        sealed_sql("tool_calls"),
        mine("a"),
        sealed_sql("a.file_name"),
        sealed_sql("a.content"),
    ))
    .bind(chat_id)
    .fetch_one(db)
    .await?;
    if n > 0 {
        return Ok(true);
    }
    for (table, members, cols) in QUOTES {
        let any = cols.iter().map(|c| sealed_sql(c)).collect::<Vec<_>>().join(" OR ");
        let found: bool = sqlx::query_scalar(&format!("{MEMBERS} SELECT EXISTS(SELECT 1 FROM {table} WHERE {members} AND ({any}))"))
            .bind(chat_id)
            .fetch_one(db)
            .await?;
        if found {
            return Ok(true);
        }
    }
    if sqlx::query_scalar(&format!("{MEMBERS} SELECT {}", super::results::any_sql(true))).bind(chat_id).fetch_one(db).await? {
        return Ok(true);
    }
    if sqlx::query_scalar::<_, String>(&shots_sql(true)).bind(chat_id).bind(FILE_MAGIC).fetch_optional(db).await?.is_some() {
        return Ok(true);
    }
    let paths: Vec<String> =
        sqlx::query_scalar(&format!("{MEMBERS} SELECT DISTINCT a.storage_path FROM attachments a WHERE {}", mine("a")))
            .bind(chat_id)
            .fetch_all(db)
            .await?;
    Ok(paths.iter().flat_map(|p| files_at(p)).chain(kept_outputs(db, chat_id).await?).any(|f| is_sealed_file(&f)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_opens_with_its_key_and_no_other() {
        let (secret, public) = new_keypair();
        let s = Sealer::to(&public).unwrap();
        let a = s.seal("the roof is colorsteel").unwrap();
        let b = s.seal("the roof is colorsteel").unwrap();
        assert!(is_sealed(&a) && !a.contains("colorsteel"));
        assert_ne!(a, b, "a nonce per value");
        assert_eq!(Opener::new(&secret).open(&a).as_deref(), Some("the roof is colorsteel"));
        let (other, _) = new_keypair();
        assert_eq!(Opener::new(&other).open(&a), None);
        // Tampering is caught, never decrypted into something else.
        let mut bad = a.clone();
        bad.replace_range(a.len() - 3.., "AAA");
        assert_eq!(Opener::new(&secret).open(&bad), None);
        assert_eq!(Opener::new(&secret).open("plain text"), None);
    }

    #[test]
    fn a_wrapped_secret_opens_only_with_its_password() {
        let (secret, _) = new_keypair();
        let w = wrap(&secret, "correct horse");
        assert_eq!(unwrap(&w, "correct horse"), Some(secret));
        assert_eq!(unwrap(&w, "correct hors"), None);
        assert_ne!(w, wrap(&secret, "correct horse"), "salted");
        for bad in ["", "x$1$a$b$c", &format!("{w}$more")] {
            assert_eq!(unwrap(bad, "correct horse"), None, "{bad}");
        }
    }
}
