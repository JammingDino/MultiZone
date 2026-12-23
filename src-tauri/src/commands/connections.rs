//! Settings → Connections: find what already runs on this computer, and try a
//! sign-in before it is saved. Everything else the page shows comes from the
//! providers, MCP, Google and trigger commands.
//!
//! Finding is also what the first-run screen does by itself, on a computer.
//! Neither is a model's to call: `app_control` refuses the routes
//! (`tools::app_control::refusal`), since an agent could use them to look
//! around the machine or to send a password somewhere.

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::triggers::{github, imap};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tauri::State;

/// The ports local servers use unless told otherwise, and who usually sits there.
const USUAL: [(u16, &str); 9] = [
    (11434, "Ollama"),
    (1234, "LM Studio"),
    (8080, "llama.cpp"),
    (8000, "Local models"),
    (1337, "Jan"),
    (5001, "KoboldCpp"),
    (4891, "GPT4All"),
    (5000, "Local models"),
    (8888, "SearXNG"),
];

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalService {
    /// "models" (an OpenAI-style model server) or "search" (a SearXNG).
    pub kind: &'static str,
    pub name: String,
    /// What to save: the base URL of a provider, or the SearXNG address.
    pub url: String,
    pub models: Vec<String>,
    /// It is there but wants a key before it lists its models.
    pub needs_key: bool,
}

/// `MULTIZONE_FIND_PORTS="18901=Ollama,18904"` replaces the list, so a test never knocks on a real server's port.
fn ports(over: Option<&str>) -> Vec<(u16, String)> {
    match over {
        Some(list) => list
            .split(',')
            .filter_map(|e| {
                let (port, name) = e.split_once('=').unwrap_or((e, "Local models"));
                Some((port.trim().parse().ok()?, name.trim().to_string()))
            })
            .collect(),
        None => USUAL.iter().map(|(p, n)| (*p, n.to_string())).collect(),
    }
}

/// This computer only, and no redirect that would lead off it.
fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        // Long enough for a server that is busy or just waking; a port nobody listens on answers at once.
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap_or_default()
}

/// The answer as JSON, if it is that and no bigger than a list of models can be.
async fn small_json(mut resp: reqwest::Response) -> Option<Value> {
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        body.extend_from_slice(&chunk);
        if body.len() > 4 << 20 {
            return None;
        }
    }
    serde_json::from_slice(&body).ok()
}

async fn probe(http: &reqwest::Client, port: u16, name: String) -> Option<LocalService> {
    let root = format!("http://127.0.0.1:{port}");
    // Nothing listening is an answer within a millisecond, so one request decides.
    let resp = http.get(format!("{root}/v1/models")).send().await.ok()?;
    let status = resp.status();
    let body = small_json(resp).await;
    let found = |name: String, models: Vec<String>, needs_key| LocalService { kind: "models", name, url: format!("{root}/v1"), models, needs_key };
    if status.is_success() {
        // Ollama with nothing downloaded answers `"data": null`.
        let none = vec![];
        let list = body.as_ref().and_then(|b| b["data"].as_array().or_else(|| (b["object"] == "list" && b["data"].is_null()).then_some(&none)));
        if let Some(list) = list {
            let ids = list.iter().filter_map(|m| m["id"].as_str()).map(String::from).collect();
            return Some(found(name, ids, false));
        }
    }
    if matches!(status.as_u16(), 401 | 403) && body.is_some() {
        return Some(found(name, vec![], true));
    }
    let config = small_json(http.get(format!("{root}/config")).send().await.ok()?).await?;
    config["engines"].is_array().then(|| LocalService { kind: "search", name: "SearXNG".into(), url: root, models: vec![], needs_key: false })
}

/// Model servers and SearXNG on this computer's usual ports. Asks 127.0.0.1 and nothing else.
#[tauri::command(root = "crate")]
pub async fn find_local_services() -> AppResult<Vec<LocalService>> {
    if crate::util::on_phone() {
        return Ok(vec![]);
    }
    let http = client();
    let over = std::env::var("MULTIZONE_FIND_PORTS").ok();
    let found = futures_util::future::join_all(ports(over.as_deref()).into_iter().map(|(p, n)| probe(&http, p, n))).await;
    Ok(found.into_iter().flatten().collect())
}

/// Something to try before it is saved. Nothing here is stored or logged.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Check {
    Search { url: String },
    Mail { config: imap::ImapConfig, password: String },
    Github { repo: String, token: String },
}

/// Try it for real and say what came back, in a sentence.
#[tauri::command(root = "crate")]
pub async fn check_connection(state: State<'_, AppState>, check: Check) -> AppResult<String> {
    match check {
        Check::Search { url } => {
            let n = crate::tools::smart_search::try_searxng(&url).await.map_err(|why| AppError::Invalid(format!("SearXNG: {why}")))?;
            Ok(format!("It works: a test search brought {n} result{}.", if n == 1 { "" } else { "s" }))
        }
        Check::Mail { config, password } => {
            // No bookmark: signs in and opens the folder, and fetches no mail.
            imap::poll(&config, &password, None, 1).await?;
            Ok(format!("It works: signed in as {}.", config.username))
        }
        Check::Github { repo, token } => {
            let mut cfg = serde_json::json!({ "repo": repo });
            github::check(cfg.as_object_mut().expect("an object")).map_err(AppError::Invalid)?;
            github::poll(&state.http, &cfg, &token, &Value::Null, 0).await?;
            Ok(format!("It works: {} can be read.", cfg["repo"].as_str().unwrap_or_default()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A server on a free port that gives one canned answer per path, and counts what it was sent.
    async fn fake(answers: &'static [(&'static str, &'static str, &'static str)]) -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split(' ').nth(1).unwrap_or("").to_string();
                let (code, body) = answers.iter().find(|(p, _, _)| *p == path).map(|(_, c, b)| (*c, *b)).unwrap_or(("404 Not Found", "{}"));
                let _ = s.write_all(format!("HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        port
    }

    #[test]
    fn a_test_replaces_the_port_list_and_never_adds_to_it() {
        assert_eq!(ports(Some("18901, 18904,x")).iter().map(|p| p.0).collect::<Vec<_>>(), [18901, 18904]);
        assert_eq!(ports(Some("18901=Ollama")), [(18901, "Ollama".to_string())]);
        assert!(ports(Some("")).is_empty(), "an empty list looks nowhere");
        assert!(ports(None).iter().any(|p| p.0 == 11434));
    }

    #[tokio::test]
    async fn model_servers_and_searxng_are_told_apart() {
        let http = client();
        let m = fake(&[("/v1/models", "200 OK", r#"{"data":[{"id":"qwen"},{"id":"gemma"}]}"#)]).await;
        let got = probe(&http, m, "Ollama".into()).await.unwrap();
        assert_eq!((got.kind, got.name.as_str(), got.models.len(), got.needs_key), ("models", "Ollama", 2, false));
        assert_eq!(got.url, format!("http://127.0.0.1:{m}/v1"));

        // Running, with nothing downloaded: Ollama says null, others an empty list.
        for none in [r#"{"object":"list","data":null}"#, r#"{"object":"list","data":[]}"#] {
            let port = fake(Box::leak(Box::new([("/v1/models", "200 OK", none)]))).await;
            let got = probe(&http, port, "Ollama".into()).await.unwrap();
            assert!(got.models.is_empty() && !got.needs_key);
        }
        for rubbish in ["<html>hello</html>", "null", r#"{"data":"soon"}"#, ""] {
            let port = fake(Box::leak(Box::new([("/v1/models", "200 OK", rubbish)]))).await;
            assert!(probe(&http, port, "x".into()).await.is_none(), "{rubbish:?} is not a list of models");
        }

        let k = fake(&[("/v1/models", "401 Unauthorized", r#"{"error":"key"}"#)]).await;
        assert!(probe(&http, k, "x".into()).await.unwrap().needs_key);

        let s = fake(&[("/config", "200 OK", r#"{"engines":[{"name":"wikipedia"}]}"#)]).await;
        assert_eq!(probe(&http, s, "x".into()).await.unwrap().kind, "search");

        // Some other program's port is not a connection.
        let other = fake(&[("/config", "200 OK", r#"{"debug":true}"#)]).await;
        assert!(probe(&http, other, "x".into()).await.is_none());
    }

    #[tokio::test]
    async fn a_redirect_off_this_computer_is_not_followed() {
        let http = client();
        // The answer says "go there"; it is not a model list, so there is nothing to offer.
        let p = fake(&[("/v1/models", "302 Found\r\nLocation: http://192.0.2.1/v1/models", "{}")]).await;
        let started = std::time::Instant::now();
        assert!(probe(&http, p, "x".into()).await.is_none());
        assert!(started.elapsed() < Duration::from_secs(1), "it didn't go and ask");
    }
}
