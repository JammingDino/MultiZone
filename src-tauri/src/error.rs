use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("database error: {}", describe_db(.0))]
    Db(#[from] sqlx::Error),

    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),

    /// The database was written by a newer build than this one.
    ///
    /// Its own variant because it is the one startup failure with an obvious
    /// user action, and sqlx's wording for it — "migration 37 was previously
    /// applied but is missing in the resolved migrations" — names neither the
    /// cause nor the remedy. Carries both revision numbers so the log keeps the
    /// detail the dialog leaves out.
    #[error(
        "This copy of MultiZone is older than the data on this machine.\n\n\
         You are running {running}, which understands database revisions up to \
         {ours}, but this machine's data is at revision {applied} — written by a \
         newer version.\n\n\
         Install a newer MultiZone to open it. Your data has not been changed \
         or lost: an older build refuses to open a newer database precisely so \
         that it cannot damage it."
    )]
    DatabaseFromNewerBuild {
        running: String,
        ours: i64,
        applied: i64,
    },

    #[error("http error: {}", describe_http(.0))]
    Http(#[from] reqwest::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("base64 error: {0}")]
    Base64(#[from] base64::DecodeError),

    #[error("image error: {0}")]
    Image(#[from] image::ImageError),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid input: {0}")]
    Invalid(String),

    /// Right request, wrong moment: nothing is there to carry it out (HTTP 409).
    #[error("{0}")]
    Conflict(String),

    /// A board over its size limit (HTTP 413 with `{limit, size, raiseTo}`); the sizes are in MB, `raise_to` 0 for no limit.
    #[error("this board is full: its items are {size:.1} MB and a board holds {limit} MB; raise the limit (Settings → Boards), move some to another board, or delete a picture")]
    BoardFull { limit: u64, size: f64, raise_to: u64 },

    #[error("provider error: {0}")]
    Provider(String),

    #[error("{0}")]
    Other(String),
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

/// The last error in reqwest's chain ("Connection refused"); it never names the address.
pub fn http_cause(e: &reqwest::Error) -> String {
    let mut root: &dyn std::error::Error = e;
    while let Some(next) = root.source() {
        root = next;
    }
    root.to_string()
}

/// reqwest's own text ("error sending request for url (…)") leaves out why it
/// failed; the cause is the last error in its chain ("Connection refused").
fn describe_http(e: &reqwest::Error) -> String {
    let why = http_cause(e);
    let url = e.url().map(|u| u.as_str()).unwrap_or("the server");
    if e.is_connect() {
        format!("couldn't connect to {url}: {why}")
    } else if e.is_timeout() {
        format!("timed out waiting for {url}")
    } else if why == e.to_string() {
        why
    } else {
        format!("{e}: {why}")
    }
}

/// SQLite's words for a full disk ("database or disk is full", or at start only "disk I/O error": 4618, its
/// shared-memory file could not grow) name neither the cause nor the way out.
fn describe_db(e: &sqlx::Error) -> String {
    match e.as_database_error().and_then(|d| d.code()).as_deref() {
        Some("13" | "4618") => "this computer's disk is full, so nothing can be saved. What you had is safe. Free up some space, then try again".into(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod http_tests {
    #[tokio::test]
    async fn a_full_disk_is_named() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::query("CREATE TABLE t (x)").execute(&db).await.unwrap();
        sqlx::query("PRAGMA max_page_count = 3").execute(&db).await.unwrap();
        let err = sqlx::query("INSERT INTO t VALUES (zeroblob(100000))").execute(&db).await.unwrap_err();
        assert!(super::AppError::from(err).to_string().contains("disk is full, so nothing"));
    }

    /// A server that isn't there says so, not only "error sending request".
    #[tokio::test]
    async fn a_refused_connection_names_the_address_and_the_cause() {
        let err = reqwest::get("http://127.0.0.1:9/v1/models").await.unwrap_err();
        let text = super::AppError::from(err).to_string();
        assert!(text.starts_with("http error: couldn't connect to http://127.0.0.1:9/v1/models: "), "{text}");
        assert!(text.to_lowercase().contains("refused"), "{text}");
    }
}
