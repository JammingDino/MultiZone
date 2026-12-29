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
pub mod connections;
pub mod knowledge;
pub mod mirror;
pub mod chat_import;
pub mod pending;
pub mod terminals;
pub mod browser;
pub mod workspace;
pub mod plans;
pub mod voice;
pub mod tool_usage;
pub mod usage;
pub mod search;
pub mod brain;
pub mod runs;
pub mod schedules;
pub mod triggers;
pub mod study;
pub mod remote;
pub mod layout;
pub mod window;
pub mod quick;
pub mod research;
pub mod compete;
pub mod reviews;
pub mod goals;
pub mod share;
pub mod boards;
pub mod dpo_import;
pub mod settings_bundle;
pub mod library_source;
pub mod packs;
pub mod secrets;

pub fn now_ts() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// When a message written now goes in its chat: `now`, or just after the chat's last message where that is later. Messages
/// are read by time, and the last one may come from a device whose clock is ahead of this one's. For every message this
/// device writes, never for one that arrives by sync: two devices must agree on a message's time.
pub async fn message_time(db: impl sqlx::SqliteExecutor<'_>, chat_id: &str, now: i64) -> sqlx::Result<i64> {
    let last: Option<i64> = sqlx::query_scalar("SELECT MAX(created_at) FROM messages WHERE chat_id = ?1").bind(chat_id).fetch_one(db).await?;
    Ok(last.map_or(now, |last| now.max(last + 1)))
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// A save that names the version it was read with (`updatedAt`) is refused when `what` was changed or deleted since, as an
/// automation's is. Called in the save's write transaction; None: whatever is there is written over.
pub(crate) async fn unchanged_since(tx: &mut sqlx::SqliteConnection, table: &str, what: &str, id: &str, read: Option<i64>) -> crate::error::AppResult<()> {
    let Some(read) = read else { return Ok(()) };
    let now: Option<i64> = sqlx::query_scalar(&format!("SELECT updated_at FROM {table} WHERE id = ?1")).bind(id).fetch_optional(tx).await?;
    match now {
        Some(now) if now == read => Ok(()),
        Some(_) => Err(crate::error::AppError::Conflict(format!("stale: this {what} was changed meanwhile, so nothing was saved. Read it again first."))),
        None => Err(crate::error::AppError::Conflict(format!("stale: this {what} was deleted meanwhile, so nothing was saved."))),
    }
}

/// The id an upsert saves under: the caller's, or a new one when it sent none.
/// A blank id counts as none: an API caller sending `"id": ""` means "new",
/// and storing it verbatim made a row no route can address.
pub fn id_or_new(id: Option<String>) -> String {
    id.filter(|s| !s.trim().is_empty()).unwrap_or_else(new_id)
}

/// Refuse an id that is not plain letters, digits, - and _: ids end up in file
/// names (the zone library, the mirror's `zones/<id>.json`), and one from an
/// imported file or the API must not name a path.
pub fn plain_id(id: &str, what: &str) -> crate::error::AppResult<()> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') || !crate::util::names::is_plain_path(id) {
        return Err(crate::error::AppError::Invalid(format!("{what} id '{id}' may only contain letters, digits, - and _, and not be a name Windows keeps")));
    }
    Ok(())
}

#[cfg(test)]
mod id_tests {
    use super::{id_or_new, plain_id};

    #[test]
    fn an_id_that_names_a_path_is_refused() {
        assert!(plain_id("6f1c2d3e-aaaa-bbbb-cccc-0123456789ab", "zone").is_ok());
        for bad in ["", "../../../escape-zone", "a/b", "a\\b", "..", "con"] {
            assert!(plain_id(bad, "zone").is_err(), "{bad}");
        }
    }

    #[test]
    fn a_blank_id_means_a_new_row() {
        assert_eq!(id_or_new(Some("abc".into())), "abc");
        for blank in [None, Some(String::new()), Some("  ".into())] {
            assert_eq!(id_or_new(blank).len(), 36);
        }
    }
}
