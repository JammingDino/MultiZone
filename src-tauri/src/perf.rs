//! Speed measurements in the real window (docs/PERFORMANCE.md, scripts/perf.mjs).
//!
//! Inert unless a *test profile* names a driver script in `MULTIZONE_PERF_SCRIPT`: the script then runs in the page
//! before the app's own, and what it fetches from `mzperf://localhost/<text>` is printed to stdout. A webview window
//! has no other way to be timed from outside it.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::Runtime;

const SCHEME: &str = "mzperf";

fn script_path() -> Option<String> {
    crate::util::profile()?;
    std::env::var("MULTIZONE_PERF_SCRIPT").ok().filter(|p| !p.is_empty())
}

pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    let builder = Builder::new("perf");
    let Some(js) = script_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
        return builder.build();
    };
    builder
        .js_init_script(js)
        .register_uri_scheme_protocol(SCHEME, |_ctx, request| {
            println!("[mzperf] {}", request.uri().path().trim_start_matches('/'));
            tauri::http::Response::builder()
                .header("Access-Control-Allow-Origin", "*")
                .body(Vec::new())
                .unwrap_or_default()
        })
        .build()
}

/// A point of the launch on the Rust side, as wall-clock milliseconds. Every launch keeps them for the speed report.
pub fn mark(name: &str) {
    crate::speed::mark(name);
    if script_path().is_some() {
        println!("[mzperf] rust:{name}:{}", chrono::Utc::now().timestamp_micros() as f64 / 1000.0);
    }
}
