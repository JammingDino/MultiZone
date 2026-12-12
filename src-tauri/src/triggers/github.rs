//! GitHub issues and pull requests as a trigger source, by polling
//! (docs/TRIGGERS.md): a token from the keychain, a repo and one of four
//! filters. GitHub's own webhooks would need a public address. The first poll
//! only notes what is already there. `MULTIZONE_GITHUB_BASE` points the
//! requests at a fake server (`fakes.rs`) for tests.

use crate::error::{AppError, AppResult};
use serde_json::{json, Value};

pub const EVENTS: &[&str] = &["issue", "pr", "label", "comment"];
const MAX_PER_POLL: usize = 20;

pub fn base() -> String {
    std::env::var("MULTIZONE_GITHUB_BASE").ok().filter(|b| !b.is_empty()).map(|b| b.trim_end_matches('/').to_string()).unwrap_or_else(|| "https://api.github.com".into())
}

/// Check and fill a github trigger's settings.
pub fn check(o: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    let s = |o: &serde_json::Map<String, Value>, k: &str| o.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let repo = s(o, "repo");
    let ok = repo.split('/').count() == 2 && repo.split('/').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)));
    if !ok {
        return Err("A GitHub trigger needs the repository as owner/name (config.repo).".into());
    }
    let event = if s(o, "event").is_empty() { "issue".to_string() } else { s(o, "event") };
    if !EVENTS.contains(&event.as_str()) {
        return Err(format!("A GitHub trigger's event is one of {}: a new issue, a new PR, a label added, a comment mentioning a word.", EVENTS.join(", ")));
    }
    if event == "label" && s(o, "label").is_empty() {
        return Err("A label trigger needs the label's name (config.label).".into());
    }
    if event == "comment" && s(o, "word").is_empty() {
        return Err("A comment trigger needs the word to look for (config.word).".into());
    }
    o.insert("repo".into(), json!(repo));
    o.insert("event".into(), json!(event));
    Ok(())
}

fn lower(v: &Value) -> String {
    v.as_str().unwrap_or("").to_lowercase()
}

fn issue_event(kind: &str, repo: &str, issue: &Value) -> Value {
    let labels: Vec<&str> = issue["labels"].as_array().map(|l| l.iter().filter_map(|l| l["name"].as_str()).collect()).unwrap_or_default();
    json!({
        "kind": kind, "repo": repo, "number": issue["number"], "title": issue["title"], "body": issue["body"].as_str().unwrap_or(""),
        "url": issue["html_url"], "author": issue["user"]["login"], "labels": labels.join(", "), "state": issue["state"],
    })
}

/// What is new in one response: the events to fire (oldest first) and the new
/// bookmark. `last` is None on the first poll, which fires nothing.
pub fn extract(cfg: &Value, items: &[Value], last: Option<i64>) -> (Vec<(String, Value)>, i64) {
    let event = cfg["event"].as_str().unwrap_or("issue");
    let repo = cfg["repo"].as_str().unwrap_or("");
    let id_of = |i: &Value| if event == "issue" || event == "pr" { i["number"].as_i64() } else { i["id"].as_i64() }.unwrap_or(0);
    let newest = items.iter().map(id_of).max().unwrap_or(0).max(last.unwrap_or(0));
    let Some(last) = last else { return (vec![], newest) };
    let (label, word) = (lower(&cfg["label"]), lower(&cfg["word"]));
    let mut fresh: Vec<&Value> = items.iter().filter(|i| id_of(i) > last).collect();
    fresh.sort_by_key(|i| id_of(i));
    let mut out = vec![];
    for i in fresh {
        let is_pr = !i["pull_request"].is_null();
        let (source, ev) = match event {
            "issue" | "pr" if is_pr == (event == "pr") => {
                let what = if is_pr { "pull request" } else { "issue" };
                (format!("a new {what} #{} in {repo}: \"{}\"", i["number"], i["title"].as_str().unwrap_or("")), issue_event(what, repo, i))
            }
            "label" if i["event"] == "labeled" && (label.is_empty() || lower(&i["label"]["name"]) == label) => {
                let mut e = issue_event("label", repo, &i["issue"]);
                e["label"] = i["label"]["name"].clone();
                e["labeledBy"] = i["actor"]["login"].clone();
                (format!("label \"{}\" was added to #{} in {repo}", i["label"]["name"].as_str().unwrap_or(""), i["issue"]["number"]), e)
            }
            "comment" if word.is_empty() || lower(&i["body"]).contains(&word) => {
                let number: Option<i64> = i["issue_url"].as_str().and_then(|u| u.rsplit('/').next()).and_then(|n| n.parse().ok());
                let e = json!({ "kind": "comment", "repo": repo, "number": number, "body": i["body"].as_str().unwrap_or(""), "url": i["html_url"], "author": i["user"]["login"] });
                (format!("{} commented \"{}\" on #{} in {repo}", i["user"]["login"].as_str().unwrap_or("someone"), cfg["word"].as_str().unwrap_or(""), number.unwrap_or(0)), e)
            }
            _ => continue,
        };
        out.push((source, ev));
    }
    out.truncate(MAX_PER_POLL);
    (out, newest)
}

/// Ask GitHub and say what is new. State keys: `ghPrimed`, `ghLast`.
pub async fn poll(http: &reqwest::Client, cfg: &Value, token: &str, state: &Value) -> AppResult<(Vec<(String, Value)>, Value)> {
    let repo = cfg["repo"].as_str().unwrap_or("");
    let path = match cfg["event"].as_str().unwrap_or("issue") {
        "label" => "issues/events?per_page=50",
        "comment" => "issues/comments?sort=created&direction=desc&per_page=50",
        _ => "issues?state=all&sort=created&direction=desc&per_page=50",
    };
    let resp = http
        .get(format!("{}/repos/{repo}/{path}", base()))
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", "MultiZone")
        .send()
        .await
        .map_err(|e| AppError::Other(format!("GitHub didn't answer: {e}")))?;
    let status = resp.status();
    let body: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let msg = body["message"].as_str().unwrap_or("");
        return Err(AppError::Other(format!("GitHub said {status} for {repo}{}{msg}", if msg.is_empty() { "" } else { ": " })));
    }
    let items = body.as_array().cloned().unwrap_or_default();
    let last = (state["ghPrimed"].as_bool() == Some(true)).then(|| state["ghLast"].as_i64().unwrap_or(0));
    let (events, newest) = extract(cfg, &items, last);
    Ok((events, json!({ "ghPrimed": true, "ghLast": newest })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issues() -> Vec<Value> {
        vec![
            json!({ "number": 3, "title": "A PR", "body": "pr body", "pull_request": {}, "user": { "login": "ana" }, "html_url": "u3", "labels": [] }),
            json!({ "number": 2, "title": "Crash", "body": "It crashes on start", "user": { "login": "bo" }, "html_url": "u2", "labels": [{ "name": "bug" }] }),
            json!({ "number": 1, "title": "Old", "body": "", "user": { "login": "bo" }, "html_url": "u1", "labels": [] }),
        ]
    }

    #[test]
    fn the_first_poll_only_notes_and_later_polls_fire_new_issues_or_prs() {
        let issue = json!({ "repo": "o/r", "event": "issue" });
        let (none, newest) = extract(&issue, &issues(), None);
        assert!((none.len(), newest) == (0, 3), "first poll fires nothing");
        let (fire, newest) = extract(&issue, &issues(), Some(1));
        assert_eq!((fire.len(), newest), (1, 3), "the PR isn't an issue");
        assert_eq!(fire[0].1["title"], "Crash");
        assert_eq!(fire[0].1["body"], "It crashes on start");
        assert_eq!(fire[0].1["labels"], "bug");
        let (prs, _) = extract(&json!({ "repo": "o/r", "event": "pr" }), &issues(), Some(1));
        assert_eq!((prs.len(), prs[0].1["kind"].clone()), (1, json!("pull request")));
        assert!(extract(&issue, &issues(), Some(3)).0.is_empty(), "nothing new");
    }

    #[test]
    fn labels_and_comments_are_filtered() {
        let events = vec![
            json!({ "id": 11, "event": "labeled", "label": { "name": "Urgent" }, "actor": { "login": "ana" }, "issue": { "number": 5, "title": "T", "body": "B", "user": { "login": "bo" }, "labels": [] } }),
            json!({ "id": 12, "event": "closed", "issue": { "number": 5 } }),
            json!({ "id": 13, "event": "labeled", "label": { "name": "docs" }, "issue": { "number": 6 } }),
        ];
        let (fire, newest) = extract(&json!({ "repo": "o/r", "event": "label", "label": "urgent" }), &events, Some(10));
        assert_eq!((fire.len(), newest), (1, 13));
        assert_eq!(fire[0].1["number"], 5);
        let comments = vec![
            json!({ "id": 7, "body": "please deploy now", "user": { "login": "ana" }, "issue_url": "https://x/repos/o/r/issues/9", "html_url": "c7" }),
            json!({ "id": 8, "body": "thanks", "user": { "login": "bo" }, "issue_url": "https://x/repos/o/r/issues/9", "html_url": "c8" }),
        ];
        let (fire, _) = extract(&json!({ "repo": "o/r", "event": "comment", "word": "Deploy" }), &comments, Some(0));
        assert_eq!(fire.len(), 1);
        assert_eq!((fire[0].1["number"].clone(), fire[0].1["body"].clone()), (json!(9), json!("please deploy now")));
    }

    #[test]
    fn settings_are_checked() {
        let mut o = json!({ "repo": " o/r ", "event": "label", "label": "x" }).as_object().unwrap().clone();
        assert!(check(&mut o).is_ok() && o["repo"] == "o/r");
        for bad in [json!({ "repo": "nope" }), json!({ "repo": "o/r", "event": "star" }), json!({ "repo": "o/r", "event": "label" }), json!({ "repo": "o/r", "event": "comment" })] {
            assert!(check(&mut bad.as_object().unwrap().clone()).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn polling_a_fake_github_notes_first_then_fires_new_issues() {
        let f: crate::triggers::fakes::Fake = Default::default();
        crate::triggers::fakes::add_issue(&f, "Already here", "old", false);
        let url = crate::triggers::fakes::serve_github(f.clone(), 0).await;
        std::env::set_var("MULTIZONE_GITHUB_BASE", &url);
        let http = reqwest::Client::new();
        let cfg = json!({ "repo": "o/r", "event": "issue" });
        let (events, state) = poll(&http, &cfg, "ghtoken", &json!({})).await.unwrap();
        assert!(events.is_empty(), "the first poll only notes");
        crate::triggers::fakes::add_issue(&f, "Login is broken", "Steps: open the app", false);
        crate::triggers::fakes::add_issue(&f, "A PR", "x", true);
        let (events, state) = poll(&http, &cfg, "ghtoken", &state).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!((events[0].1["title"].clone(), events[0].1["body"].clone()), (json!("Login is broken"), json!("Steps: open the app")));
        assert!(poll(&http, &cfg, "ghtoken", &state).await.unwrap().0.is_empty());
        assert!(poll(&http, &cfg, "wrong", &state).await.unwrap_err().to_string().contains("401"));
    }
}
