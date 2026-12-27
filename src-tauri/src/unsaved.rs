//! Editors save themselves a beat after the last key (`lib/useAutosave.ts`). A quit inside that beat lost the edit, so a page says
//! when it has one on its way, and quitting gives it a moment. With nothing on its way, quitting waits for nothing.

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

static PAGES: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

/// `page` has a change it is about to save, or no longer. shortcut: a tab closed inside the beat never says "no longer", so the next
/// quit takes the whole moment; give each word an age if that is noticed.
#[tauri::command(root = "crate")]
pub async fn changes_waiting(page: String, waiting: bool) -> crate::error::AppResult<()> {
    let mut pages = PAGES.lock().unwrap();
    if waiting {
        pages.insert(page);
    } else {
        pages.remove(&page);
    }
    Ok(())
}

/// Asked only while quitting: whether to wait still. Never longer than this in all, from the first time it is asked.
pub fn quit_waits() -> bool {
    use std::time::{Duration, Instant};
    static UNTIL: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    !PAGES.lock().unwrap().is_empty() && Instant::now() < *UNTIL.get_or_init(|| Instant::now() + Duration::from_millis(1500))
}

pub async fn settled() {
    while quit_waits() {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn quitting_waits_for_a_change_on_its_way_but_not_for_ever() {
        let took = |t: std::time::Instant| t.elapsed().as_millis();
        let start = std::time::Instant::now();
        settled().await;
        assert!(took(start) < 200, "nothing to wait for");
        changes_waiting("a".into(), true).await.unwrap();
        tokio::spawn(async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            changes_waiting("a".into(), false).await.unwrap();
        });
        settled().await;
        assert!((300..1200).contains(&took(start)), "{}", took(start));
        // A page that never says so (it crashed).
        changes_waiting("b".into(), true).await.unwrap();
        settled().await;
        assert!(took(start) < 3000 && !quit_waits());
    }
}
