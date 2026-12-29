//! Fake IMAP and Google servers for tests, and for a live check on a test
//! instance: `FAKE_IMAP_PORT=8911 FAKE_GOOGLE_PORT=8912 cargo test --lib
//! serve_fakes_for_a_live_check -- --ignored --nocapture` serves both until
//! stopped; `POST /fake/mail {from, subject, body}` delivers a message to
//! both mailboxes, `POST /fake/event {summary, inMinutes}` adds an event.
//! A fake GitHub (FAKE_GITHUB_PORT, token "ghtoken") serves a repo's issues,
//! issue events and comments; `POST /fake/issue {title, body, pr?}`,
//! `/fake/label {number, label}` and `/fake/comment {number, body}` add to it.
//! What the app makes (Gmail drafts, GitHub comments and labels) is kept in
//! `drafts` and `posted`, and listed at `GET /fake/made` on either server.

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Form, Json, Router,
};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub const CLIENT_ID: &str = "fake-client.apps.googleusercontent.com";

#[derive(Default)]
pub struct Shared {
    /// (uid, raw message), shared by the IMAP mailbox and Gmail.
    pub mail: Vec<(u32, String)>,
    pub events: Vec<Value>,
    pub challenge: String,
    pub revoked: bool,
    pub refreshes: u32,
    pub issues: Vec<Value>,
    pub gh_events: Vec<Value>,
    pub gh_comments: Vec<Value>,
    /// The scope the last sign-in asked for, granted as asked.
    pub scope: String,
    /// Drafts created: `{to, subject, body, inReplyTo, threadId}` decoded from the raw message.
    pub drafts: Vec<Value>,
    /// Comments and labels the app posted: `{repo, issue, kind, body | labels}`.
    pub posted: Vec<Value>,
}

pub type Fake = Arc<Mutex<Shared>>;

pub fn add_mail(f: &Fake, from: &str, subject: &str, body: &str) -> u32 {
    let mut s = f.lock().unwrap();
    let uid = s.mail.iter().map(|m| m.0).max().unwrap_or(0) + 1;
    let raw = format!("From: {from}\r\nTo: me@example.com\r\nSubject: {subject}\r\nDate: Sat, 12 Dec 2026 10:00:00 +1300\r\nMessage-ID: <{uid}@fake>\r\n\r\n{body}");
    s.mail.push((uid, raw));
    uid
}

/// A new issue (or PR) in the repo; its number is the next free one.
pub fn add_issue(f: &Fake, title: &str, body: &str, pr: bool) -> u64 {
    let mut s = f.lock().unwrap();
    let number = s.issues.len() as u64 + 1;
    let mut i = json!({ "number": number, "title": title, "body": body, "state": "open", "user": { "login": "ana" }, "labels": [], "html_url": format!("https://github.example/o/r/issues/{number}") });
    if pr {
        i["pull_request"] = json!({ "url": "x" });
    }
    s.issues.push(i);
    number
}

pub fn add_label(f: &Fake, number: u64, label: &str) {
    let mut s = f.lock().unwrap();
    let id = s.gh_events.len() as u64 + 100;
    let Some(issue) = s.issues.iter_mut().find(|i| i["number"] == number) else { return };
    issue["labels"].as_array_mut().unwrap().push(json!({ "name": label }));
    let issue = issue.clone();
    s.gh_events.push(json!({ "id": id, "event": "labeled", "label": { "name": label }, "actor": { "login": "ana" }, "issue": issue }));
}

pub fn add_comment(f: &Fake, number: u64, body: &str) {
    let mut s = f.lock().unwrap();
    let id = s.gh_comments.len() as u64 + 500;
    s.gh_comments.push(json!({ "id": id, "body": body, "user": { "login": "bo" }, "issue_url": format!("https://api.github.example/repos/o/r/issues/{number}"), "html_url": format!("https://github.example/o/r/issues/{number}#c{id}") }));
}

pub fn add_event(f: &Fake, summary: &str, in_minutes: i64) {
    let now = chrono::Utc::now();
    let start = now + chrono::Duration::minutes(in_minutes);
    let mut s = f.lock().unwrap();
    let id = format!("e{}", s.events.len() + 1);
    s.events.push(json!({
        "id": id, "summary": summary, "status": "confirmed", "htmlLink": format!("https://calendar.example/{id}"),
        "start": { "dateTime": start.to_rfc3339() }, "end": { "dateTime": (start + chrono::Duration::minutes(30)).to_rfc3339() },
        "created": now.to_rfc3339(), "attendees": [{ "email": "ana@example.com" }],
    }));
}

/// The IMAP side: plain TCP, the commands `imap::poll` sends, password "secret".
pub async fn serve_imap(f: Fake, port: u16) -> u16 {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else { return };
            let f = f.clone();
            tokio::spawn(async move {
                let (r, mut w) = sock.into_split();
                let mut r = BufReader::new(r);
                let _ = w.write_all(b"* OK fake ready\r\n").await;
                let mut line = String::new();
                while { line.clear(); r.read_line(&mut line).await.unwrap_or(0) > 0 } {
                    let Some((tag, rest)) = line.trim_end().split_once(' ') else { continue };
                    let up = rest.to_ascii_uppercase();
                    let mail = f.lock().unwrap().mail.clone();
                    let next = mail.iter().map(|m| m.0).max().unwrap_or(0) + 1;
                    let reply = if up.starts_with("LOGIN") {
                        if rest.ends_with("\"secret\"") { format!("{tag} OK logged in\r\n") } else { format!("{tag} NO bad password\r\n") }
                    } else if up.starts_with("SELECT") {
                        format!("* {} EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n* OK [UIDNEXT {next}] ok\r\n{tag} OK selected\r\n", mail.len())
                    } else if up.starts_with("UID SEARCH UID") || up.starts_with("UID SEARCH SINCE") {
                        let from: u32 = rest.split_whitespace().nth(3).and_then(|r| r.split(':').next()).and_then(|n| n.parse().ok()).unwrap_or(1);
                        let mut ids: Vec<String> = mail.iter().filter(|m| m.0 >= from).map(|m| m.0.to_string()).collect();
                        if ids.is_empty() && next > 1 { ids.push((next - 1).to_string()); }
                        format!("* SEARCH {}\r\n{tag} OK done\r\n", ids.join(" "))
                    } else if up.starts_with("UID FETCH") {
                        let uid: u32 = rest.split_whitespace().nth(2).and_then(|n| n.parse().ok()).unwrap_or(0);
                        match mail.iter().find(|m| m.0 == uid) {
                            Some(m) => {
                                // `<0.n>`: the first n bytes of it.
                                let most = rest.split_once("<0.").and_then(|(_, n)| n.split('>').next()?.parse().ok()).unwrap_or(usize::MAX);
                                let raw = &m.1[..most.min(m.1.len())];
                                format!("* 1 FETCH (UID {uid} BODY[] {{{}}}\r\n{raw})\r\n{tag} OK done\r\n", raw.len())
                            }
                            None => format!("{tag} OK done\r\n"),
                        }
                    } else if up.starts_with("LOGOUT") {
                        format!("* BYE\r\n{tag} OK bye\r\n")
                    } else {
                        format!("{tag} BAD unknown\r\n")
                    };
                    if w.write_all(reply.as_bytes()).await.is_err() { return; }
                }
            });
        }
    });
    port
}

fn authorized(h: &HeaderMap) -> bool {
    matches!(h.get("authorization").and_then(|v| v.to_str().ok()), Some("Bearer at1") | Some("Bearer at2"))
}

async fn auth(State(f): State<Fake>, Query(q): Query<HashMap<String, String>>) -> Response {
    {
        let mut s = f.lock().unwrap();
        s.challenge = q.get("code_challenge").cloned().unwrap_or_default();
        s.scope = q.get("scope").cloned().unwrap_or_default();
    }
    if q.get("client_id").map(String::as_str) != Some(CLIENT_ID) {
        return (StatusCode::BAD_REQUEST, "unknown client").into_response();
    }
    let to = format!("{}?code=code1&state={}", q["redirect_uri"], q.get("state").cloned().unwrap_or_default());
    Redirect::to(&to).into_response()
}

async fn token(State(f): State<Fake>, Form(form): Form<HashMap<String, String>>) -> Response {
    let mut s = f.lock().unwrap();
    let bad = |e: &str| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
    if form.get("client_id").map(String::as_str) != Some(CLIENT_ID) || form.get("client_secret").map(String::as_str) != Some("fake-secret") {
        return bad("invalid_client");
    }
    match form.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let verifier = form.get("code_verifier").cloned().unwrap_or_default();
            if form.get("code").map(String::as_str) != Some("code1") || crate::google::challenge(&verifier) != s.challenge {
                return bad("invalid_grant");
            }
            let id_token = format!("h.{}.s", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(br#"{"email":"me@example.com"}"#));
            let scope = s.scope.clone();
            Json(json!({ "access_token": "at1", "expires_in": 3600, "refresh_token": "rt1", "scope": scope, "id_token": id_token })).into_response()
        }
        Some("refresh_token") if form.get("refresh_token").map(String::as_str) == Some("rt1") && !s.revoked => {
            s.refreshes += 1;
            Json(json!({ "access_token": "at2", "expires_in": 3600 })).into_response()
        }
        _ => bad("invalid_grant"),
    }
}

async fn revoke(State(f): State<Fake>) -> StatusCode {
    f.lock().unwrap().revoked = true;
    StatusCode::OK
}

/// One page of a list, as Google gives it.
fn page(name: &str, all: Vec<Value>, from: Option<usize>, most: Option<usize>) -> Json<Value> {
    let (from, most) = (from.unwrap_or(0), most.unwrap_or(100));
    let next = (from + most < all.len()).then(|| (from + most).to_string());
    Json(json!({ name: all.into_iter().skip(from).take(most).collect::<Vec<_>>(), "nextPageToken": next }))
}

async fn messages(State(f): State<Fake>, h: HeaderMap, Query(q): Query<Vec<(String, String)>>) -> Response {
    if !authorized(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let query = q.iter().find(|(k, _)| k == "q").map(|(_, v)| v.to_lowercase()).unwrap_or_default();
    let words: Vec<&str> = query.split_whitespace().filter(|w| !w.starts_with("newer_than:") && !w.starts_with("after:") && !w.starts_with("label:")).map(|w| w.trim_start_matches("from:")).collect();
    let mail = f.lock().unwrap().mail.clone();
    let hits: Vec<Value> = mail.iter().rev().filter(|(_, raw)| words.iter().all(|w| raw.to_lowercase().contains(w))).map(|(uid, _)| json!({ "id": format!("m{uid}"), "threadId": format!("t{uid}") })).collect();
    let get = |k: &str| q.iter().find(|(n, _)| n == k).and_then(|(_, v)| v.parse::<usize>().ok());
    page("messages", hits, get("pageToken"), get("maxResults")).into_response()
}

async fn message(State(f): State<Fake>, h: HeaderMap, Path(id): Path<String>, Query(q): Query<Vec<(String, String)>>) -> Response {
    if !authorized(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let uid: u32 = id.trim_start_matches('m').parse().unwrap_or(0);
    let Some((_, raw)) = f.lock().unwrap().mail.iter().find(|m| m.0 == uid).cloned() else { return StatusCode::NOT_FOUND.into_response() };
    if raw.starts_with("X-Broken") {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    let parsed = crate::triggers::mail::parse(raw.as_bytes());
    if q.iter().any(|(k, v)| k == "format" && v == "raw") {
        return Json(json!({ "id": id, "threadId": format!("t{uid}"), "labelIds": ["INBOX"], "raw": base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw.as_bytes()) })).into_response();
    }
    let headers: Vec<Value> = ["From", "Subject", "Date"].iter().map(|n| json!({ "name": n, "value": parsed[n.to_lowercase()] })).collect();
    // When Gmail got it: now, unless the mail says so.
    let got = raw.lines().find_map(|l| l.strip_prefix("X-Got: ")).map_or_else(|| crate::commands::now_ts().to_string(), str::to_string);
    Json(json!({ "id": id, "threadId": format!("t{uid}"), "internalDate": got, "snippet": parsed["body"].as_str().unwrap_or("").chars().take(80).collect::<String>(), "payload": { "headers": headers } })).into_response()
}

async fn events(State(f): State<Fake>, h: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    if !authorized(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let t = |k: &str| q.get(k).and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok());
    let items: Vec<Value> = f.lock().unwrap().events.iter().filter(|e| {
        let start = chrono::DateTime::parse_from_rfc3339(e["start"]["dateTime"].as_str().unwrap_or("")).ok();
        let created = chrono::DateTime::parse_from_rfc3339(e["created"].as_str().unwrap_or("")).ok();
        t("timeMin").map_or(true, |m| start.is_some_and(|s| s >= m))
            && t("timeMax").map_or(true, |m| start.is_some_and(|s| s <= m))
            && t("updatedMin").map_or(true, |m| created.is_some_and(|c| c >= m))
    }).cloned().collect();
    // Asked for single events, a repeating one comes back once for each time it happens.
    let single = q.get("singleEvents").is_some_and(|s| s == "true");
    let items = items.into_iter().flat_map(|e| {
        let times = if single && !e["recurrence"].is_null() { 20 } else { 1 };
        (0..times).map(move |i| { let mut e = e.clone(); if times > 1 { e["id"] = json!(format!("{}_{i}", e["id"].as_str().unwrap_or(""))); } e })
    }).collect();
    let get = |k: &str| q.get(k).and_then(|v| v.parse().ok());
    page("items", items, get("pageToken"), get("maxResults")).into_response()
}

async fn create_draft(State(f): State<Fake>, h: HeaderMap, Json(b): Json<Value>) -> Response {
    if !authorized(&h) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(b["message"]["raw"].as_str().unwrap_or("").trim_end_matches('=')).unwrap_or_default();
    let text = String::from_utf8_lossy(&raw);
    let header = |n: &str| text.split("\r\n\r\n").next().unwrap_or("").lines().find_map(|l| l.strip_prefix(&format!("{n}: ")).map(str::to_string)).unwrap_or_default();
    let parsed = crate::triggers::mail::parse(&raw);
    let mut s = f.lock().unwrap();
    let id = format!("d{}", s.drafts.len() + 1);
    s.drafts.push(json!({ "id": id, "to": parsed["to"], "subject": parsed["subject"], "body": parsed["body"], "inReplyTo": header("In-Reply-To"), "threadId": b["message"]["threadId"] }));
    Json(json!({ "id": id, "message": { "id": format!("m-{id}"), "threadId": b["message"]["threadId"] } })).into_response()
}

async fn made(State(f): State<Fake>) -> Json<Value> {
    let s = f.lock().unwrap();
    Json(json!({ "drafts": s.drafts, "posted": s.posted }))
}

/// The Google side over HTTP: OAuth (auth redirect, token, revoke), Gmail and
/// Calendar's few endpoints, and `/fake/*` to add mail and events.
pub async fn serve_google(f: Fake, port: u16) -> String {
    let app = Router::new()
        .route("/o/oauth2/v2/auth", get(auth))
        .route("/token", post(token))
        .route("/revoke", post(revoke))
        .route("/gmail/v1/users/me/messages", get(messages))
        .route("/gmail/v1/users/me/messages/:id", get(message))
        .route("/gmail/v1/users/me/drafts", post(create_draft))
        .route("/calendar/v3/calendars/:cal/events", get(events))
        .route("/fake/made", get(made))
        .route("/fake/mail", post(|State(f): State<Fake>, Json(b): Json<Value>| async move {
            let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
            Json(json!({ "uid": add_mail(&f, &s("from"), &s("subject"), &s("body")) }))
        }))
        .route("/fake/event", post(|State(f): State<Fake>, Json(b): Json<Value>| async move {
            add_event(&f, b["summary"].as_str().unwrap_or("Event"), b["inMinutes"].as_i64().unwrap_or(10));
            StatusCode::NO_CONTENT
        }))
        .with_state(f);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn gh_list(h: &HeaderMap, q: &HashMap<String, String>, items: Vec<Value>) -> Response {
    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer ghtoken") {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "message": "Bad credentials" }))).into_response();
    }
    // Newest first and a page at a time, as GitHub's lists are.
    let n = |k: &str, d: usize| q.get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let per = n("per_page", 30);
    Json(items.into_iter().rev().skip((n("page", 1) - 1) * per).take(per).collect::<Vec<_>>()).into_response()
}

/// A fake GitHub over HTTP: one repo's issues, issue events and comments.
pub async fn serve_github(f: Fake, port: u16) -> String {
    let app = Router::new()
        .route("/repos/:owner/:repo/issues", get(|State(f): State<Fake>, h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move { let v = f.lock().unwrap().issues.clone(); gh_list(&h, &q, v) }))
        .route("/repos/:owner/:repo/issues/events", get(|State(f): State<Fake>, h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move { let v = f.lock().unwrap().gh_events.clone(); gh_list(&h, &q, v) }))
        .route("/repos/:owner/:repo/issues/comments", get(|State(f): State<Fake>, h: HeaderMap, Query(q): Query<HashMap<String, String>>| async move { let v = f.lock().unwrap().gh_comments.clone(); gh_list(&h, &q, v) }))
        .route("/repos/:owner/:repo/issues/:number/:what", post(|State(f): State<Fake>, h: HeaderMap, Path((owner, repo, number, what)): Path<(String, String, u64, String)>, Json(b): Json<Value>| async move {
            if h.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer ghtoken") {
                return (StatusCode::UNAUTHORIZED, Json(json!({ "message": "Bad credentials" }))).into_response();
            }
            let mut s = f.lock().unwrap();
            let mut made = json!({ "repo": format!("{owner}/{repo}"), "issue": number, "kind": what });
            match what.as_str() {
                "comments" => made["body"] = b["body"].clone(),
                "labels" => made["labels"] = b["labels"].clone(),
                _ => return StatusCode::NOT_FOUND.into_response(),
            }
            s.posted.push(made);
            let url = format!("https://github.example/{owner}/{repo}/issues/{number}#made{}", s.posted.len());
            (StatusCode::CREATED, Json(if what == "labels" { b["labels"].clone() } else { json!({ "html_url": url }) })).into_response()
        }))
        .route("/fake/made", get(made))
        .route("/fake/issue", post(|State(f): State<Fake>, Json(b): Json<Value>| async move {
            Json(json!({ "number": add_issue(&f, b["title"].as_str().unwrap_or("Issue"), b["body"].as_str().unwrap_or(""), b["pr"].as_bool().unwrap_or(false)) }))
        }))
        .route("/fake/label", post(|State(f): State<Fake>, Json(b): Json<Value>| async move {
            add_label(&f, b["number"].as_u64().unwrap_or(1), b["label"].as_str().unwrap_or("bug"));
            StatusCode::NO_CONTENT
        }))
        .route("/fake/comment", post(|State(f): State<Fake>, Json(b): Json<Value>| async move {
            add_comment(&f, b["number"].as_u64().unwrap_or(1), b["body"].as_str().unwrap_or(""));
            StatusCode::NO_CONTENT
        }))
        .with_state(f);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

pub const CLIENT_JSON: &str = r#"{"installed":{"client_id":"fake-client.apps.googleusercontent.com","client_secret":"fake-secret"}}"#;

#[tokio::test]
#[ignore]
async fn serve_fakes_for_a_live_check() {
    let f: Fake = Default::default();
    add_mail(&f, "Old <old@example.com>", "Already here", "Before the trigger");
    let port = |k: &str, d: u16| std::env::var(k).ok().and_then(|p| p.parse().ok()).unwrap_or(d);
    let imap = serve_imap(f.clone(), port("FAKE_IMAP_PORT", 8911)).await;
    let google = serve_google(f.clone(), port("FAKE_GOOGLE_PORT", 8912)).await;
    add_issue(&f, "Already here", "Before the trigger", false);
    let github = serve_github(f.clone(), port("FAKE_GITHUB_PORT", 8913)).await;
    println!("fake IMAP on 127.0.0.1:{imap} (password \"secret\"), fake Google at {google}; client JSON: {CLIENT_JSON}; fake GitHub at {github} (token \"ghtoken\", repo any owner/name)");
    let minutes = port("FAKE_MINUTES", 60) as u64;
    tokio::time::sleep(std::time::Duration::from_secs(minutes * 60)).await;
}
