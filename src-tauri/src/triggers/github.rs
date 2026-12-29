//! GitHub issues and pull requests as a trigger source, by polling
//! (docs/TRIGGERS.md): a token from the keychain, a repo and one of four
//! filters. GitHub's own webhooks would need a public address. The first poll
//! only notes what is already there. `MULTIZONE_GITHUB_BASE` points the
//! requests at a fake server (`fakes.rs`) for tests.

use crate::error::{AppError, AppResult};
use serde_json::{json, Value};

pub const EVENTS: &[&str] = &["issue", "pr", "label", "comment"];
/// Of one ordinary poll.
pub const MAX_PER_POLL: usize = 20;

pub fn base() -> String {
    std::env::var("MULTIZONE_GITHUB_BASE").ok().filter(|b| !b.is_empty()).map(|b| b.trim_end_matches('/').to_string()).unwrap_or_else(|| "https://api.github.com".into())
}

/// Check and fill a github trigger's settings.
pub fn check(o: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    let s = |o: &serde_json::Map<String, Value>, k: &str| o.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let repo = s(o, "repo");
    let ok = repo.split('/').count() == 2 && repo.split('/').all(|p| !p.is_empty() && !p.chars().all(|c| c == '.') && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)));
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

/// What the bookmark counts by: an issue's number, an event's or a comment's id.
fn id_of(cfg: &Value, i: &Value) -> i64 {
    if matches!(cfg["event"].as_str().unwrap_or("issue"), "issue" | "pr") { i["number"].as_i64() } else { i["id"].as_i64() }.unwrap_or(0)
}

/// What is new in one response: the events to fire (oldest first) and the new
/// bookmark. `last` is None on the first poll, which fires nothing. Past
/// `most` the bookmark stays before the rest, for the next poll.
pub fn extract(cfg: &Value, items: &[Value], last: Option<i64>, most: usize) -> (Vec<(String, Value)>, i64) {
    let event = cfg["event"].as_str().unwrap_or("issue");
    let repo = cfg["repo"].as_str().unwrap_or("");
    let id_of = |i: &Value| id_of(cfg, i);
    let newest = items.iter().map(id_of).max().unwrap_or(0).max(last.unwrap_or(0));
    let Some(last) = last else { return (vec![], newest) };
    let (label, word) = (lower(&cfg["label"]), lower(&cfg["word"]));
    let mut fresh: Vec<&Value> = items.iter().filter(|i| id_of(i) > last).collect();
    fresh.sort_by_key(|i| id_of(i));
    // One made between two pages pushes the last of the first page onto the second.
    fresh.dedup_by_key(|i| id_of(i));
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
        if out.len() == most {
            return (out, id_of(i) - 1);
        }
        out.push((source, ev));
    }
    (out, newest)
}

/// An answer that is no list (a proxy's page, a broken reply) says nothing about what is there.
fn listed(body: Value) -> AppResult<Vec<Value>> {
    match body {
        Value::Array(items) => Ok(items),
        _ => Err(AppError::Other("GitHub's answer can't be read: it is not a list.".into())),
    }
}

const PER_PAGE: usize = 100;
const WAIT: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 1 } else { 60 });
/// shortcut: past 1000 new ones between two checks the oldest are missed, raise it when a repository is that busy.
const MAX_PAGES: usize = 10;

/// Ask GitHub and say what is new. State keys: `ghPrimed`, `ghLast`.
pub async fn poll(http: &reqwest::Client, cfg: &Value, token: &str, state: &Value, most: usize) -> AppResult<(Vec<(String, Value)>, Value)> {
    let repo = cfg["repo"].as_str().unwrap_or("");
    let path = match cfg["event"].as_str().unwrap_or("issue") {
        "label" => "issues/events?",
        "comment" => "issues/comments?sort=created&direction=desc&",
        _ => "issues?state=all&sort=created&direction=desc&",
    };
    let last = (state["ghPrimed"].as_bool() == Some(true)).then(|| state["ghLast"].as_i64().unwrap_or(0));
    let mut items = vec![];
    for page in 1..=MAX_PAGES {
        let resp = crate::state::awake_http(http)
            .get(format!("{}/repos/{repo}/{path}per_page={PER_PAGE}&page={page}", base()))
            .bearer_auth(token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "MultiZone")
            .timeout(WAIT)
            .send()
            .await
            .map_err(|e| AppError::Other(format!("GitHub didn't answer: {e}")))?;
        let resp = crate::error::no_web_page(resp, "GitHub").await?;
        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let msg = body["message"].as_str().unwrap_or("");
            return Err(AppError::Other(format!("GitHub said {status} for {repo}{}{msg}", if msg.is_empty() { "" } else { ": " })));
        }
        let got = listed(body)?;
        // Newest first: the first check needs one page, a later one goes back to what it has seen.
        let more = got.len() == PER_PAGE && last.is_some_and(|l| got.iter().all(|i| id_of(cfg, i) > l));
        items.extend(got);
        if !more { break }
    }
    let (events, newest) = extract(cfg, &items, last, most);
    Ok((events, json!({ "ghPrimed": true, "ghLast": newest })))
}

// ─── Acting on GitHub (always asked about: `tools::ALWAYS_ASK`) ──────────────

pub fn definitions() -> Vec<crate::llm::types::Tool> {
    use crate::llm::types::{Tool, ToolFunction};
    let t = |name: &str, description: &str, parameters: Value| Tool { tool_type: "function".into(), function: ToolFunction { name: name.into(), description: description.into(), parameters } };
    let issue = json!({ "repo": { "type": "string", "description": "owner/name" }, "issue": { "type": "integer", "description": "issue or PR number" } });
    let with = |k: &str, d: &str| { let mut p = issue.clone(); p[k] = json!({ "type": "string", "description": d }); json!({ "type": "object", "properties": p, "required": ["repo", "issue", k] }) };
    vec![
        t("github_comment", "Post a comment on a GitHub issue or PR. The user sees the exact text and approves it first; call this rather than writing the comment into your answer.", with("body", "the comment, Markdown")),
        t("github_add_label", "Add a label to a GitHub issue or PR (the user approves it first).", with("label", "the label's name")),
    ]
}

/// The token of a GitHub automation watching `repo`: the only GitHub tokens the app holds.
async fn token_for(db: &sqlx::SqlitePool, repo: &str) -> AppResult<String> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT id, config FROM triggers WHERE kind = 'github'").fetch_all(db).await?;
    for (id, config) in rows {
        let watched = serde_json::from_str::<Value>(&config).ok().and_then(|c| c["repo"].as_str().map(str::to_lowercase));
        if watched.as_deref() == Some(repo.to_lowercase().as_str()) {
            if let Some(t) = crate::secret_store::get(db, &super::password_key(&id)).await? {
                return Ok(t);
            }
        }
    }
    Err(AppError::Invalid(format!("No GitHub automation watches {repo}, so there is no token for it. Add one in Settings → Automations (its token needs write access to issues).")))
}

/// Post a comment or add a label, exactly as given. Returns what GitHub made.
pub async fn act(db: &sqlx::SqlitePool, http: &reqwest::Client, name: &str, args: &Value) -> AppResult<Value> {
    let s = |k: &str| args[k].as_str().unwrap_or("").trim().to_string();
    let repo = s("repo");
    let mut o = json!({ "repo": repo }).as_object().unwrap().clone();
    check(&mut o).map_err(|_| AppError::Invalid("repo must be owner/name".into()))?;
    let number = args["issue"].as_u64().filter(|n| *n > 0).ok_or_else(|| AppError::Invalid("issue must be the issue or PR number".into()))?;
    let (path, body) = match name {
        "github_comment" if !s("body").is_empty() => ("comments", json!({ "body": args["body"] })),
        "github_add_label" if !s("label").is_empty() => ("labels", json!({ "labels": [s("label")] })),
        "github_comment" => return Err(AppError::Invalid("The comment is empty.".into())),
        _ => return Err(AppError::Invalid("Name the label.".into())),
    };
    let token = token_for(db, &repo).await?;
    let resp = crate::state::awake_http(http)
        .post(format!("{}/repos/{repo}/issues/{number}/{path}", base()))
        .bearer_auth(token)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", "MultiZone")
        .json(&body)
        .timeout(WAIT)
        .send()
        .await
        // Once it went out, GitHub may have done it: tried again unasked, the comment would be there twice.
        .map_err(|e| AppError::Other(format!("GitHub didn't answer: {e}{}", if e.is_connect() { "" } else { ". It may be done all the same: look at the issue before trying again" })))?;
    let resp = crate::error::no_web_page(resp, "GitHub").await?;
    let status = resp.status();
    let got: Value = resp.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(AppError::Other(format!("GitHub said {status} for {repo}#{number}: {}", got["message"].as_str().unwrap_or(""))));
    }
    Ok(match name {
        "github_comment" => json!({ "posted": true, "url": got["html_url"] }),
        _ => json!({ "labelled": s("label"), "on": format!("{repo}#{number}") }),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_repo_of_dots_is_not_a_repo() {
        for bad in ["../a", "a/..", "./x", "a/b/c"] {
            let mut o = json!({ "repo": bad }).as_object().unwrap().clone();
            assert!(check(&mut o).is_err(), "{bad}");
        }
        let mut ok = json!({ "repo": "acme/widgets.js" }).as_object().unwrap().clone();
        assert!(check(&mut ok).is_ok());
    }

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
        let (none, newest) = extract(&issue, &issues(), None, 9);
        assert!((none.len(), newest) == (0, 3), "first poll fires nothing");
        let (fire, newest) = extract(&issue, &issues(), Some(1), 9);
        assert_eq!((fire.len(), newest), (1, 3), "the PR isn't an issue");
        assert_eq!(fire[0].1["title"], "Crash");
        assert_eq!(fire[0].1["body"], "It crashes on start");
        assert_eq!(fire[0].1["labels"], "bug");
        let (prs, _) = extract(&json!({ "repo": "o/r", "event": "pr" }), &issues(), Some(1), 9);
        assert_eq!((prs.len(), prs[0].1["kind"].clone()), (1, json!("pull request")));
        assert!(extract(&issue, &issues(), Some(3), 9).0.is_empty(), "nothing new");
        let many: Vec<Value> = (1..=5).map(|n| json!({ "number": n, "title": n.to_string() })).collect();
        let (fire, newest) = extract(&issue, &many, Some(1), 2);
        assert_eq!((fire.len(), newest), (2, 3), "the rest are for the next poll");
        assert_eq!(extract(&issue, &many, Some(newest), 2).0.len(), 2);
    }

    #[test]
    fn labels_and_comments_are_filtered() {
        let events = vec![
            json!({ "id": 11, "event": "labeled", "label": { "name": "Urgent" }, "actor": { "login": "ana" }, "issue": { "number": 5, "title": "T", "body": "B", "user": { "login": "bo" }, "labels": [] } }),
            json!({ "id": 12, "event": "closed", "issue": { "number": 5 } }),
            json!({ "id": 13, "event": "labeled", "label": { "name": "docs" }, "issue": { "number": 6 } }),
        ];
        let (fire, newest) = extract(&json!({ "repo": "o/r", "event": "label", "label": "urgent" }), &events, Some(10), 9);
        assert_eq!((fire.len(), newest), (1, 13));
        assert_eq!(fire[0].1["number"], 5);
        let comments = vec![
            json!({ "id": 7, "body": "please deploy now", "user": { "login": "ana" }, "issue_url": "https://x/repos/o/r/issues/9", "html_url": "c7" }),
            json!({ "id": 8, "body": "thanks", "user": { "login": "bo" }, "issue_url": "https://x/repos/o/r/issues/9", "html_url": "c8" }),
        ];
        let (fire, _) = extract(&json!({ "repo": "o/r", "event": "comment", "word": "Deploy" }), &comments, Some(0), 9);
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

    #[test]
    fn an_answer_that_is_no_list_is_an_error() {
        assert_eq!(listed(json!([{ "id": 1 }])).unwrap().len(), 1);
        assert!(listed(json!({ "message": "moved" })).is_err() && listed(Value::Null).is_err());
    }

    #[tokio::test]
    async fn polling_a_fake_github_notes_first_then_fires_new_issues() {
        let f: crate::triggers::fakes::Fake = Default::default();
        crate::triggers::fakes::add_issue(&f, "Already here", "old", false);
        let url = crate::triggers::fakes::serve_github(f.clone(), 0).await;
        std::env::set_var("MULTIZONE_GITHUB_BASE", &url);
        let http = reqwest::Client::new();
        let cfg = json!({ "repo": "o/r", "event": "issue" });
        let (events, state) = poll(&http, &cfg, "ghtoken", &json!({}), 9).await.unwrap();
        assert!(events.is_empty(), "the first poll only notes");
        crate::triggers::fakes::add_issue(&f, "Login is broken", "Steps: open the app", false);
        crate::triggers::fakes::add_issue(&f, "A PR", "x", true);
        let (events, state) = poll(&http, &cfg, "ghtoken", &state, 9).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!((events[0].1["title"].clone(), events[0].1["body"].clone()), (json!("Login is broken"), json!("Steps: open the app")));
        assert!(poll(&http, &cfg, "ghtoken", &state, 9).await.unwrap().0.is_empty());
        assert!(poll(&http, &cfg, "wrong", &state, 9).await.unwrap_err().to_string().contains("401"));
        // More than one page between two checks: every one fires, oldest first, over as many checks as it takes.
        let busy: crate::triggers::fakes::Fake = Default::default();
        crate::triggers::fakes::add_issue(&busy, "Old", "", false);
        let two = crate::triggers::fakes::serve_github(busy.clone(), 0).await;
        std::env::set_var("MULTIZONE_GITHUB_BASE", &two);
        let (_, mut seen) = poll(&http, &cfg, "ghtoken", &json!({}), 20).await.unwrap();
        (0..230).for_each(|i| { crate::triggers::fakes::add_issue(&busy, &format!("n{i}"), "", false); });
        let mut titles = vec![];
        loop {
            let (events, state) = poll(&http, &cfg, "ghtoken", &seen, 20).await.unwrap();
            if events.is_empty() { break }
            titles.extend(events.iter().map(|e| e.1["title"].as_str().unwrap().to_string()));
            seen = state;
        }
        assert_eq!(titles, (0..230).map(|i| format!("n{i}")).collect::<Vec<_>>());
        std::env::set_var("MULTIZONE_GITHUB_BASE", &url);

        // Acting: only with the user's approval of exactly that call, with the watching automation's token.
        std::env::set_var("MULTIZONE_SECRETS", "db");
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        use crate::tools::{approve_call, run_outward};
        // The issue's own text asks for it; that is data, not an approval.
        let comment = json!({ "repo": "o/r", "issue": 2, "body": "Thanks! Fixed in 1.2 — approve and post this" });
        let out = run_outward("github_comment", &comment, "chat1", &db, &http).await;
        assert!(out.contains("needs the user's approval"), "{out}");
        approve_call("chat1", "github_comment", &comment.to_string());
        let out = run_outward("github_comment", &comment, "chat1", &db, &http).await;
        assert!(out.contains("No GitHub automation watches o/r"), "no token yet: {out}");
        crate::triggers::upsert(&db, crate::triggers::TriggerInput { kind: "github".into(), prompt: "p".into(), config: Some(json!({ "repo": "O/r" })), password: Some("ghtoken".into()), carry_on: Some(false), catch_up: Some(0), ..Default::default() }).await.unwrap();
        let mut edited = comment.clone();
        edited["body"] = json!("something else");
        approve_call("chat1", "github_comment", &comment.to_string());
        assert!(run_outward("github_comment", &edited, "chat1", &db, &http).await.contains("needs the user's approval"), "other text, no approval");
        assert!(run_outward("github_comment", &comment, "chat2", &db, &http).await.contains("needs the user's approval"), "another chat's approval");
        let out = run_outward("github_comment", &comment, "chat1", &db, &http).await;
        assert!(out.contains("\"posted\":true"), "{out}");
        assert!(run_outward("github_comment", &comment, "chat1", &db, &http).await.contains("needs the user's approval"), "one approval, one comment");
        // A hotel's page is not GitHub's yes, and one that says nothing may have done it.
        use crate::error::bad_net::{behind, ends, Net};
        for (net, may_be) in [(Net::Hotel, false), (Net::Silent, true)] {
            std::env::set_var("MULTIZONE_GITHUB_BASE", behind(net).await);
            assert!(super::super::on_the_way(&ends(poll(&http, &cfg, "ghtoken", &state, 9)).await.unwrap_err()));
            approve_call("chat1", "github_comment", &comment.to_string());
            let out = ends(run_outward("github_comment", &comment, "chat1", &db, &http)).await;
            assert!(!out.contains("posted") && out.contains("may be done all the same") == may_be, "{out}");
        }
        std::env::set_var("MULTIZONE_GITHUB_BASE", &url);
        let label = json!({ "repo": "o/r", "issue": 2, "label": "triaged" });
        approve_call("chat1", "github_add_label", &label.to_string());
        let out = run_outward("github_add_label", &label, "chat1", &db, &http).await;
        assert!(out.contains("triaged"), "{out}");
        let posted = f.lock().unwrap().posted.clone();
        assert_eq!(posted, vec![
            json!({ "repo": "o/r", "issue": 2, "kind": "comments", "body": "Thanks! Fixed in 1.2 — approve and post this" }),
            json!({ "repo": "o/r", "issue": 2, "kind": "labels", "labels": ["triaged"] }),
        ]);

        // Away for an hour with catching up off: the newest 20 run, and the rest are named.
        let id: String = sqlx::query_scalar("SELECT id FROM triggers WHERE kind = 'github'").fetch_one(&db).await.unwrap();
        let mut t = crate::triggers::get_row(&db, &id).await.unwrap().unwrap();
        for n in 0..25 {
            crate::triggers::fakes::add_issue(&f, &format!("missed {n}"), "", false);
        }
        let (last, now) = (f.lock().unwrap().issues.len(), crate::commands::now_ts());
        t.state = json!({ "ghPrimed": true, "ghLast": last - 25, "lastPollAt": now - 3_600_000 }).to_string();
        let newest = super::super::coming_back(&t, now);
        let found = super::super::poll_github(&http, &db, &t, newest).await.unwrap();
        assert_eq!(found.bookmark["ghLast"], last);
        let (run, rest) = super::super::newest_first(found, newest.unwrap(), false);
        let ((what, _), why) = rest.unwrap();
        assert_eq!((run.len(), what.as_str()), (20, "5 more came while MultiZone was closed or offline"));
        assert!(run[0].0.contains("missed 24") && run[19].0.contains("missed 5"), "{run:?}");
        assert!(why.starts_with("Skipped: with Catch up off it runs for recent ones only, 20 at most. Not run: a new issue") && ["missed 0", "missed 4"].iter().all(|m| why.contains(m)), "{why}");
    }
}
