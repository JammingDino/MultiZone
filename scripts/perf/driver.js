// The timing script that runs inside the page, before the app's own code: in MultiZone's window (perf.rs), in a
// browser (perf.mjs --browser) and in the prototypes, so every number comes from the same clock and the same steps.
// Plain JS, no imports: it is injected as text, after `window.__MZ_PERF = {...}`.
(() => {
  if (window.top !== window || window.__mzPerfOn) return;
  window.__mzPerfOn = true;
  const cfg = window.__MZ_PERF ?? {};
  const now = () => performance.now();
  const send = (o) => {
    const line = encodeURIComponent(JSON.stringify(o));
    if (cfg.sink === "console") console.log("[mzperf] " + line);
    else void fetch((navigator.userAgent.includes("Windows") ? "http://mzperf.localhost/" : "mzperf://localhost/") + line).catch(() => {});
  };
  const raf = () => new Promise((r) => requestAnimationFrame(() => r(now())));
  // After the frame that holds the change has been produced: a rAF, then the first task after it.
  const painted = () => new Promise((r) => requestAnimationFrame(() => { const c = new MessageChannel(); c.port1.onmessage = () => r(now()); c.port2.postMessage(0); }));
  // The first task after the frame being made now, when asked from inside a rAF: that frame is out.
  const drawn = () => new Promise((r) => { const c = new MessageChannel(); c.port1.onmessage = () => r(now()); c.port2.postMessage(0); });
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];
  // Not one in a tab behind another: those are skipped but still laid out, and can't be typed in.
  // Within the page only: the app marks <html> the same way while its window is behind another program's.
  const shown = (el) => !!el && el.getClientRects().length > 0 && !el.closest("[inert], body [data-behind]");
  const until = async (fn, ms = 20000) => { const end = now() + ms; for (;;) { const v = fn(); if (v) return v; if (now() > end) throw new Error("timed out: " + fn); await raf(); } };

  // Long tasks exist only in Chromium; everywhere, frames over the screen's budget count what they overran by.
  const longTasks = [];
  try { new PerformanceObserver((l) => l.getEntries().forEach((e) => longTasks.push([e.startTime, e.duration]))).observe({ type: "longtask", buffered: true }); } catch { /* WebKit */ }
  // Frames over 50 ms, as the speed report counts them (lib/speed.ts): when, how long, and the script that ran longest in each.
  const loafs = [];
  try { new PerformanceObserver((l) => l.getEntries().forEach((e) => { const top = [...(e.scripts ?? [])].sort((x, y) => y.duration - x.duration)[0]; const end = e.startTime + e.duration, js = (e.scripts ?? []).reduce((n, x) => n + x.duration, 0);
    // where it went: script, then the frame's own style and layout, the rest of its rendering, and the longest script with what it forced
    loafs.push([e.startTime, e.duration, `script ${Math.round(js)}, style+layout ${Math.round(end - (e.styleAndLayoutStart || end))}, render ${Math.round((e.styleAndLayoutStart || end) - (e.renderStart || end))}${top ? `; ${(top.sourceURL ?? "").split("/").pop()}:${top.sourceCharPosition} ${top.invoker ?? ""} ${Math.round(top.duration)}${top.forcedStyleAndLayoutDuration ? ` forced ${Math.round(top.forcedStyleAndLayoutDuration)}` : ""}` : ""}`]); })).observe({ type: "long-animation-frame", buffered: true }); } catch { /* not Chromium */ }
  const loafsIn = (t0, t1 = Infinity) => loafs.filter(([s]) => s >= t0 - 1 && s < t1);
  const frames = () => {
    const t = []; let on = true, last = now();
    const tick = () => { if (!on) return; const n = now(); t.push(n - last); last = n; requestAnimationFrame(tick); };
    requestAnimationFrame(tick);
    return () => { on = false; return t; };
  };
  const blocked = (gaps) => Math.round(gaps.reduce((n, g) => n + Math.max(0, g - (cfg.budget ?? 17.5)), 0));

  /** One timed step: `act`, then frames until `done`, then the paint. */
  async function step(name, act, done, first = false) {
    await raf();
    const stop = frames(), t0 = now();
    performance.mark("mz:" + name + ":start");
    await act();
    const sync = now() - t0;
    try { await until(done); } catch (e) { stop(); send({ k: "fail", name, why: String(e).slice(0, 200) }); return; }
    // `ms` ends a frame later than the change is on screen (it always has, so older numbers compare); "first frame" is that frame itself.
    const seen = await drawn() - t0, t = await painted() - t0;
    performance.mark("mz:" + name + ":end");
    // What still runs once it looks done (a second render, late diagrams) is felt too: the next 400 ms count as blocked.
    await sleep(400);
    const gaps = stop(), long = longTasks.filter(([s]) => s >= t0 - 1).reduce((n, [, d]) => n + d, 0), lf = loafsIn(t0);
    send({ k: "step", name, ms: +t.toFixed(1), sync: +sync.toFixed(1), blocked: blocked(gaps), long: Math.round(long), loaf: lf.length ? Math.round(Math.max(...lf.map(([, d]) => d))) : 0, loafs: lf.map(([, d, w]) => [Math.round(d), w]) });
    if (first) send({ k: "step", name: name + ": first frame", ms: +seen.toFixed(1), blocked: 0 });
    return { t0, seen };
  }
  const gapsOut = (name, gaps, extra = {}) => { performance.mark("mz:" + name + ":end"); send({ k: "frames", name, gaps: gaps.map((g) => +g.toFixed(1)), blocked: blocked(gaps), nodes: $$("*").length, ...extra }); };
  const begin = (name) => { performance.mark("mz:" + name + ":start"); return frames(); };

  // ── Where things are in each app. A prototype sets `window.__mzPerfAdapter` with the same members. ──
  const covered = () => document.documentElement.dataset.splash === "in";
  const app = {
    shell: () => shown($("main")) && $("main").childElementCount > 0,
    covered,
    rows: () => $$("[data-row]").filter((r) => !r.hasAttribute("aria-expanded")),
    sidebar: () => app.rows().some((r) => /chat \d+/i.test(r.textContent)),
    composer: () => $$("textarea[data-composer], textarea").find(shown),
    thread: () => $$(".mz-thread").find(shown),
    msg: (id) => $$(`[data-msg~="${id}"]`).some((e) => shown(e) || shown(e.firstElementChild)),
    anyMsg: () => $$("[data-msg]").some((e) => shown(e) || shown(e.firstElementChild)),
    row: (title) => app.rows().find((r) => r.textContent.trim().startsWith(title)),
    button: (title) => $$("button").find((b) => b.title === title && shown(b)),
    dialog: () => $$('[role="dialog"]').find(shown),
    search: () => $('input[placeholder="Search chats"]'),
    sidebarScroller: () => $('[aria-label="Projects and chats"]'),
    board: () => $$("[data-board-tab] canvas").some(shown),
    send: () => { app.composer().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true, cancelable: true })); },
    streaming: () => $$('button[title="Stop generating"]').some(shown),
  };
  const A = () => Object.assign(app, window.__mzPerfAdapter ?? {});

  async function startup() {
    const at = {}, a = A();
    const note = (k, ok) => { if (at[k] === undefined && ok) at[k] = now(); };
    const end = now() + 15000;
    while (now() < end) {
      await painted();
      A();
      const open = !a.covered();
      note("shell", a.shell()); note("shell seen", a.shell() && open);
      const rows = a.sidebar(); note("sidebar", rows); note("sidebar seen", rows && open);
      const c = a.composer(), ready = !!c && !c.disabled; note("type", ready); note("type seen", ready && open);
      const m = !cfg.wantChat || a.anyMsg(); note("chat", m); note("chat seen", m && open);
      note("splash gone", a.shell() && document.documentElement.dataset.splash === undefined);
      if (at["chat seen"] !== undefined && at["type seen"] !== undefined && at["sidebar seen"] !== undefined) break;
    }
    for (let i = 0; i < 40 && !performance.getEntriesByName("first-contentful-paint").length; i++) await sleep(50); // reported once the pixels are out, which can be after all of the above
    const paint = performance.getEntriesByType("paint").find((e) => e.name === "first-contentful-paint");
    if (paint) at.fcp = paint.startTime;
    const res = performance.getEntriesByType("resource").map((r) => [r.name.split("/").pop().slice(0, 40), Math.round(r.startTime), Math.round(r.responseEnd)]);
    const nav = performance.getEntriesByType("navigation")[0];
    await sleep(2000); // what start-up does after the chat is in counts too
    send({ k: "startup", loafs: loafs.map(([s, d, w]) => [Math.round(s), Math.round(d), w]), origin: performance.timeOrigin, at, res, dom: nav && Math.round(nav.domContentLoadedEventEnd), long: longTasks.map(([s, d]) => [Math.round(s), Math.round(d)]), nodes: $$("*").length });
  }

  const type = (ch) => document.execCommand("insertText", false, ch);
  async function typing(name, n) {
    const a = A(), el = a.composer();
    el.focus();
    if (document.activeElement !== el) throw new Error(name + ": the composer would not take focus");
    const work = [], paint = [];
    for (let i = 0; i < n; i++) {
      await raf();
      await sleep(4 + (i * 7) % 13); // keys don't arrive in step with the display
      const t0 = now();
      type("lorem ipsum dolor "[i % 18]);
      document.body.getBoundingClientRect(); // the layout the key caused
      work.push(+(now() - t0).toFixed(2));
      paint.push(+(await painted() - t0).toFixed(2));
    }
    send({ k: "keys", name, work, paint });
  }
  const clear = () => { const el = A().composer(); el.focus(); el.select(); document.execCommand("delete"); };

  async function scroll(name, el, px, n) {
    const stop = begin(name);
    for (let i = 0; i < n; i++) { el.scrollTop += px; await raf(); }
    gapsOut(name, stop().slice(2), { to: Math.round(el.scrollTop), of: el.scrollHeight });
  }

  // Drags a pane divider back and forth, the way Trellis hears it.
  async function resize(name) {
    const el = $$('[data-trellis-part="divider"][data-axis="x"]').filter(shown).at(-1);
    if (!el) return;
    Element.prototype.setPointerCapture = () => {}; // a made-up pointer can't be captured
    const r = el.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2;
    const fire = (type, dx) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, button: type === "pointermove" ? -1 : 0, buttons: type === "pointerup" ? 0 : 1, clientX: x + dx, clientY: y }));
    fire("pointerdown", 0);
    const stop = begin(name);
    for (let i = 1; i <= 160; i++) { fire("pointermove", Math.round(-200 * Math.sin((i / 160) * 2 * Math.PI))); await raf(); }
    const gaps = stop().slice(2);
    fire("pointerup", 0);
    gapsOut(name, gaps);
  }

  // A row clicked as a hand does it: the button is down for 80 ms, and the time runs from when it comes up.
  // With `done`, `pressed` is when the button went down, and `seenInPress` when the first frame showing it was out, if that was
  // before the button came up (R17: a chat can open on the press).
  const open = async (title, done) => {
    const el = A().row(title), p = (type, buttons) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, pointerType: "mouse", button: 0, buttons }));
    let up = false;
    const click = Object.assign(() => { up = true; p("pointerup", 0); el.click(); }, { pressed: now(), seenInPress: null, watched: null });
    if (done) click.watched = (async () => { while (!up) { await raf(); if (!up && done()) { const t = await drawn(); if (!up) click.seenInPress = t; return; } } })();
    p("pointerdown", 1); await sleep(80);
    return click;
  };
  const openStep = async (name, title, done) => {
    const click = await open(title, done), r = await step(name, click, done, true);
    await click.watched;
    if (r) send({ k: "step", name: name + ": from the press", ms: +((click.seenInPress ?? r.t0 + r.seen) - click.pressed).toFixed(1), blocked: 0 });
  };

  /** Ten switches as fast as the frames go: what each costs, and that no frame was without its chat. */
  async function flips(name, x, y, n = 10, via = "row") {
    const a = A(), mac = /Mac/.test(navigator.platform);
    // R17 leftover: the other ways to switch, none with a press before them. "key" is Ctrl+1..8 for the tab's place, "tab" a click on the tab strip.
    const nth = (c) => { const t = tabs().find((x) => x.textContent.trim().startsWith(c.title)); return 1 + [...t.parentElement.children].filter((x) => x.matches('[data-trellis-part="tab"]')).indexOf(t); };
    const click = via === "key" ? (c) => window.dispatchEvent(new KeyboardEvent("keydown", { key: String(nth(c)), code: "Digit" + nth(c), ctrlKey: !mac, metaKey: mac, bubbles: true, cancelable: true }))
      : via === "tab" ? (c) => tabs().find((t) => t.textContent.trim().startsWith(c.title)).click() : (c) => a.row(c.title).click();
    let wrong = 0;
    const stop = begin(name);
    for (let i = 0; i < n; i++) {
      const c = i % 2 ? y : x;
      await raf(); click(c); await drawn();
      const t = $$(".mz-thread").filter(shown), box = t[0]?.getBoundingClientRect();
      if (t.length !== 1 || !a.msg(c.last) || !$$("[data-msg] > *", t[0]).some((e) => { const b = e.getBoundingClientRect(); return b.height > 0 && b.bottom > box.top && b.top < box.bottom; })) wrong++;
    }
    await painted();
    gapsOut(name, stop().slice(1));
    await sleep(600);
    if (wrong || !a.msg((n % 2 ? x : y).last)) send({ k: "fail", name, why: `${wrong} of ${n} frames without the chat picked` });
  }

  // A press as a hand makes it, on any element: down for 80 ms, timed from when it comes up.
  const press = async (el) => {
    const p = (type, buttons) => el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, pointerType: "mouse", button: 0, buttons }));
    const m = (type, buttons) => el.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, button: 0, buttons }));
    p("pointerdown", 1); m("mousedown", 1); await sleep(80);
    // `detail` 1, as a mouse's click has: 0 would be the keyboard's, and open it a second time.
    return () => { p("pointerup", 0); m("mouseup", 0); el.dispatchEvent(new PointerEvent("click", { bubbles: true, cancelable: true, pointerType: "mouse", detail: 1 })); };
  };
  const boardShown = (title) => $$("[data-board-tab]").some((b) => shown(b) && b.getAttribute("aria-label")?.startsWith(`Board ${title}.`) && shown(b.querySelector("canvas")));
  const tabs = () => $$('[data-trellis-part="tab"]').filter((t) => t.getClientRects().length > 0);

  /** R28's steps (perf.mjs --steps long): what a speed report showed frames over 50 ms in. Each step says its longest frame. */
  async function long() {
    const a = A(), rep = cfg.rep ?? 5;
    await until(() => a.sidebar() && a.composer() && !a.covered());
    await sleep(2500);
    for (const c of (cfg.fresh ?? []).filter((c) => a.row(c.title) && !$(`[data-msg~="${c.last}"]`)).slice(0, cfg.freshEach ?? 8)) { await openStep("open new chat", c.title, () => a.msg(c.last)); await sleep(350); }
    for (let r = 0; r < rep; r++) for (const c of cfg.small.slice(0, 2)) { await openStep("back to small chat", c.title, () => a.msg(c.last)); await sleep(250); }
    for (const [i, b] of (cfg.busy ?? []).entries()) { if (!a.row(b)) { send({ k: "fail", name: "open busy board", why: `no row ${b}` }); continue; } await openStep(i ? "open busy board" : "open busy board (first)", b, () => boardShown(b)); await sleep(1500); }
    for (let r = 0; r < rep; r++) {
      await openStep("busy board to chat", cfg.small[0].title, () => a.msg(cfg.small[0].last)); await sleep(300);
      await openStep("back to busy board", cfg.busy[0], () => boardShown(cfg.busy[0])); await sleep(600);
    }
    // Every tab in the strips in turn, by its own tab.
    for (let r = 0; r < rep; r++) for (const t of tabs()) {
      if (t.getAttribute("aria-selected") === "true") continue;
      const id = t.dataset.view;
      await step("switch tab", await press(t), () => $$('[data-trellis-part="tab"]').some((x) => x.dataset.view === id && x.getAttribute("aria-selected") === "true"), true); await sleep(400);
    }
    for (let r = 0; r <= rep; r++) {
      const b = $$('button[aria-label="New chat"]').find(shown);
      if (!b) { send({ k: "fail", name: "open home", why: "no New chat button" }); break; }
      await step(r ? "open home" : "open home (first)", await press(b), () => $$('[data-trellis-part="tab"]').some((t) => t.dataset.view === "@home" && t.getAttribute("aria-selected") === "true") && $$("h1").some(shown), true); await sleep(500);
      await openStep("home to chat", cfg.small[r % 2].title, () => a.msg(cfg.small[r % 2].last)); await sleep(300);
    }
    const mac = /Mac/.test(navigator.platform);
    for (let r = 0; r <= rep; r++) {
      await step(r ? "open Settings" : "open Settings (first)", await press(a.button("Settings")), () => a.dialog()?.querySelector("button, input"), true); await sleep(500);
      await step("close Settings", () => a.dialog().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })), () => !a.dialog()); await sleep(250);
      await step(r ? "open palette" : "open palette (first)", () => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true })), () => $('[role="dialog"] [role="option"]'), true); await sleep(250);
      await step("close palette", () => a.dialog().querySelector("input").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })), () => !a.dialog()); await sleep(200);
    }
    send({ k: "heap", used: performance.memory?.usedJSHeapSize ?? null, nodes: $$("*").length, loafs: loafs.map(([s, d, w]) => [Math.round(s), Math.round(d), w]) });
  }

  /** The longest the page could not answer: `pulse` ticks every 4 ms, so a longer wait between two ticks is work. Frames that only wait for
   *  the compositor (which slows down by itself after a quarter of a second here) are not counted, as they are in `frames`. */
  const busiest = () => { let worst = 0; const f = (gap) => { worst = Math.max(worst, gap - 4); }; ticks.add(f); return () => { ticks.delete(f); return worst; }; };
  /** Everything a person can see change, for the steps of `move`: a visible element added or changed, a layout shift, an animation (not a colour fading) or a
   *  picture coming in. Read once a frame is out, when asking where things are costs no layout. */
  const changes = () => {
    let stop = false, last = 0, shift = 0; const seen = new Set();
    const mo = new MutationObserver((l) => l.forEach((m) => { for (const n of m.addedNodes.length ? m.addedNodes : [m.target]) seen.add(n.nodeType === 1 ? n : n.parentElement); }));
    mo.observe(document.body, { childList: true, characterData: true, attributes: true, subtree: true });
    const late = () => (last = now()), kinds = ["animationend", "load"];
    kinds.forEach((k) => document.addEventListener(k, late, true));
    const inView = (el) => { if (!el?.isConnected || el.closest("[inert], [data-behind]")) return false; const b = el.getBoundingClientRect(); return b.width > 0 && b.height > 0 && b.bottom > 0 && b.top < innerHeight && b.right > 0 && b.left < innerWidth; };
    const po = new PerformanceObserver((l) => l.getEntries().forEach((e) => { shift += e.value; last = Math.max(last, e.startTime); }));
    try { po.observe({ type: "layout-shift" }); } catch { /* WebKit */ }
    void (async () => { while (!stop) { const t = await painted(); if ([...seen].some(inView)) last = Math.max(last, t); seen.clear(); } })();
    return () => { stop = true; mo.disconnect(); po.disconnect(); kinds.forEach((k) => document.removeEventListener(k, late, true)); return { last, shift }; };
  };
  /** How strongly an element shows, with everything it stands in: a pane still fading in can't be read yet. */
  const strength = (el) => { let o = 1; for (let e = el; e; e = e.parentElement) o *= +getComputedStyle(e).opacity; return o; };
  /** One move, as a hand makes it: from the button going down (for 80 ms) to the first frame with the right thing on it (`seen`), to that
   *  thing at full strength (`full`), to the last thing that changes on screen, with the longest stretch of work between. `ready`: when the
   *  message box has the keyboard. */
  async function move(name, el, done, chat = false) {
    if (!el) return void send({ k: "fail", name, why: "nothing to press" });
    el.scrollIntoView({ block: "nearest" }); await sleep(50);
    const watch = changes(), a = A();
    await raf(); await raf();
    const busy = busiest(), t0 = now(); let seen = 0, full = 0, ready = 0, up = 0;
    const whole = () => [a.thread(), a.composer(), a.dialog(), ...$$("h1")].every((e) => !e || !shown(e) || strength(e) >= 0.95);
    performance.mark("mz:" + name + ":start");
    const looking = (async () => {
      while (now() - t0 < 8000 && !(full && (ready || !chat || now() - t0 > 1000))) {
        await raf();
        const there = !!seen || done(), solid = !full && there && whole(), typing = chat && !ready && document.activeElement === a.composer() && !document.activeElement.disabled;
        const t = await drawn();
        if (there && !seen) { seen = t; performance.mark("mz:" + name + ":end"); }
        if (solid) full = t;
        if (typing) ready = t;
      }
    })();
    const release = await press(el); up = now(); release();
    await looking;
    if (!full) { watch(); busy(); return void send({ k: "fail", name, why: "never shown" }); }
    await sleep(700);
    const { last, shift } = watch();
    send({ k: "move", name, held: +(up - t0).toFixed(1), seen: +(seen - t0).toFixed(1), full: +(full - t0).toFixed(1), up: +(seen - up).toFixed(1), settled: +(Math.max(last, full) - t0).toFixed(1), busy: +busy().toFixed(1), shift: +shift.toFixed(4), ready: ready ? +(ready - t0).toFixed(1) : null });
  }

  /** T203's steps (perf.mjs --steps move): short, long and heavy chats, a project, boards, Settings and home, each new and seen, and back. */
  async function moves() {
    const a = A(), base = cfg.move.base;
    await until(() => a.sidebar() && a.composer() && !a.covered());
    await sleep(2500);
    // The chat's last turn is drawn, in the view and at the bottom of it: a chat shown at the wrong place is not shown yet.
    const chatShown = (c) => () => { const t = a.thread(); return !!t && a.msg(c.last) && t.scrollHeight - t.scrollTop - t.clientHeight < 4; };
    const go = (name, c) => move(name, a.row(c.title), chatShown(c), true);
    await go("first: short chat, new", base); await sleep(400);
    for (const [kind, list] of Object.entries(cfg.move.kinds)) for (const c of list) {
      await go(`${kind} chat, new`, c); await sleep(300);
      await go("back to a short chat", base); await sleep(300);
      await go(`${kind} chat, seen`, c); await sleep(300);
      await go("back to a short chat", base); await sleep(300);
    }
    for (const seen of [0, 1, 1, 1]) for (const b of cfg.move.boards) {
      await move(`board, ${seen ? "seen" : "new"}`, a.row(b), () => boardShown(b)); await sleep(800);
      await go("board to a chat", base); await sleep(400);
    }
    const esc = () => a.dialog().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    const closed = async (name) => { const s = changes(); await raf(); const f = busiest(); const t0 = now(); esc(); let t = 0; while (now() - t0 < 5000) { await raf(); const ok = !a.dialog(); t = await drawn(); if (ok) break; } await sleep(600); const { last, shift } = s(); send({ k: "move", name, held: 0, up: +(t - t0).toFixed(1), seen: +(t - t0).toFixed(1), settled: +(Math.max(last, t) - t0).toFixed(1), busy: +f().toFixed(1), shift: +shift.toFixed(4), ready: null }); };
    for (let r = 0; r < 4; r++) {
      await move(`Settings, ${r ? "seen" : "new"}`, a.button("Settings"), () => a.dialog()?.querySelector("button, input")); await sleep(400);
      await closed("Settings closed"); await sleep(300);
    }
    const folder = () => $$('[data-row][aria-expanded]').find((r) => r.textContent.trim().startsWith(cfg.move.project));
    for (let r = 0; r < 4; r++) {
      const f = folder(); if (!f) { send({ k: "fail", name: "project", why: "no folder" }); break; }
      const was = f.getAttribute("aria-expanded");
      await move(`project ${was === "true" ? "folded" : "unfolded"} in the sidebar`, f, () => folder().getAttribute("aria-expanded") !== was); await sleep(300);
    }
    for (let r = 0; r < 4; r++) {
      const b = folder().getBoundingClientRect();
      folder().dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: b.left + 24, clientY: b.bottom }));
      const item = await until(() => $$("button").find((x) => x.textContent.trim() === "Edit project" && shown(x)));
      await sleep(300);
      await move(`project page, ${r ? "seen" : "new"}`, item, () => a.dialog() && [...a.dialog().querySelectorAll("input")].some((i) => i.value === cfg.move.project)); await sleep(400);
      await closed("project page closed"); await sleep(300);
    }
    for (let r = 0; r < 4; r++) {
      await move(`home, ${r ? "seen" : "new"}`, $$('button[aria-label="New chat"]').find(shown), () => $$("h1").some(shown)); await sleep(400);
      await go("home to a chat", base); await sleep(400);
    }
    send({ k: "heap", used: performance.memory?.usedJSHeapSize ?? null, nodes: $$("*").length });
  }

  async function use() {
    const a = A();
    if (cfg.steps === "move") return moves();
    if (cfg.steps === "long") return long();
    await until(() => a.sidebar() && a.composer() && !a.covered());
    await sleep(2500);
    const rep = cfg.rep ?? 5;
    for (const [i, c] of (cfg.small ?? []).entries()) { await openStep(i ? "open small chat" : "open small chat (first)", c.title, () => a.msg(c.last)); await sleep(350); }
    for (let r = 0; r < rep; r++) for (const c of (cfg.small ?? []).slice(0, 2)) { await openStep("back to small chat", c.title, () => a.msg(c.last)); await sleep(250); }
    if (cfg.small?.[1]) await flips("ten quick switches, small chats", cfg.small[0], cfg.small[1]);
    if (cfg.small?.[1]) for (const via of ["key", "tab"]) { await flips(`ten quick switches by ${via}, small chats`, cfg.small[0], cfg.small[1], 10, via); }
    // R17: a mouse press on a tab picks it, so the click that ends the press finds it there.
    if (cfg.small?.[1]) for (let i = 0; i < 6; i++) { const c = cfg.small[i % 2], t = tabs().find((x) => x.textContent.trim().startsWith(c.title)); await step("switch tab, mouse press", await press(t), () => a.msg(c.last), true); await sleep(250); }
    // Chats this page has not drawn yet (none of their messages anywhere, in any tab), so each one is truly new.
    for (const c of (cfg.fresh ?? []).filter((c) => a.row(c.title) && !$(`[data-msg~="${c.last}"]`)).slice(0, cfg.freshEach ?? 8)) { await openStep("open new chat", c.title, () => a.msg(c.last)); await sleep(350); }
    if (cfg.small?.[1] && cfg.fresh?.length) await flips("ten quick switches by tab, many tabs open", cfg.small[0], cfg.small[1], 10, "tab");
    if (cfg.large) {
      await openStep("open large chat (first)", cfg.large.title, () => a.msg(cfg.large.last)); await sleep(1500);
      for (let r = 0; r < rep; r++) {
        await openStep("large to small", cfg.small[0].title, () => a.msg(cfg.small[0].last)); await sleep(400);
        await openStep("back to large chat", cfg.large.title, () => a.msg(cfg.large.last)); await sleep(700);
      }
      await flips("ten quick switches, large and small", cfg.small[0], cfg.large);
      if (cfg.steps === "switch") return void send({ k: "heap", used: performance.memory?.usedJSHeapSize ?? null, nodes: $$("*").length });
      await typing("keys, large chat open", 60); clear();
      const t = a.thread(); t.dispatchEvent(new WheelEvent("wheel", { deltaY: -200, bubbles: true }));
      await scroll("scroll large chat up", t, -80, 600);
      await scroll("scroll large chat down", a.thread(), 80, 500);
      await sleep(500); await resize("resize pane, large chat");
    }
    if (cfg.steps === "switch") return void send({ k: "heap", used: performance.memory?.usedJSHeapSize ?? null, nodes: $$("*").length });
    for (let r = 0; r <= (a.settings === null ? -1 : rep); r++) {
      await step(r ? "open Settings" : "open Settings (first)", () => a.button("Settings").click(), () => a.dialog()?.querySelector("button, input")); await sleep(500);
      await step("close Settings", () => a.dialog().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })), () => !a.dialog()); await sleep(250);
    }
    const mac = /Mac/.test(navigator.platform);
    for (let r = 0; r <= (a.palette === null ? -1 : rep); r++) {
      await step(r ? "open palette" : "open palette (first)", () => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", metaKey: mac, ctrlKey: !mac, bubbles: true, cancelable: true })), () => $('[role="dialog"] [role="option"]')); await sleep(250);
      await step("close palette", () => a.dialog().querySelector("input").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })), () => !a.dialog()); await sleep(200);
    }
    for (const [i, b] of (cfg.boards ?? []).filter((b) => a.row(b)).entries()) { await openStep(i ? "open board" : "open board (first)", b, () => a.board()); await sleep(700); }
    if (a.search?.()) {
      const el = a.sidebarScroller(); await scroll("scroll sidebar", el, 60, 400); el.scrollTop = 0;
      for (const q of cfg.queries ?? []) {
        const s = a.search(); s.focus(); s.select(); document.execCommand("delete"); await sleep(400);
        await step("sidebar search", () => type(q), () => $$("mark", s.closest("aside")).some((e) => shown(e) && e.textContent.toLowerCase().includes(q))); await sleep(200);
      }
      const s = a.search(); s.focus(); s.select(); document.execCommand("delete"); await sleep(400);
    }
    (await open(cfg.small[2].title))(); await until(() => a.msg(cfg.small[2].last)); await sleep(500);
    clear(); await typing("keys, small chat", 60); clear();
    await resize("resize pane, small chat");
    if (cfg.large && cfg.stream) {
      // Left scrolled up by the scroll steps: back to the latest, where an answer is watched (a thread draws only what is near the view).
      (await open(cfg.large.title))(); await until(() => a.thread()); a.thread().scrollTop = 1e9; await until(() => a.msg(cfg.large.last)); await sleep(800);
      const box = a.composer(); box.focus(); type(cfg.stream);
      if (!box.value.includes(cfg.stream)) throw new Error("stream: the prompt did not reach the composer"); await sleep(200);
      await step("send to first token", () => a.send(), () => a.streaming());
      await sleep(600);
      const stop = begin("stream in large chat"); await sleep(5000); gapsOut("stream in large chat", stop());
      await typing("keys, large chat streaming", 80); clear();
      if (!a.streaming()) send({ k: "fail", name: "switch while another chat streams", why: "the answer was over before the switches" });
      for (let r = 0; r < 2 * rep; r++) { const c = cfg.small[r % 2]; await openStep("switch while another chat streams", c.title, () => a.msg(c.last)); await sleep(250); }
      (await open(cfg.large.title))(); await sleep(600);
      const t0 = now(); while (a.streaming() && now() - t0 < 60000) await sleep(200);
    }
    send({ k: "heap", used: performance.memory?.usedJSHeapSize ?? null, nodes: $$("*").length });
  }

  // One pixel that always moves. With nothing to draw the browser stops making frames and takes up to 80 ms to start again, which is
  // its power saving, not the app: without this a key read 12 to 55 ms for 4 ms of work.
  const ticks = new Set();
  const pulse = () => {
    const e = document.createElement("i"); let n = 0;
    e.style.cssText = "position:fixed;left:0;top:0;width:1px;height:1px;background:#888;will-change:transform";
    document.documentElement.append(e);
    let last = now();
    const tick = () => { const t = now(); ticks.forEach((f) => f(t - last)); last = t; e.style.transform = (n ^= 1) ? "translateX(1px)" : "none"; setTimeout(tick, 4); };
    tick();
  };

  const go = async () => {
    try {
      pulse();
      await startup();
      if (cfg.what === "use") await use();
    } catch (e) { send({ k: "fail", name: "driver", why: String(e?.stack ?? e).slice(0, 600) }); }
    send({ k: "end" });
  };
  if (document.documentElement) void go(); else document.addEventListener("readystatechange", () => void go(), { once: true });
})();
