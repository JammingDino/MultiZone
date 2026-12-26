//! The web app over Tailscale HTTPS (phase 1, docs/designs/web-app.md).
//!
//! `tailscale serve`, tailnet only and never Funnel, gives the network API a
//! real `https://<name>.ts.net` address, so a browser on another of the user's
//! own devices is a secure context: the microphone, the clipboard and "install
//! as an app" work there. What it points at is the API as it already is, so a
//! browser still pairs exactly as it does over the network.
//!
//! Opt-in (`apiTailnetHttps`, off by default), applied whenever `app_settings`
//! is written and whenever the API server restarts ([`sync`]). The app removes
//! only the serve config it added: it takes port 443 only when nothing is
//! served there, records where it pointed it (in memory and in a marker file),
//! and turns 443 off only while it still points there. It goes off when the
//! setting does, when the API stops, on quitting ([`off_on_exit`]) and at the
//! next start after a crash ([`clean_up_after_crash`]).

use crate::remote::funnel::{cli_path, parse_status, run};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// The HTTPS port, so the address has no port in it. Funnel's public link uses
/// 8443 ([`crate::remote::funnel::FUNNEL_PORT`]), so the two never share one.
pub const SERVE_PORT: u16 = 443;
const MARKER: &str = "tailnet-serve-on";

pub const NOT_INSTALLED: &str =
    "Tailscale isn't installed on this computer. Install it from tailscale.com, sign in, and try again.";
pub const API_OFF: &str = "Waiting for the API server: it switches on with this, or turn it on in Settings → API.";
pub const PORT_TAKEN: &str = "Tailscale already serves something else on port 443 of this computer, so MultiZone left it alone. Remove that (tailscale serve status shows it) and switch this on again.";
pub const NO_HTTPS: &str = "Your tailnet doesn't have HTTPS certificates turned on. Turn them on in the Tailscale admin console (DNS, HTTPS Certificates) and try again.";
pub const FUNNELED: &str = "Tailscale Funnel is on for port 443, which would put MultiZone on the public internet, so it was switched off again. Turn Funnel off for port 443 and try again.";

/// `tailscale serve --bg --https=443 <target>`: the tailnet only. Never `funnel`.
pub fn serve_args(target: &str) -> [String; 4] {
    ["serve".into(), "--bg".into(), format!("--https={SERVE_PORT}"), target.into()]
}

/// `tailscale serve --https=443 off`: port 443's serve config, nothing else.
pub fn unserve_args() -> [String; 3] {
    ["serve".into(), format!("--https={SERVE_PORT}"), "off".into()]
}

const SERVE_STATUS: [&str; 3] = ["serve", "status", "--json"];

#[derive(Default)]
struct Serve {
    /// The target the last [`sync`] asked for (None: off).
    want: Option<String>,
    /// While on: this computer's Tailscale name, and the target 443 points at.
    host: Option<String>,
    target: Option<String>,
    error: Option<String>,
}

static STATE: LazyLock<Mutex<Serve>> = LazyLock::new(Default::default);
/// One [`sync`] at a time.
static SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static MARKER_PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

fn state<T>(f: impl FnOnce(&mut Serve) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(|p| p.into_inner()))
}

/// The `https://<name>.ts.net` address while it is on, and why it isn't when it failed.
pub fn status() -> (Option<String>, Option<String>) {
    state(|s| (s.host.as_ref().map(|h| format!("https://{h}")), s.error.clone()))
}

/// Whether a request's Host header is this computer's Tailscale name while serving.
pub fn is_host(host: Option<&str>) -> bool {
    match (host, state(|s| s.host.clone())) {
        (Some(h), Some(name)) => same_host(h, &name),
        _ => false,
    }
}

/// `name`, `name.` or `name:443`, in any case. No other port: serve answers on 443 only.
fn same_host(host: &str, name: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let h = h.strip_suffix(":443").unwrap_or(&h);
    let h = h.strip_suffix('.').unwrap_or(h);
    !name.is_empty() && h == name.trim_end_matches('.').to_ascii_lowercase()
}

/// Who is calling, for the pairing card and the device list: through `tailscale
/// serve` every request comes from this computer, and the tailnet device is the
/// first `X-Forwarded-For`. Read only on the tailnet name from a loopback peer, or from the
/// address the API listens on (what serve points at then, and so where its requests come
/// from), which only tailscaled (or this computer itself) can be.
pub fn caller(peer: Option<std::net::IpAddr>, headers: &axum::http::HeaderMap) -> Option<String> {
    let host = headers.get(axum::http::header::HOST).and_then(|h| h.to_str().ok());
    caller_on(peer, headers, is_host(host), state(|s| s.target.as_deref().and_then(target_ip)))
}

/// The address in a serve target, `http://192.168.1.3:8765`.
fn target_ip(target: &str) -> Option<std::net::IpAddr> {
    target.strip_prefix("http://")?.parse::<std::net::SocketAddr>().ok().map(|a| a.ip())
}

fn caller_on(peer: Option<std::net::IpAddr>, headers: &axum::http::HeaderMap, tailnet: bool, api: Option<std::net::IpAddr>) -> Option<String> {
    let forwarded = || headers.get("x-forwarded-for")?.to_str().ok()?.split(',').next()?.trim().parse::<std::net::IpAddr>().ok();
    match peer {
        Some(p) if tailnet && (p.is_loopback() || Some(p) == api) => Some(forwarded().unwrap_or(p).to_string()),
        p => p.map(|p| p.to_string()),
    }
}

// ─── What `tailscale serve status --json` says about 443 ─────────────────────

#[derive(Debug, PartialEq)]
enum Port {
    Free,
    /// One handler, `/`, proxying to this target.
    Proxy(String),
    /// Anything else: someone else's.
    Other,
}

/// Port 443's use, and whether Funnel is allowed on it.
fn port_use(json: &str) -> Result<(Port, bool), String> {
    if json.trim().is_empty() {
        return Ok((Port::Free, false));
    }
    let v: Value = serde_json::from_str(json.trim()).map_err(|_| explain(json))?;
    let suffix = format!(":{SERVE_PORT}");
    let funnel = v.get("AllowFunnel").and_then(Value::as_object).is_some_and(|m| m.iter().any(|(k, on)| k.ends_with(&suffix) && on.as_bool() == Some(true)));
    let tcp = v.pointer(&format!("/TCP/{SERVE_PORT}"));
    let web: Vec<&Value> = v.get("Web").and_then(Value::as_object).map(|m| m.iter().filter(|(k, _)| k.ends_with(&suffix)).map(|(_, w)| w).collect()).unwrap_or_default();
    if tcp.is_none() && web.is_empty() {
        return Ok((Port::Free, funnel));
    }
    if tcp.is_some_and(|t| t.get("TCPForward").is_some()) || web.len() != 1 {
        return Ok((Port::Other, funnel));
    }
    let handlers = web[0].get("Handlers").and_then(Value::as_object);
    let proxy = match handlers {
        Some(h) if h.len() == 1 => h.get("/").and_then(|x| x.get("Proxy")).and_then(Value::as_str),
        _ => None,
    };
    Ok((proxy.map_or(Port::Other, |p| Port::Proxy(p.trim_end_matches('/').to_string())), funnel))
}

/// What the CLI's complaint means for the user.
fn explain(out: &str) -> String {
    // A link to the admin console is the most useful answer there is.
    if let Some(link) = out.split_whitespace().find(|w| w.starts_with("https://login.tailscale.com/")) {
        return format!("Tailscale needs you to allow serving on your tailnet first: open {link}, then switch this on again.");
    }
    let lower = out.to_lowercase();
    if lower.contains("https") && (lower.contains("not enabled") || lower.contains("disabled")) {
        return NO_HTTPS.into();
    }
    let e = crate::remote::funnel::explain(out);
    match e.strip_prefix("Tailscale refused the public link: ") {
        Some(why) => format!("Tailscale refused the web address: {why}"),
        None => e,
    }
}

// ─── On and off ─────────────────────────────────────────────────────────────

/// Match the setting and the API server: on (pointing 443 at the API's
/// address) while `apiTailnetHttps` is on and the API is listening, else off.
/// Does nothing when that hasn't changed since the last call, so a failure
/// isn't retried on every unrelated settings write.
pub async fn sync(db: &sqlx::SqlitePool) {
    let _one = SYNC.lock().await;
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_optional(db).await.ok().flatten();
    let on = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| v.get("apiTailnetHttps").and_then(Value::as_bool)).unwrap_or(false);
    let bind = crate::commands::api::read_bind_state(db).await;
    let want = match bind {
        Some(b) if on && b.ok => Some(format!("http://{}:{}", b.address, b.port)),
        _ => None,
    };
    let waiting = on && want.is_none();
    if state(|s| s.want == want) {
        state(|s| s.error = if waiting { Some(API_OFF.into()) } else { s.error.take().filter(|_| on) });
        return;
    }
    state(|s| s.want = want.clone());
    if let Some(old) = ours() {
        // Restarting on a new address replaces the handler in place; off needs a check first.
        if want.is_none() {
            let _ = tokio::task::spawn_blocking(move || off_blocking(&old)).await;
        }
    }
    let Some(target) = want else {
        state(|s| {
            s.host = None;
            s.target = None;
            s.error = waiting.then(|| API_OFF.into());
        });
        return;
    };
    match start(&target).await {
        Ok(host) => {
            tracing::info!("web app on the tailnet at https://{host}");
            state(|s| {
                s.host = Some(host);
                s.target = Some(target);
                s.error = None;
            });
        }
        Err(e) => {
            tracing::warn!("web app on the tailnet: {e}");
            state(|s| {
                s.host = None;
                s.error = Some(e);
            });
        }
    }
}

/// The target the app pointed 443 at, if it did: this run's, else a crashed run's marker.
fn ours() -> Option<String> {
    state(|s| s.target.clone()).or_else(|| MARKER_PATH.get().and_then(|m| std::fs::read_to_string(m).ok()).filter(|t| !t.is_empty()))
}

async fn start(target: &str) -> Result<String, String> {
    let cli = cli_path().ok_or_else(|| NOT_INSTALLED.to_string())?;
    let name = parse_status(&run(&cli, &["status", "--json"]).await.map_err(|e| explain(&e))?)?;
    let (before, _) = port_use(&run(&cli, &SERVE_STATUS).await.map_err(|e| explain(&e))?)?;
    let prev = ours();
    match before {
        Port::Free => {}
        Port::Proxy(p) if prev.as_deref() == Some(p.as_str()) => {}
        _ => return Err(PORT_TAKEN.into()),
    }
    // Written before serving, so a crash in between still gets cleaned up.
    if let Some(m) = MARKER_PATH.get() {
        let _ = std::fs::write(m, target);
    }
    state(|s| s.target = Some(target.to_string()));
    if let Err(e) = run(&cli, &serve_args(target)).await {
        return undo(target, prev, explain(&e)).await;
    }
    // Check what Tailscale now holds: ours on 443, and not public.
    match run(&cli, &SERVE_STATUS).await.map_err(|e| explain(&e)).and_then(|o| port_use(&o)) {
        Ok((Port::Proxy(p), false)) if p == target => Ok(name),
        Ok((_, true)) => undo(target, prev, FUNNELED.into()).await,
        Ok(_) => undo(target, prev, PORT_TAKEN.into()).await,
        Err(e) => undo(target, prev, e).await,
    }
}

/// A failed or half-applied start: take back what was ours (this target, or
/// the one a restart was moving away from), and say why.
async fn undo(target: &str, prev: Option<String>, why: String) -> Result<String, String> {
    let t = target.to_string();
    let _ = tokio::task::spawn_blocking(move || {
        off_blocking(&t);
        if let Some(p) = prev.filter(|p| *p != t) {
            off_blocking(&p);
        }
    })
    .await;
    state(|s| s.target = None);
    Err(why)
}

/// Port 443 off, but only while it still points at `target`, and the marker
/// with it once that is known. Blocking, for quitting and for a crash's clean-up.
fn off_blocking(target: &str) {
    let Some(cli) = cli_path() else { return };
    let Ok(out) = run_blocking(&cli, &SERVE_STATUS) else {
        // Tailscale isn't answering: keep the marker so the next start tries again.
        return;
    };
    match port_use(&out) {
        Ok((Port::Proxy(p), _)) if p == target => {
            if let Err(e) = run_blocking(&cli, &unserve_args()) {
                tracing::warn!("couldn't turn the tailnet web address off: {}", explain(&e));
                return;
            }
        }
        _ => tracing::info!("port 443 no longer points at MultiZone; left as it is"),
    }
    if let Some(m) = MARKER_PATH.get() {
        let _ = std::fs::remove_file(m);
    }
    state(|s| s.target = None);
}

/// Run the CLI and wait up to 5 seconds. shortcut: stdout is read after the
/// exit, so an answer over a pipe's buffer (64 KB) would stall until the
/// timeout; serve status is a few hundred bytes.
pub(super) fn run_blocking<S: AsRef<std::ffi::OsStr>>(cli: &Path, args: &[S]) -> Result<String, String> {
    use std::io::Read;
    let mut child = crate::util::program::no_window(&mut std::process::Command::new(cli))
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    for _ in 0..50 {
        if let Some(done) = child.try_wait().map_err(|e| e.to_string())? {
            let mut out = String::new();
            if let Some(mut p) = child.stdout.take() {
                let _ = p.read_to_string(&mut out);
            }
            if done.success() {
                return Ok(out); // without its warnings, as `funnel::run`
            }
            if let Some(mut p) = child.stderr.take() {
                let _ = p.read_to_string(&mut out);
            }
            return Err(out);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = child.kill();
    Err("Tailscale didn't answer in 5 seconds".into())
}

/// On quitting: 443 off if the app pointed it at itself.
pub fn off_on_exit() {
    if let Some(t) = ours() {
        off_blocking(&t);
    }
}

/// At start: a serve config the app left when it died goes, before anything
/// can turn it on again. Off the start's own path: Tailscale can take seconds
/// to answer, above all just after the computer has started.
pub fn clean_up_after_crash(app_data_dir: &Path) {
    let m = app_data_dir.join(MARKER);
    let _ = MARKER_PATH.set(m);
    if let Some(t) = ours() {
        before_any_sync(move || off_blocking(&t));
    }
}

/// Run `work` on its own thread; a [`sync`] called meanwhile waits for it.
fn before_any_sync(work: impl FnOnce() + Send + 'static) {
    let one = SYNC.try_lock();
    std::thread::spawn(move || {
        work();
        drop(one);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_crash_clean_up_holds_up_a_sync_and_not_the_start() {
        let (go, wait) = std::sync::mpsc::channel::<()>();
        before_any_sync(move || wait.recv().unwrap());
        assert!(SYNC.try_lock().is_err(), "a sync waits while the old address is taken down");
        go.send(()).unwrap();
        let _one = tokio::time::timeout(std::time::Duration::from_secs(5), SYNC.lock()).await.expect("and goes on after it");
    }

    #[test]
    fn serve_and_unserve_are_tailnet_only_on_443() {
        let on = serve_args("http://127.0.0.1:8765");
        assert_eq!(on, ["serve", "--bg", "--https=443", "http://127.0.0.1:8765"]);
        assert_eq!(unserve_args(), ["serve", "--https=443", "off"]);
        assert_eq!(SERVE_STATUS, ["serve", "status", "--json"]);
        for a in on.iter().chain(unserve_args().iter()).map(String::as_str).chain(SERVE_STATUS) {
            assert!(!a.to_lowercase().contains("funnel"), "{a}");
        }
        assert_ne!(SERVE_PORT, crate::remote::funnel::FUNNEL_PORT);
    }

    #[test]
    fn port_443_is_read_from_serve_status() {
        assert_eq!(port_use("").unwrap(), (Port::Free, false));
        assert_eq!(port_use("{}").unwrap(), (Port::Free, false));
        let ours = r#"{"TCP":{"443":{"HTTPS":true}},"Web":{"mac.tail1.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:8765"}}}}}"#;
        assert_eq!(port_use(ours).unwrap(), (Port::Proxy("http://127.0.0.1:8765".into()), false));
        let funnel = r#"{"TCP":{"443":{"HTTPS":true}},"Web":{"mac.tail1.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:8765"}}}},"AllowFunnel":{"mac.tail1.ts.net:443":true}}"#;
        assert_eq!(port_use(funnel).unwrap().1, true);
        // Someone else's: two paths, a static folder, a TCP forward.
        let two = r#"{"TCP":{"443":{"HTTPS":true}},"Web":{"m:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:8765"},"/grafana":{"Proxy":"http://127.0.0.1:3000"}}}}}"#;
        assert_eq!(port_use(two).unwrap().0, Port::Other);
        let dir = r#"{"TCP":{"443":{"HTTPS":true}},"Web":{"m:443":{"Handlers":{"/":{"Path":"/srv"}}}}}"#;
        assert_eq!(port_use(dir).unwrap().0, Port::Other);
        assert_eq!(port_use(r#"{"TCP":{"443":{"TCPForward":"127.0.0.1:22"}}}"#).unwrap().0, Port::Other);
        // Funnel's own port, and other ports, leave 443 free.
        let other = r#"{"TCP":{"8443":{"HTTPS":true}},"Web":{"m:8443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:5000"}}}},"AllowFunnel":{"m:8443":true}}"#;
        assert_eq!(port_use(other).unwrap(), (Port::Free, false));
        assert!(port_use("not json").is_err());
    }

    #[test]
    fn only_this_computers_tailscale_name_is_its_host() {
        assert!(same_host("mac.tail1.ts.net", "mac.tail1.ts.net"));
        assert!(same_host("MAC.tail1.ts.net.", "mac.tail1.ts.net"));
        assert!(same_host("mac.tail1.ts.net:443", "mac.tail1.ts.net."));
        for bad in ["mac.tail1.ts.net:8443", "evil.ts.net", "mac.tail1.ts.net.evil.com", "", "mac"] {
            assert!(!same_host(bad, "mac.tail1.ts.net"), "{bad}");
        }
        assert!(!same_host("", ""));
        assert!(!is_host(Some("mac.tail1.ts.net")), "nothing is a host while off");
    }

    #[test]
    fn the_caller_behind_tailscale_serve_is_the_forwarded_one_and_only_there() {
        let mut h = axum::http::HeaderMap::new();
        h.insert("x-forwarded-for", "100.101.102.103, 10.0.0.1".parse().unwrap());
        let lo = Some("127.0.0.1".parse().unwrap());
        let lan = Some("192.168.1.20".parse().unwrap());
        // With remote access on, serve points at the LAN address and its requests come from there.
        let api = target_ip("http://192.168.1.3:8765");
        assert_eq!(caller_on(api, &h, true, api).as_deref(), Some("100.101.102.103"));
        assert_eq!(caller_on(api, &h, false, api).as_deref(), Some("192.168.1.3"));
        assert_eq!(caller_on(lo, &h, true, api).as_deref(), Some("100.101.102.103"));
        assert_eq!(caller_on(lo, &h, false, api).as_deref(), Some("127.0.0.1"), "not the tailnet name: a header proves nothing");
        assert_eq!(caller_on(lan, &h, true, api).as_deref(), Some("192.168.1.20"), "a LAN peer can't claim another address");
        assert_eq!(caller_on(lo, &axum::http::HeaderMap::new(), true, api).as_deref(), Some("127.0.0.1"));
        h.insert("x-forwarded-for", "not an ip".parse().unwrap());
        assert_eq!(caller_on(lo, &h, true, api).as_deref(), Some("127.0.0.1"));
        assert_eq!(caller_on(None, &h, true, api), None);
    }

    #[test]
    fn complaints_read_as_what_to_do() {
        assert_eq!(explain("error: HTTPS is not enabled for your tailnet"), NO_HTTPS);
        assert!(explain("Serve is not enabled on your tailnet.\nTo enable, visit:\n\n  https://login.tailscale.com/f/serve?node=abc\n").ends_with("open https://login.tailscale.com/f/serve?node=abc, then switch this on again."));
        assert!(explain("weird\nthing").starts_with("Tailscale refused the web address: weird"));
        assert_eq!(explain("failed to connect to local tailscaled"), crate::remote::funnel::NOT_RUNNING);
    }
}
