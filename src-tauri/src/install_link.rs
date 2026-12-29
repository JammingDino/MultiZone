//! `multizone://install?url=https://…/name.mzpack.json` (docs/PACKS.md): the OS hands the link to the app, which fetches
//! the pack and shows the usual install preview. A link never installs anything: the preview's Install button does.
use crate::error::{AppError, AppResult};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

const MAX_URL: usize = 2000;
const MAX_PACK: usize = 8 << 20;

/// The https address an install link names; none for any other link or scheme.
pub fn parse(link: &str) -> Option<String> {
    let u = url::Url::parse(link.trim().trim_matches('"')).ok()?;
    if u.scheme() != "multizone" || u.host_str() != Some("install") {
        return None;
    }
    let target = u.query_pairs().find(|(k, _)| k == "url")?.1.to_string();
    let t = url::Url::parse(&target).ok()?;
    // Debug builds (the test instances) also take http on this computer, so a test can serve a pack without a certificate.
    let local_test = cfg!(debug_assertions) && t.scheme() == "http" && matches!(t.host_str(), Some("127.0.0.1" | "localhost"));
    (target.len() <= MAX_URL && (t.scheme() == "https" || local_test) && t.host_str().is_some() && t.username().is_empty() && t.password().is_none()).then_some(target)
}

/// The first install link among a launch's arguments (Windows and Linux hand a link over as one).
pub fn from_args(args: &[String]) -> Option<String> {
    args.iter().find(|a| parse(a).is_some()).cloned()
}

/// Fetch the pack the link names and tell the window to show its preview. Returns `{url, preview, pack}`.
pub async fn open(app: &AppHandle, link: &str) -> AppResult<Value> {
    let url = parse(link).ok_or_else(|| AppError::Invalid("an install link is multizone://install?url=https://…".into()))?;
    let pack = crate::commands::packs::parse(pack_at(&url).await?)?;
    let db = &app.state::<crate::state::AppState>().db;
    let preview = crate::commands::packs::preview_against(&pack, &crate::commands::packs::taken(db).await?);
    // The window shows the preview and waits for Install; nothing is installed here.
    let _ = app.emit("pack-link", json!({ "url": url, "pack": &pack }));
    Ok(json!({ "url": url, "preview": preview, "pack": pack }))
}

/// The JSON at an address `parse` let through. Nobody typed it, so it has to be on the internet, wherever it leads.
async fn pack_at(url: &str) -> AppResult<Value> {
    let from = url::Url::parse(url).map_err(|e| AppError::Invalid(e.to_string()))?;
    // `parse` takes http only for a test's own server.
    let test = from.scheme() == "http";
    if !test && from.host_str().is_none_or(crate::tools::web_util::is_local_or_private_host) {
        return Err(AppError::Invalid("That link leads to an address on this computer or its network, which an install link can't open. Import the pack as a file instead.".into()));
    }
    let mut res = client(&from, test)?.get(from).send().await.map_err(|e| {
        let mut why: &dyn std::error::Error = &e;
        while let Some(under) = why.source() {
            why = under;
        }
        AppError::Other(format!("Couldn't fetch the pack: {why}"))
    })?;
    if res.status().is_redirection() {
        return Err(AppError::Other(LEADS_ON.into()));
    }
    if !res.status().is_success() {
        return Err(AppError::Other(format!("The pack's address answered {}.", res.status())));
    }
    let (bytes, more) = crate::tools::web_util::read_up_to(&mut res, MAX_PACK).await.map_err(|e| AppError::Other(format!("Couldn't read the pack: {e}")))?;
    if more {
        return Err(AppError::Invalid(format!("That pack is over {} MB, the most a link can bring in. Download the file and import it instead.", MAX_PACK >> 20)));
    }
    serde_json::from_slice(&bytes).map_err(|_| AppError::Invalid("That address is not a pack.".into()))
}

/// Finds addresses as the system does, but keeps to the internet for every name except the one the person typed, if one did.
struct Outside(Option<String>);

impl reqwest::dns::Resolve for Outside {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let typed = self.0.as_ref().is_some_and(|t| name.as_str().eq_ignore_ascii_case(t));
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let found: Vec<_> = found.filter(|a| typed || !crate::llm::context_window::is_private_ip(a.ip())).collect();
            if found.is_empty() {
                return Err(format!("{} is not on the internet", name.as_str()).into());
            }
            Ok(Box::new(found.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

const LEADS_ON: &str = "that link leads on to an address that isn't followed: this network's, one without https, or one too many";

/// Reads `from` and what it leads to: no redirect to this computer or its network, nor from https to http. `typed`: a
/// person gave this address, so its own host may be there.
fn client(from: &url::Url, typed: bool) -> AppResult<reqwest::Client> {
    let host = from.host_str().filter(|_| typed).map(String::from);
    let from = from.clone();
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .dns_resolver(std::sync::Arc::new(Outside(host)))
        .redirect(reqwest::redirect::Policy::custom(move |a| {
            let to = a.url();
            let same = to.host_str() == from.host_str() && to.port_or_known_default() == from.port_or_known_default();
            let outside = to.host_str().is_some_and(|h| !crate::tools::web_util::is_local_or_private_host(h));
            let safe = to.scheme() == "https" || from.scheme() == "http";
            if safe && (same || outside) && a.previous().len() <= 5 { a.follow() } else { a.stop() }
        }))
        .user_agent("MultiZone-install-link")
        .build()
        .map_err(|e| AppError::Other(e.to_string()))
}

/// The text at a web address someone pasted (a zone's, in the library). It may be one on their own network, as they
/// typed it; a redirect may not lead to this computer or its network otherwise, nor from https to http.
pub async fn text_at(link: &str) -> AppResult<String> {
    let bad = || AppError::Invalid("a zone's link is a web address: https://…/zone.json".into());
    let typed = url::Url::parse(link.trim()).map_err(|_| bad())?;
    if link.len() > MAX_URL || typed.host_str().is_none() || !matches!(typed.scheme(), "http" | "https") || !typed.username().is_empty() || typed.password().is_some() {
        return Err(bad());
    }
    let mut res = client(&typed, true)?.get(typed).send().await.map_err(|e| AppError::Other(format!("that link can't be reached: {e}")))?;
    if res.status().is_redirection() {
        return Err(AppError::Other(LEADS_ON.into()));
    }
    if !res.status().is_success() {
        return Err(AppError::Other(format!("that link answered {}", res.status())));
    }
    let (bytes, more) = crate::tools::web_util::read_up_to(&mut res, MAX_PACK).await.map_err(|e| AppError::Other(format!("that link stopped halfway: {e}")))?;
    if more {
        return Err(AppError::Invalid(format!("that file is over {} MB, the most a link can bring in", MAX_PACK >> 20)));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// A link from the OS: open the preview, tell the user if it can't.
pub fn handle(app: &AppHandle, link: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = open(&app, &link).await {
            tracing::info!("install link {link}: {e}");
            let _ = app.emit("pack-link-error", json!({ "error": e.to_string() }));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_https_pack_address_in_an_install_link_is_accepted() {
        let ok = "multizone://install?url=https%3A%2F%2Fexample.com%2Fa%2Fb.mzpack.json";
        assert_eq!(parse(ok).as_deref(), Some("https://example.com/a/b.mzpack.json"));
        assert_eq!(parse("multizone://install?url=https://example.com/p.json").as_deref(), Some("https://example.com/p.json"));
        for bad in [
            "multizone://install?url=http://example.com/p.json",
            "multizone://install?url=http://192.168.1.5/p.json",
            "multizone://install?url=file:///etc/passwd",
            "multizone://install?url=https://u:p@example.com/p.json",
            "multizone://install",
            "multizone://pair?url=https://example.com/p.json",
            "https://example.com/?url=https://example.com/p.json",
            "multizone://install?url=javascript:alert(1)",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(from_args(&["multizone".into(), "--x".into(), ok.into()]).as_deref(), Some(ok));
    }

    /// Answers one canned response per connection, and says how many asked.
    async fn serve(answer: String) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (port, asked) = (l.local_addr().unwrap().port(), std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)));
        let n = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = s.read(&mut [0u8; 2048]).await;
                let _ = s.write_all(answer.as_bytes()).await;
            }
        });
        (port, asked)
    }

    #[tokio::test]
    async fn a_pasted_link_is_read_where_it_was_typed_and_leads_nowhere_else_on_this_network() {
        let ok = |body: &str| format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        let (zone, asked) = serve(ok(r#"{"name":"Z"}"#)).await;
        assert_eq!(text_at(&format!("http://127.0.0.1:{zone}/zone.json")).await.unwrap(), r#"{"name":"Z"}"#);
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
        // The same computer under another port or name is not what was typed.
        for to in [format!("http://127.0.0.1:{zone}/"), format!("http://localhost:{zone}/"), format!("http://[::1]:{zone}/")] {
            let (away, _) = serve(format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")).await;
            assert!(text_at(&format!("http://127.0.0.1:{away}/zone.json")).await.unwrap_err().to_string().contains("leads on"), "{to}");
        }
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1, "nothing followed it");
        for bad in ["file:///etc/hosts", "zone.json", "http://u:p@127.0.0.1/z.json", "ftp://example.com/z.json"] {
            assert!(text_at(bad).await.unwrap_err().to_string().contains("web address"), "{bad}");
        }
    }

    #[tokio::test]
    async fn only_the_name_typed_may_be_on_this_network() {
        use reqwest::dns::Resolve;
        let ask = |typed: Option<&str>| Outside(typed.map(String::from)).resolve("localhost".parse().unwrap());
        assert!(ask(Some("localhost")).await.is_ok());
        assert!(ask(Some("example.com")).await.is_err());
        assert!(ask(None).await.is_err(), "nobody typed it");
    }

    #[tokio::test]
    async fn an_install_link_reads_a_pack_and_only_from_the_internet() {
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\n{\"a\":1}";
        let (pack, asked) = serve(ok.into()).await;
        let asked = || asked.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(pack_at(&format!("http://127.0.0.1:{pack}/p.json")).await.unwrap(), json!({ "a": 1 }), "a test's own server");
        for host in ["127.0.0.1", "localhost", "[::1]", "2130706433", "[::ffff:127.0.0.1]"] {
            let to = parse(&format!("multizone://install?url=https://{host}:{pack}/p.json")).unwrap();
            assert!(pack_at(&to).await.unwrap_err().to_string().contains("as a file instead"), "{to}");
            let (away, _) = serve(format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")).await;
            assert!(pack_at(&format!("http://127.0.0.1:{away}/p.json")).await.unwrap_err().to_string().contains("leads on"), "{to}");
        }
        assert_eq!(asked(), 1, "none of them was asked");
    }
}
