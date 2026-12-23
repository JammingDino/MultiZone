//! Update requests go to GitHub with no credentials first. The repository is
//! public, so that works, and it keeps working after the built-in token expires.
//! Only when GitHub answers "not visible" (404, 401, 403) is the token tried,
//! once, and only for GitHub's own hosts. Any other failure (offline, 5xx,
//! timeout) never sends it.

use crate::updater_token::updater_token;

/// True when an unauthenticated request to `url` was answered "not visible".
async fn not_visible(url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("MultiZone")
        .build()
    else {
        return false;
    };
    // HEAD: only the status matters, and an installer is large.
    match client.head(url).send().await {
        Ok(r) => matches!(r.status().as_u16(), 401 | 403 | 404),
        Err(_) => false,
    }
}

fn is_github(url: &str) -> bool {
    let Ok(u) = reqwest::Url::parse(url) else { return false };
    let Some(host) = u.host_str() else { return false };
    u.scheme() == "https"
        && (matches!(host, "github.com" | "api.github.com") || host.ends_with("githubusercontent.com") && (host == "raw.githubusercontent.com" || host.ends_with(".githubusercontent.com")))
}

/// The `Authorization` value to retry `url` with, or `None` to give up
/// (visible, other error, not GitHub, or no token in this build).
pub async fn retry_authorization(url: &str) -> Option<String> {
    if !is_github(url) {
        return None;
    }
    let token = updater_token()?;
    not_visible(url).await.then(|| format!("Bearer {token}"))
}

/// For the window: its check or download failed, may it retry with the token?
/// Hands the header over only for GitHub URLs that answer "not visible".
#[tauri::command(root = "crate")]
pub async fn updater_retry_authorization(urls: Vec<String>) -> Option<String> {
    // Every URL must qualify, so a manifest cannot steer the token elsewhere.
    for u in &urls {
        if !is_github(u) {
            return None;
        }
    }
    retry_authorization(urls.first()?).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{http::{HeaderMap, StatusCode}, routing::head, Router};
    use std::sync::{Arc, Mutex};

    async fn server(seen: Arc<Mutex<Vec<bool>>>) -> String {
        let route = |code: u16| {
            let seen = seen.clone();
            head(move |h: HeaderMap| async move {
                seen.lock().unwrap().push(h.contains_key("authorization"));
                StatusCode::from_u16(code).unwrap()
            })
        };
        let app = Router::new()
            .route("/ok", route(200))
            .route("/gone", route(404))
            .route("/unauth", route(401))
            .route("/forbidden", route(403))
            .route("/broken", route(500));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn the_token_is_tried_only_after_a_not_visible_answer() {
        let seen = Arc::new(Mutex::new(vec![]));
        let base = server(seen.clone()).await;
        for p in ["gone", "unauth", "forbidden"] {
            assert!(not_visible(&format!("{base}/{p}")).await, "{p}");
        }
        for p in ["ok", "broken"] {
            assert!(!not_visible(&format!("{base}/{p}")).await, "{p}");
        }
        // A closed port is "offline", not "not visible".
        assert!(!not_visible("http://127.0.0.1:1/x").await);
        // The first request never carries credentials.
        assert!(seen.lock().unwrap().iter().all(|had| !had));
    }

    #[test]
    fn the_token_goes_only_to_github() {
        assert!(is_github("https://api.github.com/repos/a/b/releases/assets/1"));
        assert!(is_github("https://raw.githubusercontent.com/a/b/main/x.json"));
        assert!(!is_github("http://github.com/x"));
        assert!(!is_github("https://github.com.evil.example/x"));
        assert!(!is_github("https://evilgithubusercontent.com/x"));
        assert!(!is_github("http://127.0.0.1:9/x"));
    }
}
