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
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::custom(|a| if a.url().scheme() == "https" && a.previous().len() < 5 { a.follow() } else { a.stop() }))
        .user_agent("MultiZone-install-link")
        .build()
        .map_err(|e| AppError::Other(e.to_string()))?;
    let mut res = client.get(&url).send().await.map_err(|e| AppError::Other(format!("Couldn't fetch the pack: {e}")))?;
    if !res.status().is_success() {
        return Err(AppError::Other(format!("The pack's address answered {}.", res.status())));
    }
    let (bytes, more) = crate::tools::web_util::read_up_to(&mut res, MAX_PACK).await.map_err(|e| AppError::Other(format!("Couldn't read the pack: {e}")))?;
    if more {
        return Err(AppError::Invalid(format!("That pack is over {} MB, the most a link can bring in. Download the file and import it instead.", MAX_PACK >> 20)));
    }
    let pack: Value = serde_json::from_slice(&bytes).map_err(|_| AppError::Invalid("That address is not a pack.".into()))?;
    let pack = crate::commands::packs::parse(pack)?;
    let db = &app.state::<crate::state::AppState>().db;
    let preview = crate::commands::packs::preview_against(&pack, &crate::commands::packs::taken(db).await?);
    // The window shows the preview and waits for Install; nothing is installed here.
    let _ = app.emit("pack-link", json!({ "url": url, "pack": &pack }));
    Ok(json!({ "url": url, "preview": preview, "pack": pack }))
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
}
