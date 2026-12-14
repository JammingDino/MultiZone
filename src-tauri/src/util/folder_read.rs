//! Reads of a chat's working folder that must not hang a turn (0.23.8).
//!
//! macOS guards Downloads, Documents and Desktop: until the user answers the
//! permission prompt, the first read inside one blocks in the kernel. The
//! default working folder is ~/Downloads, so every read of the folder on the
//! way to a model request (instruction files, skills, the repository map, the
//! Files panel) goes through here: off the runtime, given up on after a
//! couple of seconds, and skipped at once while an earlier read of the same
//! folder is still stuck, so a waiting prompt never piles up a thread a turn.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long a read of the folder may take before the turn goes on without it.
pub const LIMIT: Duration = Duration::from_secs(2);

/// Folders with a read still stuck. Cleared by that read when it returns.
static STUCK: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn key(folder: &Path) -> String {
    folder.to_string_lossy().trim_end_matches(['/', '\\']).to_string()
}

/// Whether a read of `folder` is stuck right now (macOS is probably asking).
pub fn stuck(folder: &Path) -> bool {
    STUCK.lock().map_or(false, |s| s.contains(&key(folder)))
}

/// The one line a chat shows while its folder can't be read.
pub fn note(folder: &Path) -> String {
    format!("Couldn't read {} yet — macOS may be asking for permission", key(folder))
}

/// Run `f` (which reads inside `folder`) off the runtime; `None` if it takes
/// longer than [`LIMIT`] or an earlier read of `folder` is still stuck.
pub async fn read<T: Send + 'static>(folder: &Path, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    read_within(folder, LIMIT, f).await
}

pub async fn read_within<T: Send + 'static>(
    folder: &Path,
    limit: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let k = key(folder);
    if STUCK.lock().map_or(false, |s| s.contains(&k)) {
        return None;
    }
    let done = Arc::new(AtomicBool::new(false));
    let (k2, done2) = (k.clone(), done.clone());
    let task = tokio::task::spawn_blocking(move || {
        let out = f();
        // Under the lock, so a timeout that lands at the same moment can't
        // mark the folder stuck after this read has already cleared it.
        let mut s = STUCK.lock().unwrap_or_else(|e| e.into_inner());
        done2.store(true, Ordering::SeqCst);
        s.remove(&k2);
        out
    });
    match tokio::time::timeout(limit, task).await {
        Ok(r) => r.ok(),
        Err(_) => {
            let mut s = STUCK.lock().unwrap_or_else(|e| e.into_inner());
            if !done.load(Ordering::SeqCst) {
                tracing::warn!("reading {k} took over {limit:?}; skipping it until that read returns");
                s.insert(k);
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[tokio::test]
    async fn a_stuck_read_is_given_up_on_and_skipped_until_it_returns() {
        let dir = Path::new("/folder-read-test/stuck");
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let t = Instant::now();
        let got = read_within(dir, Duration::from_millis(100), move || rx.recv().ok()).await;
        assert!(got.is_none() && t.elapsed() < Duration::from_secs(1));
        assert!(stuck(dir));

        // Later reads skip at once rather than starting another stuck thread.
        let ran = Arc::new(AtomicBool::new(false));
        let r2 = ran.clone();
        let t = Instant::now();
        assert!(read(dir, move || r2.store(true, Ordering::SeqCst)).await.is_none());
        assert!(t.elapsed() < Duration::from_millis(50) && !ran.load(Ordering::SeqCst));

        // The prompt is answered: the stuck read returns and the folder reads again.
        tx.send(()).unwrap();
        for _ in 0..100 {
            if !stuck(dir) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(read(Path::new("/folder-read-test/stuck/"), || 7).await, Some(7));
    }
}
