//! The in-app help: one markdown file, `src/help/help.md`, bundled into the page (Vite `?raw`) and into this binary, so
//! the window, the phone and agents (`GET /api/help`, read through `app_read`) all read the same words.
//! Each `## Title` starts a topic; its id is the title in lower case with dashes.
use serde::Serialize;

const HELP: &str = include_str!("../../src/help/help.md");

#[derive(Serialize, Debug, PartialEq)]
pub struct Topic {
    pub id: String,
    pub title: String,
    pub body: String,
}

pub fn topics() -> Vec<Topic> {
    HELP.split("\n## ")
        .map(|t| t.trim_start_matches("## "))
        .filter(|t| !t.trim().is_empty())
        .map(|t| {
            let (title, body) = t.split_once('\n').unwrap_or((t, ""));
            let title = title.trim().to_string();
            // Runs of anything but a-z0-9 become one dash, as in src/lib/help.ts.
            let id = title.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
            Topic { id, title, body: body.trim().to_string() }
        })
        .collect()
}

/// Topics whose title or text holds every word of `query`, those with it in the title first (all of them when it is empty).
pub fn search(query: &str) -> Vec<Topic> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    let has = |s: &str| words.iter().all(|w| s.to_lowercase().contains(w));
    let mut found: Vec<Topic> = topics().into_iter().filter(|t| has(&format!("{} {}", t.title, t.body))).collect();
    found.sort_by_key(|t| !has(&t.title));
    found
}

#[tauri::command(root = "crate")]
pub fn help_topics(query: Option<String>) -> Vec<Topic> {
    search(query.as_deref().unwrap_or(""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_help_splits_into_topics_and_is_searchable() {
        let all = topics();
        assert!(all.len() >= 9 && all.iter().all(|t| !t.body.is_empty()));
        assert_eq!(all[0].id, "zones");
        let hits = search("tailscale pairing");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "phone-and-pairing");
        assert!(search("zzzz-not-there").is_empty());
        assert_eq!(search("phone")[0].id, "phone-and-pairing");
        assert_eq!(search("").len(), all.len());
        // Every id is what the page's own split makes of the title (no doubled dashes).
        assert!(all.iter().all(|t| !t.id.contains("--") && !t.id.starts_with('-') && !t.id.ends_with('-')));
    }
}
