//! Reads of a chat's working folder that must not hang a turn (0.23.8).
//!
//! macOS guards Downloads, Documents and Desktop: until the user answers the
//! permission prompt, the first read inside one blocks in the kernel. The
//! default working folder is ~/Downloads, so every read of the folder on the
//! way to a model request (instruction files, skills, the repository map, the
//! Files panel) goes through here, off the runtime and on a time budget.
//!
//! Whether the folder is *stuck* is decided by one cheap probe (listing its
//! top level), never by a long walk: a big project that is merely slow to map
//! is not a folder macOS is asking about. While a probe is stuck, later reads
//! of that folder skip at once, so a waiting prompt never piles up a thread a turn.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long a read of the folder may take before the turn goes on without it.
pub const LIMIT: Duration = Duration::from_secs(2);

/// Folders whose probe is still stuck. Cleared by that probe when it returns.
static STUCK: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn key(folder: &Path) -> String {
    folder.to_string_lossy().trim_end_matches(['/', '\\']).to_string()
}

/// Whether the folder's probe is stuck right now (macOS is probably asking).
pub fn stuck(folder: &Path) -> bool {
    STUCK.lock().map_or(false, |s| s.contains(&key(folder)))
}

/// The one line a chat shows while its folder can't be read.
pub fn note(folder: &Path) -> String {
    format!("Couldn't read {} yet — macOS may be asking for permission", key(folder))
}

/// Whether `folder` answers a top-level listing within [`LIMIT`] (its result,
/// even an error, doesn't matter: only that it came back). A probe that doesn't
/// marks the folder stuck until it returns; while stuck this is `false` at once.
pub async fn probe(folder: &Path) -> bool {
    let k = key(folder);
    if STUCK.lock().map_or(false, |s| s.contains(&k)) {
        return false;
    }
    let done = Arc::new(AtomicBool::new(false));
    let (k2, done2) = (k.clone(), done.clone());
    let task = tokio::task::spawn_blocking(move || {
        #[cfg(test)]
        seam::wait(&k2);
        let _ = std::fs::read_dir(&k2).map(|mut d| d.next());
        // Under the lock, so a timeout that lands at the same moment can't
        // mark the folder stuck after this probe has already cleared it.
        let mut s = STUCK.lock().unwrap_or_else(|e| e.into_inner());
        done2.store(true, Ordering::SeqCst);
        s.remove(&k2);
    });
    if tokio::time::timeout(LIMIT, task).await.is_ok() {
        return true;
    }
    let mut s = STUCK.lock().unwrap_or_else(|e| e.into_inner());
    if !done.load(Ordering::SeqCst) {
        tracing::warn!("listing {k} took over {LIMIT:?}; skipping it until that returns");
        s.insert(k);
    }
    false
}

/// Run `f` (which reads inside `folder`) off the runtime once the folder
/// answers a probe; `None` if it doesn't, or if `f` takes longer than [`LIMIT`].
pub async fn read<T: Send + 'static>(folder: &Path, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    read_within(folder, LIMIT, f).await
}

/// [`read`] with `f`'s own budget. A slow `f` is left to finish on its own and
/// does not mark the folder stuck.
pub async fn read_within<T: Send + 'static>(
    folder: &Path,
    limit: Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    if !probe(folder).await {
        return None;
    }
    tokio::time::timeout(limit, tokio::task::spawn_blocking(f)).await.ok()?.ok()
}

/// Test seam: a folder whose probe blocks, as a guarded folder does, until what [`seam::block`] gave is dropped.
#[cfg(test)]
pub mod seam {
    use super::*;
    /// Each blocked folder, and how many probes have come to wait on it.
    static BLOCKED: Mutex<std::collections::BTreeMap<String, usize>> = Mutex::new(std::collections::BTreeMap::new());
    /// Dropped by a failed assertion too: a probe left waiting keeps the test's runtime from ever closing.
    #[must_use]
    pub struct Blocked(String);
    impl Drop for Blocked {
        fn drop(&mut self) {
            BLOCKED.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
        }
    }
    pub fn block(folder: &Path) -> Blocked {
        BLOCKED.lock().unwrap().insert(key(folder), 0);
        Blocked(key(folder))
    }
    /// How many times the folder has been tried since it was blocked. Counted as each probe starts, so asked
    /// after a read gave up it is at least one.
    pub fn probes(folder: &Path) -> usize {
        BLOCKED.lock().unwrap().get(&key(folder)).copied().unwrap_or(0)
    }
    pub(super) fn wait(k: &str) {
        if let Some(n) = BLOCKED.lock().unwrap().get_mut(k) {
            *n += 1;
        }
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while BLOCKED.lock().unwrap().contains_key(k) {
            assert!(std::time::Instant::now() < until, "{k} was blocked by a test and not released within a minute");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    async fn until_unstuck(dir: &Path) {
        for _ in 0..200 {
            if !stuck(dir) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn a_stuck_probe_is_given_up_on_and_skipped_until_it_returns() {
        let dir = Path::new("/folder-read-test/stuck");
        let blocked = seam::block(dir);
        let t = Instant::now();
        assert!(read(dir, || 1).await.is_none());
        assert!(t.elapsed() < LIMIT + Duration::from_millis(500));
        assert!(stuck(dir));

        // Later reads skip at once rather than starting another stuck thread.
        let ran = Arc::new(AtomicBool::new(false));
        let r2 = ran.clone();
        assert!(read(dir, move || r2.store(true, Ordering::SeqCst)).await.is_none());
        assert!(seam::probes(dir) == 1 && !ran.load(Ordering::SeqCst), "tried again: {} probes", seam::probes(dir));

        // The prompt is answered: the stuck probe returns and the folder reads again.
        drop(blocked);
        until_unstuck(dir).await;
        assert_eq!(read(Path::new("/folder-read-test/stuck/"), || 7).await, Some(7));
    }

    /// A big folder that is merely slow to walk is not stuck: no note, and the
    /// next read still runs.
    #[tokio::test]
    async fn a_slow_but_readable_walk_is_not_stuck() {
        let dir = Path::new("/folder-read-test/slow");
        let got = read_within(dir, Duration::from_millis(100), || std::thread::sleep(Duration::from_millis(400))).await;
        assert!(got.is_none());
        assert!(!stuck(dir));
        assert_eq!(read(dir, || 7).await, Some(7));
    }
}
