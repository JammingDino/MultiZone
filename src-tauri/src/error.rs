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
        "This copy of MultiZone is older than the data on this device.\n\n\
         You are running {running}, which understands database revisions up to \
         {ours}, but this device's data is at revision {applied} — written by a \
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

/// What [`no_web_page`] says of a network that answers in place of the service.
pub const WEB_PAGE: &str = "a web page came back instead";

/// `res`, unless it is a web page: a hotel's, train's or café's network answers every address with its sign-in page (200)
/// until one signs in there, and taken for the service's answer it is an empty list. `whom`: who was asked.
pub async fn no_web_page(mut res: reqwest::Response, whom: &str) -> AppResult<reqwest::Response> {
    let called = res.headers().get(reqwest::header::CONTENT_TYPE).is_some_and(|t| t.as_bytes().to_ascii_lowercase().starts_with(b"text/html"));
    if !called || !(res.status().is_success() || res.status().as_u16() == 511) {
        return Ok(res);
    }
    // Small servers of one's own call whatever they answer that: a page begins with "<".
    let first = res.chunk().await?.unwrap_or_default();
    if first.trim_ascii_start().starts_with(b"<") {
        return Err(AppError::Other(format!("{whom} didn't answer: {WEB_PAGE}. On a hotel, train or café network, open a browser and sign in to it first. Otherwise check the address. Then try again.")));
    }
    let mut again = axum::http::Response::new(());
    (*again.status_mut(), *again.headers_mut()) = (res.status(), res.headers().clone());
    let rest = futures_util::StreamExt::chain(futures_util::stream::once(async { Ok(first) }), res.bytes_stream());
    Ok(again.map(|()| reqwest::Body::wrap_stream(rest)).into())
}

/// reqwest's own text ("error sending request for url (…)") leaves out why it
/// failed; the cause is the last error in its chain ("Connection refused").
fn describe_http(e: &reqwest::Error) -> String {
    let why = http_cause(e);
    let url = e.url().map(|u| u.as_str()).unwrap_or("the server");
    if e.is_connect() {
        // To an https address such a network can only answer with a certificate that isn't the service's.
        let sign_in = if why.contains("certificate") { ". On a hotel, train or café network, open a browser and sign in to it first" } else { "" };
        format!("couldn't connect to {url}: {why}{sign_in}")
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

/// A bad network of our own, for tests.
#[cfg(test)]
pub(crate) mod bad_net {
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub enum Net {
        /// Every address gets the hotel's sign-in page.
        Hotel,
        /// The same, said the way the standard has it: 511.
        Portal,
        /// Takes the call and never answers.
        Silent,
        /// Breaks off in the middle of the answer.
        Cut,
    }

    /// The address of a service behind it.
    pub async fn behind(net: Net) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                tokio::spawn(async move {
                    let _ = s.read(&mut [0; 65536]).await;
                    let page = "<!DOCTYPE html><h1>Welcome! Sign in to use the Wi-Fi</h1>";
                    match net {
                        Net::Hotel | Net::Portal => { let code = if net == Net::Portal { "511 Network Authentication Required" } else { "200 OK" };
                            let _ = s.write_all(format!("HTTP/1.1 {code}\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}", page.len()).as_bytes()).await; }
                        Net::Cut => { let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 5000\r\n\r\n{\"items\":[").await; }
                        Net::Silent => std::future::pending().await,
                    }
                });
            }
        });
        at
    }

    /// `work` ends by itself.
    pub async fn ends<T>(work: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(std::time::Duration::from_secs(20), work).await.expect("still waiting")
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

    /// The hotel's page is no answer; what a server of one's own calls a page and isn't one is, whole.
    #[tokio::test]
    async fn a_sign_in_page_is_not_an_answer() {
        use axum::{response::Html, routing::get, Router};
        let app = Router::new()
            .route("/hotel", get(|| async { Html("\n<!DOCTYPE html><h1>Welcome! Sign in</h1>") }))
            .route("/home-made", get(|| async { Html("data: {\"a\":1}\n\ndata: [DONE]\n\n") }))
            .route("/away", get(|| async { axum::response::Redirect::temporary("/hotel") }))
            .route("/down", get(|| async { (axum::http::StatusCode::BAD_GATEWAY, Html("<h1>Bad gateway</h1>")) }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        let ask = |p: &str| { let u = format!("{at}/{p}"); async move { super::no_web_page(reqwest::get(u).await.unwrap(), "Google").await } };
        for page in ["hotel", "away"] {
            let said = ask(page).await.unwrap_err().to_string();
            assert!(said.starts_with("Google didn't answer: a web page came back instead. On a hotel") && crate::commands::messages::resume::transient_message(&said), "{said}");
        }
        assert_eq!(ask("home-made").await.unwrap().text().await.unwrap(), "data: {\"a\":1}\n\ndata: [DONE]\n\n");
        assert_eq!(ask("down").await.unwrap().status(), 502, "the service's own trouble keeps its words");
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
