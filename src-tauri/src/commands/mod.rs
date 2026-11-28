pub mod api;
pub mod providers;
pub mod zones;
pub mod checkpoints;
pub mod review;
pub mod chats;
pub mod diagram;
pub mod messages;
pub mod attachments;
pub mod settings;
pub mod projects;
pub mod library;
pub mod files;
pub mod skills;
pub mod memory;
pub mod mcp;
pub mod connectors;
pub mod knowledge;
pub mod mirror;
pub mod pending;
pub mod terminals;
pub mod workspace;
pub mod plans;
pub mod voice;
pub mod tool_usage;
pub mod usage;
pub mod search;
pub mod runs;
pub mod schedules;
pub mod study;
pub mod remote;
pub mod layout;
pub mod window;
pub mod quick;
pub mod research;

pub fn now_ts() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// The id an upsert saves under: the caller's, or a new one when it sent none.
/// A blank id counts as none: an API caller sending `"id": ""` means "new",
/// and storing it verbatim made a row no route can address.
pub fn id_or_new(id: Option<String>) -> String {
    id.filter(|s| !s.trim().is_empty()).unwrap_or_else(new_id)
}

#[cfg(test)]
mod id_tests {
    use super::id_or_new;

    #[test]
    fn a_blank_id_means_a_new_row() {
        assert_eq!(id_or_new(Some("abc".into())), "abc");
        for blank in [None, Some(String::new()), Some("  ".into())] {
            assert_eq!(id_or_new(blank).len(), 36);
        }
    }
}
