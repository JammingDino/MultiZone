//! The chat's browser as a real window on the computer, and back (docs/BROWSER.md).
//!
//! A headless browser cannot become visible: it has to start again. So it is
//! asked to quit, which saves its session, and started on the same profile with
//! a window and `--restore-last-session`: Chrome itself brings back the tabs
//! with their history, the session cookies, `sessionStorage` and most form
//! contents, in under a second. What it can miss (text typed a moment before;
//! everything, when the user closes the window by hand) comes from a snapshot
//! of ours, kept in memory only and never with a password or a code in it.
//!
//! Running every browser with a hidden window instead would cost each headless
//! run graphics and a taskbar entry, so only showing pays for showing.

use super::*;

/// What the page's world calls to say the user clicked or typed (never what).
pub(super) const BINDING: &str = "mzHand";
pub(super) const WORLD: &str = "mz-hand";

pub(super) const IS_HIDDEN: &str = "None. The browser is hidden: the user has no window to look for, only a live picture in this chat's Browser pane. To give them a window, call browser_show.";
pub(super) const IS_SHOWN: &str = "On the user's screen, on the computer running MultiZone.";

/// How a visible page tells us of the user's own click, tap or key: a listener in a world of its
/// own, which the page cannot see, calling a binding (put there as each such world is made)
/// without a word about the event.
pub(super) fn feel() -> [(&'static str, Value); 2] {
    let source = format!("for (const t of ['pointerdown', 'keydown']) addEventListener(t, (e) => {{ if (e.isTrusted) {BINDING}(''); }}, true);");
    [
        ("Runtime.enable", json!({})), // without it we hear of neither the worlds nor the binding
        ("Page.addScriptToEvaluateOnNewDocument", json!({ "source": source, "worldName": WORLD, "runImmediately": true })),
    ]
}

/// Whether this device has a screen to put a window on.
pub fn can_show() -> Result<(), String> {
    if crate::util::on_phone() {
        return Err("There is no desktop on this device to open a browser window on.".into());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err("The computer running MultiZone has no desktop session to open a browser window on.".into());
    }
    Ok(())
}

/// Whether `browser_show` needs the user's yes first: a run nobody is watching may not put a
/// window on their screen unless its zone allows it (tool_config `browser_show_unattended`).
pub fn asks_first(unattended: bool, zone_config: &Value) -> bool {
    unattended && zone_config["browser_show_unattended"] != true
}

// ── What is in the window ────────────────────────────────────────────────────

#[derive(Clone, Default)]
struct Tab {
    id: String,
    url: String,
    title: String,
    /// [`STATE`]'s answer.
    state: Value,
}

#[derive(Clone, Default)]
pub(super) struct Snap {
    tabs: Vec<Tab>,
    front: usize,
    cookies: Vec<Value>,
}

impl Snap {
    /// The front tab's address and title, and how many tabs there are.
    pub(super) fn front(&self) -> (String, String, usize) {
        let t = self.tabs.get(self.front).cloned().unwrap_or_default();
        (t.url, t.title, self.tabs.len())
    }
}

/// Fields that are never copied, not even within the browser's own page: passwords, codes and cards.
const FIELDS: &str = r#"
const docs = (d) => [d, ...[...d.querySelectorAll('iframe')].flatMap(f => { try { return f.contentDocument ? docs(f.contentDocument) : []; } catch { return []; } })];
const fields = () => docs(document).flatMap(d => [...d.querySelectorAll('input,textarea,select')]).map((el, i) => [el, i]).filter(([el]) => !/^(password|hidden|file|submit|button|image|reset)$/.test(el.type) && !/password|one-time-code|^cc-/.test(el.autocomplete || ''));
const box = (el) => el.type === 'checkbox' || el.type === 'radio';
"#;
const STATE: &str = r#"
const session = {}; try { for (let i = 0; i < sessionStorage.length; i++) { const k = sessionStorage.key(i); session[k] = sessionStorage.getItem(k); } } catch {}
return { visible: document.visibilityState === 'visible', session, y: scrollY, fields: fields().slice(0, 500).map(([el, i]) => [i, el.name || el.id || '', box(el) ? el.checked : el.value]) };
"#;
/// Fill in what the page no longer has, the way typing would, so a page's own script hears it.
const PUT: &str = r#"
const now = fields();
for (const [i, name, v] of was.fields || []) {
  const el = (now.find(([, j]) => j === i) || [])[0];
  if (!el || (el.name || el.id || '') !== name || (box(el) ? el.checked : el.value) === v) continue;
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), box(el) ? 'checked' : 'value').set.call(el, v);
  for (const t of ['input', 'change']) el.dispatchEvent(new Event(t, { bubbles: true }));
}
if (was.y && !scrollY) scrollTo(0, was.y);
"#;
const SESSION: &str = "let n = 0; try { for (const [k, v] of Object.entries(was.session || {})) if (sessionStorage.getItem(k) === null) { sessionStorage.setItem(k, v); n++; } } catch {} return n;";

fn with_state(state: &Value, body: &str) -> String {
    format!("(() => {{ const was = {state}; {FIELDS}\n{body} }})()")
}

/// One cookie as `Storage.setCookies` takes it.
fn settable(mut c: Value) -> Value {
    if let Some(o) = c.as_object_mut() {
        if o.remove("session") == Some(Value::Bool(true)) {
            o.remove("expires");
        }
        o.remove("size");
    }
    c
}

impl Session {
    /// The window is gone: its last tab closed, or the whole browser with it.
    pub(super) async fn gone(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None)) || targets(self.port).await.is_some_and(|t| t.is_empty())
    }

    /// Ask one tab something on a connection of its own, which nothing on the page can hold up for long.
    async fn peek(&self, ws: &str, expr: &str) -> Option<Value> {
        let ask = async { Cdp::connect(ws, Default::default(), self.cdp.hands.clone()).await.ok()?.eval(expr).await.ok() };
        tokio::time::timeout(Duration::from_secs(2), ask).await.ok().flatten()
    }

    /// The tabs as they are now. One that cannot answer (it shows a dialog) keeps what was last known of it.
    async fn snapshot(&self) -> Snap {
        let (mut tabs, mut front) = (vec![], None);
        for t in self.tabs().await.into_iter().take(20) {
            let state = match self.peek(&t.ws, &format!("(() => {{ {FIELDS} {STATE} }})()")).await {
                Some(v) if v.is_object() => v,
                _ => self.snap.tabs.iter().find(|o| o.id == t.id).map(|o| o.state.clone()).unwrap_or_default(),
            };
            // Two windows can each have a tab in front; the one the agent was on wins.
            if state["visible"] == true && (front.is_none() || t.id == self.target_id) {
                front = Some(tabs.len());
            }
            tabs.push(Tab { id: t.id, url: t.url, title: t.title, state });
        }
        let front = front.or_else(|| tabs.iter().position(|t| t.id == self.target_id)).unwrap_or(0);
        let cookies = self.cdp.call("Storage.getCookies", json!({})).await.ok().and_then(|v| v["cookies"].as_array().cloned());
        Snap { tabs, front, cookies: cookies.unwrap_or_else(|| self.snap.cookies.clone()) }
    }

    /// Put `snap` back into a browser that has just started on its old profile.
    async fn restore(&mut self, snap: &Snap) {
        let keep: Vec<&Tab> = snap.tabs.iter().filter(|t| closed_page(&t.url).is_none()).collect();
        // Chrome reopens its tabs as it starts; give them a moment before filling the gaps.
        for _ in 0..10 {
            let open = page_targets(self.port).await;
            if keep.iter().all(|t| open.iter().any(|o| o.url == t.url)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let key = |c: &Value| (c["name"].clone(), c["domain"].clone(), c["path"].clone());
        let have: Vec<_> = self.cdp.call("Storage.getCookies", json!({})).await.ok().and_then(|v| v["cookies"].as_array().cloned()).unwrap_or_default().iter().map(key).collect();
        let lost: Vec<Value> = snap.cookies.iter().filter(|c| !have.contains(&key(c))).cloned().map(settable).collect();
        if !lost.is_empty() {
            let _ = self.cdp.call("Storage.setCookies", json!({ "cookies": lost })).await;
        }
        let mut open = page_targets(self.port).await;
        let mut ids = vec![];
        for t in &keep {
            let (id, ws, mut fresh) = match open.iter().position(|o| o.url == t.url) {
                Some(i) => {
                    let o = open.remove(i);
                    (o.id, o.ws, !lost.is_empty())
                }
                None => {
                    let Ok(v) = self.cdp.call("Target.createTarget", json!({ "url": t.url })).await else { continue };
                    let id = v["targetId"].as_str().unwrap_or("").to_string();
                    let Some(n) = page_targets(self.port).await.into_iter().find(|o| o.id == id) else { continue };
                    (n.id, n.ws, false)
                }
            };
            ids.push(id);
            self.loaded(&ws).await;
            fresh |= self.peek(&ws, &with_state(&t.state, SESSION)).await.and_then(|n| n.as_u64()).unwrap_or(0) > 0;
            if fresh {
                // It loaded without its cookies or its session: once more, with them.
                self.peek(&ws, "location.reload()").await;
                tokio::time::sleep(Duration::from_millis(200)).await;
                self.loaded(&ws).await;
            }
            self.peek(&ws, &with_state(&t.state, PUT)).await;
        }
        if ids.is_empty() {
            return; // nothing worth keeping was open
        }
        // What is left over is the blank tab Chrome opened for want of anything better.
        for o in open {
            let _ = self.cdp.call("Target.closeTarget", json!({ "targetId": o.id })).await;
        }
        let front = keep.iter().position(|t| snap.tabs.get(snap.front).is_some_and(|f| f.id == t.id)).and_then(|i| ids.get(i)).unwrap_or(&ids[0]).clone();
        self.known = ids;
        let _ = self.switch_to(&front).await;
    }

    async fn loaded(&self, ws: &str) {
        for _ in 0..50 {
            if self.peek(ws, "location.href !== 'about:blank' && document.readyState === 'complete'").await == Some(Value::Bool(true)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Close the browser so that it saves its session and lets go of the profile.
    pub(super) async fn quit(&mut self) {
        let asked = tokio::time::timeout(Duration::from_secs(2), self.cdp.call("Browser.close", json!({}))).await;
        if !matches!(asked, Ok(Ok(_))) {
            // Its page is gone (the user closed the window) but on macOS the browser is not: ask the browser itself.
            if let Some(v) = devtools(self.port, "version").await {
                if let Ok(c) = Cdp::connect(v["webSocketDebuggerUrl"].as_str().unwrap_or(""), Default::default(), self.cdp.hands.clone()).await {
                    let _ = tokio::time::timeout(Duration::from_secs(2), c.call("Browser.close", json!({}))).await;
                }
            }
        }
        if tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await.is_err() {
            let _ = self.child.kill().await;
        }
    }

    /// Start again with or without a window, on the same profile, and put `snap` back.
    async fn relaunch(&mut self, headed: bool, snap: &Snap) -> Result<(), String> {
        self.quit().await;
        let hands = self.cdp.hands.clone();
        hands.shown.store(headed, Ordering::SeqCst);
        let (child, cdp, port, target) = launch(&self.exe, &self.profile, true, &self.dl_dir, &self.dl, &hands).await?;
        (self.child, self.cdp, self.port, self.focus) = (child, cdp, port, None);
        (self.known, self.target_id) = (vec![target.clone()], target);
        self.restore(snap).await;
        self.last_used = Instant::now();
        Ok(())
    }

    /// The user hands back the window: the agent goes to the tab they left in front.
    pub(super) async fn follow_the_user(&mut self) {
        // A dialog they left open would hold every step up; it is theirs, so it is not agreed to.
        let _ = self.cdp.tx.send(Message::text(json!({ "id": 0, "method": "Page.handleJavaScriptDialog", "params": { "accept": false } }).to_string()));
        let snap = self.snapshot().await;
        self.known = snap.tabs.iter().map(|t| t.id.clone()).collect();
        if let Some(t) = snap.tabs.get(snap.front).filter(|t| t.id != self.target_id) {
            let _ = self.switch_to(&t.id).await;
        }
        self.snap = snap;
    }
}

// ── Show and hide ────────────────────────────────────────────────────────────

/// Put the chat's browser in a real window and give the user the controls.
pub async fn show(chat_id: &str, reason: Option<&str>) -> Result<Value, String> {
    can_show().map_err(|e| format!("{e} No window was opened; the user can watch in this chat's Browser pane."))?;
    let h = get(chat_id).await.ok_or("No browser is open in this chat, so there is no window to show. Start with browser_open and a URL.")?;
    let was = Hands::on(&h.hands.taken);
    // From here on the agent's next step waits, before the window is even up.
    h.hands.take();
    let mut s = h.inner.lock().await;
    s.last_used = Instant::now();
    if Hands::on(&h.hands.shown) && s.gone().await {
        closed_by_hand(&h, &mut s).await?;
        h.hands.take();
    }
    if Hands::on(&h.hands.shown) {
        if let Ok(w) = s.cdp.call("Browser.getWindowForTarget", json!({})).await {
            if w["bounds"]["windowState"] == "minimized" {
                let _ = s.cdp.call("Browser.setWindowBounds", json!({ "windowId": w["windowId"], "bounds": { "windowState": "normal" } })).await;
            }
        }
    } else {
        let snap = s.snapshot().await;
        if let Err(e) = s.relaunch(true, &snap).await {
            hidden_again(&h, &mut s, &snap).await?;
            h.hands.taken.store(was, Ordering::SeqCst);
            changed(chat_id);
            return Err(format!("The browser window could not be opened ({e}). Nobody sees a window; the browser is still open, hidden, and the user can watch it in this chat's Browser pane."));
        }
        s.snap = snap;
        s.snap = s.snapshot().await;
        watch(chat_id.to_string(), h.clone());
    }
    let _ = s.cdp.call("Page.bringToFront", json!({})).await;
    let (url, title) = (s.snap.front().0, s.snap.front().1);
    drop(s);
    *h.reason.lock().unwrap() = reason.map(|r| r.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect()).filter(|r: &String| !r.is_empty());
    changed(chat_id);
    Ok(json!({
        "shown": true, "url": url, "title": title, "window": IS_SHOWN,
        "note": "The user has the controls. Your next browser step waits (up to 15 minutes) until they press Hand back in the Browser pane or close the window. You can't see what they type. If you need them to do something, tell them what, and that the window is on the computer running MultiZone.",
    }))
}

/// Take the window away: the browser carries on hidden, and the agent has it again.
pub async fn hide(chat_id: &str) -> Result<Value, String> {
    let h = get(chat_id).await.ok_or("No browser is open in this chat.")?;
    let mut s = h.inner.lock().await;
    if Hands::on(&h.hands.shown) {
        let snap = if s.gone().await { s.snap.clone() } else { s.snapshot().await };
        hidden_again(&h, &mut s, &snap).await?;
    }
    let (url, title) = s.where_().await;
    drop(s);
    changed(chat_id);
    Ok(json!({ "shown": false, "url": url, "title": title, "window": IS_HIDDEN }))
}

/// The user closed the window themselves: that is handing back, and what was in it stays open, hidden.
pub(super) async fn closed_by_hand(h: &Arc<Handle>, s: &mut Session) -> Result<(), String> {
    let snap = s.snap.clone();
    hidden_again(h, s, &snap).await?;
    changed(&h.hands.chat);
    Ok(())
}

/// Headless again with `snap` in it, the controls the agent's. A browser that won't start twice in a row is gone.
async fn hidden_again(h: &Arc<Handle>, s: &mut Session, snap: &Snap) -> Result<(), String> {
    let mut r = s.relaunch(false, snap).await;
    if r.is_err() {
        r = s.relaunch(false, snap).await;
    }
    *h.reason.lock().unwrap() = None;
    s.snap = Snap::default();
    h.hands.taken.store(false, Ordering::SeqCst);
    if let Err(e) = r {
        sessions().lock().await.retain(|_, v| !Arc::ptr_eq(v, h));
        if !h.persist {
            let p = s.profile.clone();
            let _ = tokio::task::spawn_blocking(move || remove_profile(&p)).await;
        }
        changed(&h.hands.chat);
        return Err(format!("The browser did not start again ({e}), so it is closed and nobody sees a window. Open the page again with browser_open."));
    }
    Ok(())
}

/// While the window is up: remember what is in it, and notice when the user closes it.
fn watch(chat_id: String, h: Arc<Handle>) {
    tokio::spawn(async move {
        let mut missing = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if !Hands::on(&h.hands.shown) || !get(&chat_id).await.is_some_and(|n| Arc::ptr_eq(&n, &h)) {
                return;
            }
            let Ok(mut s) = h.inner.try_lock() else { continue };
            if s.gone().await {
                // Twice in a row: between two pages there can be a moment with none.
                missing += 1;
                if missing > 1 {
                    if let Err(e) = closed_by_hand(&h, &mut s).await {
                        tracing::warn!("browser window closed: {e}");
                    }
                    return;
                }
                continue;
            }
            missing = 0;
            s.snap = s.snapshot().await;
            s.last_used = Instant::now();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_never_opens_the_users_own_profile_and_the_port_stays_local() {
        let ours = Path::new("/data/browser-profiles/run-1");
        for (headed, restore) in [(false, false), (true, true), (false, true)] {
            let a = args(headed, restore, ours);
            assert!(a.contains(&"--user-data-dir=/data/browser-profiles/run-1".to_string()));
            assert_eq!(a.iter().filter(|x| x.starts_with("--user-data-dir")).count(), 1);
            assert!(a.contains(&"--remote-debugging-port=0".to_string()));
            assert!(!a.iter().any(|x| x.starts_with("--remote-debugging-address")), "Chrome's own default is 127.0.0.1");
            assert_eq!(a.contains(&"--headless=new".to_string()), !headed);
            assert_eq!(a.contains(&"--restore-last-session".to_string()), restore);
        }
        // The ordinary case starts exactly as it did before there was a window.
        assert!(!args(true, false, ours).iter().any(|x| x.contains("allow-origins")), "no web page may drive it; the app names no origin, which Chrome allows");
        assert!(!args(false, false, ours).iter().any(|x| x.contains("background-timer") || x.contains("occluded")));
    }

    #[test]
    fn an_unattended_run_asks_before_a_window_unless_its_zone_allows_it() {
        assert!(asks_first(true, &json!({})));
        assert!(asks_first(true, &json!({ "browser_show_unattended": "yes" })), "only a plain true allows it");
        assert!(!asks_first(true, &json!({ "browser_show_unattended": true })));
        assert!(!asks_first(false, &json!({})), "the user is in the chat");
    }

    #[test]
    fn using_the_window_takes_over_and_our_own_clicks_do_not() {
        let h = Hands { chat: "c".into(), ..Default::default() };
        assert!(!h.felt(), "headless: there is nobody to feel");
        h.shown.store(true, Ordering::SeqCst);
        h.own.store(1, Ordering::SeqCst);
        assert!(!h.felt(), "our click is going in");
        h.own.store(0, Ordering::SeqCst);
        h.own_until.store(now_ms() + 60_000, Ordering::SeqCst);
        assert!(!h.felt(), "or has only just gone in");
        h.own_until.store(0, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(2));
        assert!(h.felt() && Hands::on(&h.taken) && Hands::on(&h.touched), "the user's click");
        assert!(!h.felt(), "said once");
    }

    #[test]
    fn a_step_aimed_before_the_user_had_it_never_runs_after() {
        let h = Hands::default();
        assert!(!h.skips("browser_click") && h.may_act("browser_click"), "nobody touched it: asked and run as ever");
        h.take();
        assert!(h.skips("browser_click"), "nobody is asked to approve a click that won't run");
        h.taken.store(false, Ordering::SeqCst);
        assert!(h.may_act("browser_look"), "looking is how the agent finds out");
        assert!(!h.may_act("browser_click"), "the click nobody approved is skipped even after another step looked");
        assert!(h.may_act("browser_click"), "the next one is new, and was asked about");
        h.take();
        assert!(!h.may_act("browser_key"), "one approved before they took it doesn't run either");
    }

    #[test]
    fn what_tells_us_of_a_click_never_says_what_was_typed() {
        let js = feel()[1].1["source"].as_str().unwrap().to_string();
        assert!(js.contains("mzHand('')") && !js.contains(".key") && !js.contains("value"), "{js}");
        assert!(FIELDS.contains("password|hidden|file") && FIELDS.contains("one-time-code"), "nor does the snapshot hold a password or code");
    }

    #[tokio::test]
    async fn with_no_browser_the_errors_say_there_is_no_window() {
        for r in [show("no-such-chat", Some("sign in")).await, hide("no-such-chat").await] {
            assert!(r.unwrap_err().contains("No browser is open"));
        }
        let _phone = crate::util::TEST_PHONE.with(|p| p.set(true));
        let why = show("no-such-chat", None).await.unwrap_err();
        crate::util::TEST_PHONE.with(|p| p.set(false));
        assert!(why.contains("no desktop") && why.contains("No window was opened"), "{why}");
    }

    #[test]
    fn a_cookie_goes_back_as_it_was_and_a_session_cookie_stays_one() {
        let c = settable(json!({ "name": "sid", "value": "1", "domain": "a", "path": "/", "expires": -1, "session": true, "size": 4, "httpOnly": true }));
        assert_eq!(c, json!({ "name": "sid", "value": "1", "domain": "a", "path": "/", "httpOnly": true }));
        assert_eq!(settable(json!({ "name": "k", "expires": 99.0, "session": false }))["expires"], 99.0);
    }
}
