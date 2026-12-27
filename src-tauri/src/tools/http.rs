//! `http_request` — a general HTTP call, so a zone can talk to an API (0.9.3).
//!
//! Distinct from `smart_fetch`, which is the read-a-web-page path (it strips
//! chrome and returns prose). This one returns the raw response — status,
//! headers, body — so a model can `GET` a JSON endpoint, `POST` to a webhook,
//! or drive a local service.
//!
//! Classed **dangerous** (level 2): it can send data off the machine and can
//! mutate remote state, so every call goes through the approval gate and the
//! user sees the URL, method, and body before it runs. That approval prompt is
//! the security boundary here — there is deliberately no allowlist, because a
//! local-first app's most common use of this tool is calling a service on
//! localhost, which any sensible blocklist would forbid.

use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use std::time::Duration;

/// Response bodies are truncated at this size — a model can't use more, and a
/// large binary payload would blow the context window.
const MAX_BODY_BYTES: usize = 100_000;
/// Read past the cut: the longest a saved secret can be, 8 KB, at up to six bytes for one when it is encoded.
const SPARE: usize = 6 * 8192;
const TIMEOUT_SECS: u64 = 30;

pub fn definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "http_request".into(),
            description:
                "Call this to hit an API — fetch JSON from an endpoint, POST to a service, drive a \
                 local server. Returns raw status, headers, and body (large ones truncated). To \
                 *read a web page* as prose, use `smart_fetch` instead. The user approves every \
                 request before it is sent."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "Full URL including http:// or https://." },
                    "method": {
                        "type": "string",
                        "enum": ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"],
                        "default": "GET"
                    },
                    "headers": {
                        "type": "object",
                        "description": "Flat object, e.g. {\"Authorization\": \"Bearer …\"}.",
                        "additionalProperties": { "type": "string" }
                    },
                    "body": { "type": "string", "description": "Raw body; set Content-Type yourself." },
                    "json": { "type": "object", "description": "Send as a JSON body, Content-Type set for you." }
                },
                "required": ["url"]
            }),
        },
    }
}

pub async fn run(args: &Value, http: &reqwest::Client) -> AppResult<String> {
    let url = args.get("url").and_then(|v| v.as_str()).unwrap_or("").trim();
    if url.is_empty() {
        return Ok(json!({ "error": "http_request needs a 'url'" }).to_string());
    }
    if !super::web_util::is_http_link(url) {
        return Ok(json!({
            "error": "url must start with http:// or https://"
        })
        .to_string());
    }

    let method_raw = args
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or("GET")
        .trim()
        .to_ascii_uppercase();
    let method = match reqwest::Method::from_bytes(method_raw.as_bytes()) {
        Ok(m) => m,
        Err(_) => return Ok(json!({ "error": format!("unsupported method: {method_raw}") }).to_string()),
    };

    let mut req = http.request(method, url).timeout(Duration::from_secs(TIMEOUT_SECS));

    if let Some(headers) = args.get("headers").and_then(|v| v.as_object()) {
        for (k, v) in headers {
            if let Some(val) = v.as_str() {
                req = req.header(k.as_str(), val);
            }
        }
    }

    // `json` is the convenience form; an explicit `body` wins if both are given.
    if let Some(body) = args.get("body").and_then(|v| v.as_str()) {
        req = req.body(body.to_string());
    } else if let Some(payload) = args.get("json") {
        if !payload.is_null() {
            req = req.json(payload);
        }
    }

    let mut resp = match req.send().await {
        Ok(r) => r,
        Err(e) => return Ok(json!({ "error": format!("request failed: {e}") }).to_string()),
    };

    let status = resp.status();
    let headers: serde_json::Map<String, Value> = resp
        .headers()
        .iter()
        .filter_map(|(k, v)| {
            v.to_str()
                .ok()
                .map(|s| (k.as_str().to_string(), Value::String(s.to_string())))
        })
        .collect();

    let (bytes, more) = match super::web_util::read_up_to(&mut resp, MAX_BODY_BYTES + SPARE).await {
        Ok(r) => r,
        Err(e) => return Ok(json!({ "error": format!("failed to read response body: {e}") }).to_string()),
    };
    // Saved secrets are hidden before the cut, so one split by it can't show half of itself, nor one
    // split where the reading stopped (hiding others can bring that end before the cut).
    let text = String::from_utf8_lossy(&bytes);
    let mut body = if more { crate::secrets::redact_active_cut(&text) } else { crate::secrets::redact_active(&text) };
    let truncated = more || body.len() > MAX_BODY_BYTES;
    if body.len() > MAX_BODY_BYTES {
        let mut cut = MAX_BODY_BYTES;
        while !body.is_char_boundary(cut) {
            cut -= 1;
        }
        body.truncate(cut);
    }

    // Hand back parsed JSON when that's what it is — saves the model a parsing
    // step and keeps the result legible in the transcript.
    let parsed: Option<Value> = serde_json::from_str(&body).ok();

    Ok(json!({
        "ok": status.is_success(),
        "status": status.as_u16(),
        "status_text": status.canonical_reason().unwrap_or(""),
        "headers": headers,
        "body": if parsed.is_some() { Value::Null } else { Value::String(body) },
        "json": parsed,
        "truncated": truncated,
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A server that sends `start`, then `x` without end.
    async fn endless(start: String) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let _ = s.read(&mut [0; 4096]).await;
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{start}").as_bytes()).await;
            while s.write_all(&[b'x'; 65_536]).await.is_ok() {}
        });
        format!("http://{at}/")
    }

    #[tokio::test]
    async fn an_answer_without_end_is_read_only_as_far_as_it_is_used() {
        let got = tokio::time::timeout(Duration::from_secs(10), run(&json!({ "url": endless(String::new()).await }), &reqwest::Client::new())).await;
        let v: Value = serde_json::from_str(&got.expect("stops by itself").unwrap()).unwrap();
        assert_eq!((v["body"].as_str().unwrap().len(), &v["truncated"]), (MAX_BODY_BYTES, &json!(true)));
    }

    #[tokio::test]
    async fn a_secret_split_where_the_text_or_the_reading_stops_never_shows_half() {
        let set = std::sync::Arc::new(crate::secrets::Loaded::from_values(vec![("DEMO".into(), "hunter2-".repeat(125))]));
        // Across the cut; and hidden so often that the end of what was read would come before the cut.
        for start in [format!("{}{}", "a".repeat(MAX_BODY_BYTES - 500), "hunter2-".repeat(125)), "hunter2-".repeat(125 * 300)] {
            let out = crate::secrets::scope(set.clone(), run(&json!({ "url": endless(start).await }), &reqwest::Client::new())).await.unwrap();
            let body = serde_json::from_str::<Value>(&out).unwrap()["body"].as_str().unwrap().to_string();
            assert!(body.len() > 1000 && !body.contains("hunt"), "{} bytes", body.len());
        }
    }
}
