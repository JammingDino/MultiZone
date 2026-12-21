#!/usr/bin/env node
// Speed trial for chats as live cards on a board (docs/designs/grid-on-boards.md, step 1): stand-in cards over a full board, some
// of them writing, timed while still and while you pan and zoom, then the processor they use. The cards are drawn by this script,
// not the app (nothing of the feature is built); the chats behind them stream for real from the mock, so the app does that work too.
//
//   node scripts/perf/grid-trial.mjs <env.json> [--screen 4k|laptop] [--cpu 1] [--cards 30] [--writing 8] [--live 8]
//                                    [--mode real|layers|canvas|none] [--goal <id>] [--every 100] [--stagger 0] [--paras 6] [--secs 8] [--no-cpu] [--cpu-only] [--quick] [--out file.json] [--shot file.png]
//
// <env.json> is { api, token } of a test instance whose first zone answers from scripts/mock-provider.mjs (never the user's own).
//   --mode     real: the app's own chat cards ({t: "chat"} items on the board, drawn by src/components/Board/chatCards.ts),
//              the writing ones on the chats that stream; layers: each card its own still layer, words in the page (the design); canvas: every card drawn into one picture
//              over the board, a changed card repainting only its own rectangle (the "words in the tiles" fallback); none: the
//              board alone, for comparison
//   --arrows   (with --mode real) this many connected arrows, each from a card into the next (The Grid, step 4: they hand over)
//   --reviews  (with --mode real) this many of the quiet cards are chats waiting on a question (ask_user), so each has a
//              review card beside it (The Grid, step 5)
//   --frames   (with --mode real) the same cards, but placed by frames that fill themselves (The Grid, step 6): the chats in one
//              project, a frame six across that holds the project's chats, and a "running now" frame that fills and empties as
//              the writing ones run (at most 24 cards a frame, so use --cards 24 for the same count by hand); --no-running leaves
//              that frame out, for the same cards as by hand
//   --widgets  (with --mode real) this many widgets under the cards (The Grid, step 7): a chat list, Needs you, today's
//              spend and a list of what is working, in turn; they redraw as the writing chats start and stop
//   --windows  (with --mode real) this many windows under the cards (The Grid, step 7), two across: a chat's terminal (writing
//              a line every 2 s), its files, its browser, the goals list and Automations, in turn. The processor is then
//              also taken with the view on them (into the first, Esc, zoomed out --winzoom steps): at most 4 real, the rest
//              pictures, as the page counts them
//   --wintab   (with --windows) make every window one kind: terminals, files, goal, automations or browser
//   --autos    (with --mode real) this many automation frames under the cards (The Grid, step 8), of one automation (made
//              once: a run, a tick and an "only if" step), each its five nodes and the arrows between them
//   --goal     (with --mode real) a goal frame of that goal under the cards, its sub-agents working as they are (The Grid, step 3)
//   --live     how many of the writing cards show new words; the rest only say "Writing" (the "fewer live" fallback)
//   --paras    paragraphs already in each card (6, about 400 words; fewer: a card keeps only the end that shows)
//   --stagger  after a move, lay out this many cards a frame, nearest the middle first (0: all in one frame)
//   --every    ms between new words on one near live card (100: ten times a second); far and quiet ones every 500
//   --cpu      how many times slower the page runs (3 stands in for the Surface; pixels still use this Mac's GPU)
// Frames are not capped, so a frame's gap is its cost (as in perf.mjs); the processor share is then taken at 60 Hz and full speed
// (as in idle.mjs).
import { readFileSync, writeFileSync } from "node:fs";
import { BOARDS } from "./board.mjs";
import { browser, perFrame, SCREENS } from "./chromium.mjs";
import { prose, rng } from "../seed-content.mjs";

const argv = process.argv.slice(2), opt = (n, d) => { const i = argv.indexOf("--" + n); return i < 0 ? d : argv[i + 1]; };
const ENV = JSON.parse(readFileSync(argv[0], "utf8")), SCREEN = opt("screen", "4k"), CPU = +opt("cpu", 1), SECS = +opt("secs", 8);
const CFG = { n: +opt("cards", 30), writing: +opt("writing", 8), live: +opt("live", opt("writing", 8)), mode: opt("mode", "layers"), every: +opt("every", 100), stagger: +opt("stagger", 0) };
if (!["real", "layers", "canvas", "none"].includes(CFG.mode)) { console.error("--mode is real, layers, canvas or none"); process.exit(2); }
const REAL = CFG.mode === "real";
const BUDGET = 1000 / 240;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const api = async (path, method = "GET", body) => {
  const r = await fetch(`${ENV.api}/api${path}`, { method, headers: { Authorization: `Bearer ${ENV.token}`, "Content-Type": "application/json" }, body: body && JSON.stringify(body) });
  if (!r.ok) throw new Error(`${method} ${path}: ${r.status} ${await r.text()}`);
  return r.json().catch(() => null);
};

// ── What is there: a full board, and one chat per writing card streaming from the mock (40 words a second, a quick model) ──
// The mock takes minutes over a title it is asked for, with a spinner in the sidebar all the while: twice the processor in some runs.
await api("/settings/app_settings", "PATCH", { autoTitle: false });
const zone = (await api("/zones"))[0];
const chats = [], all = await api("/chats");
for (let i = 0; i < CFG.writing; i++) chats.push(all.find((c) => c.title === `Grid card ${i}`) ?? (await api("/chats", "POST", { title: `Grid card ${i}`, zoneId: zone.id })));
// The real cards sit where the stand-ins did (six across, 500 by 380 apart), the writing ones at the same places; the quiet ones
// are chats with one answer each.
const REVIEWS = REAL ? +opt("reviews", 0) : 0, asking = [];
if (REVIEWS) {
  const az = (await api("/zones")).find((z) => z.name === "Grid asks") ?? (await api("/zones", "POST", { name: "Grid asks", providerId: zone.providerId, model: zone.model, toolsEnabled: JSON.stringify(["ask_user"]), toolConfig: "{}" }));
  for (let i = 0; i < REVIEWS; i++) asking.push(all.find((c) => c.title === `Grid asking ${i}`) ?? (await api("/chats", "POST", { title: `Grid asking ${i}`, zoneId: az.id })));
}
// Windows (step 7): one chat with a terminal that writes a line every 2 s, shown as a terminal, its files and its browser.
const WINDOWS = REAL ? +opt("windows", 0) : 0, WINDOW_TABS = [["@ws:terminals", 1], ["@ws:files", 1], ["goal:all", 0], ["@settings:automations", 0], ["@ws:browser", 1]];
if (opt("wintab")) { const k = WINDOW_TABS.find(([t]) => t.includes(opt("wintab"))); if (!k) throw new Error("--wintab is terminals, files, goal, automations or browser"); WINDOW_TABS.splice(0, WINDOW_TABS.length, k); } // every window of one kind
const winChat = WINDOWS ? all.find((c) => c.title === "Grid window chat") ?? (await api("/chats", "POST", { title: "Grid window chat", zoneId: zone.id })) : null;
if (winChat && !(await api(`/chats/${winChat.id}/terminals`)).some((t) => t.running)) await api(`/chats/${winChat.id}/terminals`, "POST", { name: "build", command: "i=0; while true; do i=$((i+1)); echo \"build step $i: compiled 12 files, 0 warnings\"; sleep 2; done" });
const realItems = async () => {
  const writingAt = Array.from({ length: CFG.writing }, (_, i) => Math.floor((i + 0.5) * CFG.n / CFG.writing)), items = [];
  for (let i = 0, q = 0; i < CFG.n; i++) {
    const w = writingAt.indexOf(i);
    let chat = w >= 0 ? chats[w] : q < REVIEWS ? asking[q] : all.find((c) => c.title === `Grid quiet ${q}`);
    if (!chat) { chat = await api("/chats", "POST", { title: `Grid quiet ${q}`, zoneId: zone.id }); await api(`/chats/${chat.id}/messages?wait=true`, "POST", { text: `mix=${2 + (q % 4)} tokens=${300 + (q % 5) * 80} delay=0 Card ${q}` }); }
    if (w < 0) q++;
    items.push({ t: "chat", id: `c${i}`, chat: chat.id, x: (i % 6) * 500, y: Math.floor(i / 6) * 380, w: 440, h: 320 });
  }
  for (let i = 0; i < Math.min(+opt("arrows", 0), CFG.n - 1); i++) { const [a, b] = [items[i], items[i + 1]]; items.push({ t: "shape", k: "arrow", c: "ink", w: 2, x1: a.x + 220, y1: a.y + 160, x2: b.x + 220, y2: b.y + 160, a: a.id, b: b.id, cn: true, id: `a${i}` }); }
  const kinds = [["chats"], ["needs"], ["spend"], ["chats", { state: "working" }]];
  for (let i = 0; i < +opt("widgets", 0); i++) { const [kind, filter] = kinds[i % 4]; items.push({ t: "widget", kind, ...(filter ? { filter } : {}), x: i * 440, y: Math.ceil(CFG.n / 6) * 380 + 20, w: 380, h: kind === "spend" ? 200 : 400 }); } // under the cards, in view at 100%
  const winY = Math.ceil(CFG.n / 6) * 380 + 20 + (+opt("widgets", 0) ? 480 : 0);
  for (let i = 0; i < WINDOWS; i++) { const [tab, of] = WINDOW_TABS[i % WINDOW_TABS.length]; items.push({ t: "window", tab, ...(of ? { chat: winChat.id } : {}), x: (i % 2) * 600, y: winY + Math.floor(i / 2) * 460, w: 560, h: 420 }); }
  const goal = opt("goal");
  if (goal) items.push({ t: "goal", goal, x: 0, y: Math.ceil(CFG.n / 6) * 380 + 100, w: 2260, h: 900 });
  if (+opt("autos", 0)) { // automation frames under the cards (The Grid, step 8), of one automation with an approval and a step
    const name = "Grid trial automation", t = (await api("/triggers")).find((x) => x.name === name) ?? await api("/triggers", "POST", { name, kind: "webhook", zoneId: zone.id, prompt: "mix=2 tokens=200 delay=0 Digest", config: {}, steps: [{ type: "approval", message: "On?" }, { type: "run", prompt: "mix=2 tokens=200 delay=0 Again", if: { type: "contains", text: "a" } }] });
    for (let i = 0; i < +opt("autos", 0); i++) items.push({ t: "auto", trigger: t.id, x: 0, y: winY + Math.ceil(WINDOWS / 2) * 460 + i * 480, w: 1950, h: 440 });
  }
  return [...BOARDS.full.items(), ...items];
};
const FRAMES = REAL && argv.includes("--frames"), RUNNING = !argv.includes("--no-running");
const TITLE = REAL ? `Grid trial board, ${CFG.n} real cards${FRAMES ? (RUNNING ? " in frames" : " in a frame") : ""}${opt("goal") ? `, goal ${opt("goal")}` : ""}${+opt("arrows", 0) ? `, ${opt("arrows")} arrows` : ""}${REVIEWS ? `, ${REVIEWS} review cards` : ""}${+opt("widgets", 0) ? `, ${opt("widgets")} widgets` : ""}${WINDOWS ? `, ${WINDOWS} windows${opt("wintab") ? " " + opt("wintab") : ""}` : ""}${+opt("autos", 0) ? `, ${opt("autos")} automations` : ""}` : "Grid trial board";
const framed = async () => { // the cards realItems would place, but by a project frame's rule, and a frame of what is running
  const cards = (await realItems()).filter((i) => i.t === "chat");
  const project = (await api("/projects")).find((p) => p.name === "Grid trial") ?? (await api("/projects", "POST", { name: "Grid trial" }));
  for (const c of cards) await api(`/chats/${c.chat}/project`, "POST", { projectId: project.id });
  const b = await api("/boards", "POST", { title: TITLE, items: BOARDS.full.items() });
  await api(`/boards/${b.id}/grid`, "POST", { rule: "project", id: project.id, x: 0, y: 0, w: 6 * 464 + 24 });
  if (RUNNING) await api(`/boards/${b.id}/grid`, "POST", { rule: "running", x: 6 * 464 + 120, y: 0 });
  return b;
};
const board = (await api("/boards")).find((b) => b.title === TITLE) ?? (FRAMES ? await framed() : await api("/boards", "POST", { title: TITLE, items: REAL ? await realItems() : BOARDS.full.items() }));
// Each asking chat waits on a question (no timeout), so its review card stays for the whole trial.
for (const c of asking) if (!(await api(`/chats/${c.id}/questions`)).length) void api(`/chats/${c.id}/messages`, "POST", { text: "ask script=" + JSON.stringify([{ tool: "ask_user", args: { questions: [{ question: "Which colour for the header?", options: ["Teal", "Amber"] }] } }, { text: "Thanks." }]) }).catch(() => {});
const talk = () => chats.forEach((c) => void api(`/chats/${c.id}/messages?wait=true`, "POST", { text: "tokens=20000 delay=25 go" }).catch(() => {}));
const hush = () => Promise.all(chats.map((c) => api(`/chats/${c.id}/cancel`, "POST").catch(() => {})));

// ── In the page: the stand-in cards ──
const texts = Array.from({ length: CFG.n }, (_, i) => Array.from({ length: +opt("paras", 6) }, (_, k) => prose(rng(i * 10 + k + 1), 40 + ((i + k) % 4) * 25)));
const pool = prose(rng(99), 400).split(/\s+/);
const CARDS = `(() => {
  const cfg = ${JSON.stringify(CFG)}, texts = ${JSON.stringify(texts)}, pool = ${JSON.stringify(pool)};
  const cv = document.querySelector("[data-board-tab] canvas"), g = (window.__grid = { changed: false, paused: true, updates: 0 });
  // Over the board's canvases and under its bars, as a card would sit (ink on cards would need a layer above them).
  const host = document.createElement("div"); host.style.cssText = "position:absolute;left:0;top:0;overflow:hidden;pointer-events:none;contain:strict";
  const R = cv.getBoundingClientRect(); Object.assign(host.style, { width: R.width + "px", height: R.height + "px" });
  const cvs = cv.parentElement.querySelectorAll(":scope > canvas"); cvs[cvs.length - 1].after(host);
  // A layer is the cards laid out for one view; while the view moves each slides and scales as a picture of that view.
  const layers = [], mk = (S) => { const el = document.createElement("div"); el.style.cssText = "position:absolute;left:0;top:0;width:100%;height:100%;transform-origin:0 0;will-change:transform"; host.append(el); const l = { el, S }; layers.push(l); return l; };
  let L = null, todo = [];
  const W = 440, H = 320, across = 6, writing = new Set(Array.from({ length: cfg.writing }, (_, i) => Math.floor((i + 0.5) * cfg.n / cfg.writing)));
  const cards = Array.from({ length: cfg.n }, (_, i) => ({ i, x: (i % across) * 500, y: Math.floor(i / across) * 380, writing: writing.has(i), live: false, pending: 0, words: 0, at: 0, tail: [] }));
  [...writing].slice(0, cfg.live).forEach((i) => (cards[i].live = true));
  const name = (c) => "Card " + c.i + ": " + texts[c.i][0].split(" ").slice(0, 4).join(" ");
  const state = (c) => (c.writing ? "Writing" + (c.live ? "" : " · " + c.words + " words") : c.i % 3 ? "Idle" : "Done");
  const dom = cfg.mode === "layers", dpr = devicePixelRatio;
  let ctx;
  if (dom) for (const c of cards) {
    const el = (c.el = document.createElement("div"));
    el.style.cssText = "position:absolute;box-sizing:border-box;overflow:hidden;contain:strict;will-change:transform;border-radius:10px;border:1px solid " + (c.writing ? "#2bb3a3" : "#3a4150") + ";background:" + (c.writing ? "#17262a" : "#1b1f27") + ";color:#d8dde6;font:14px/1.45 system-ui,sans-serif;display:flex;flex-direction:column";
    el.innerHTML = '<div style="font-weight:600;padding:8px 12px 2px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis"></div><div style="padding:0 12px;color:#9aa3b2;font-size:12px;white-space:nowrap;overflow:hidden"></div><div style="flex:1;min-height:0;display:flex;flex-direction:column;justify-content:flex-end;padding:4px 12px 10px;overflow:hidden"></div>';
    [c.head, c.doing, c.body] = el.children;
    c.head.textContent = name(c); c.doing.textContent = state(c);
    for (const t of texts[c.i]) { const p = document.createElement("p"); p.style.margin = "0 0 8px"; p.textContent = t; c.body.append(p); }
    c.tailEl = c.body.lastChild;
  } else if (cfg.mode === "canvas") {
    const k = document.createElement("canvas"); k.width = R.width * dpr; k.height = R.height * dpr; k.style.cssText = "position:absolute;left:0;top:0;width:100%;height:100%";
    ctx = k.getContext("2d"); ctx.scale(dpr, dpr); var canvasEl = k;
  }
  /** Lines of a card's words for the canvas, wrapped to its width: the tail is wrapped again as it grows, the rest once a layout. */
  const wrap = (s, w) => { const out = []; let line = ""; for (const word of s.split(" ")) { const t = line ? line + " " + word : word; if (ctx.measureText(t).width > w && line) { out.push(line); line = word; } else line = t; } if (line) out.push(line); return out; };
  let V0 = null, moved = -1e9, q = 0;
  /** Where a card is on screen in its layer's view; seen: on screen; near: within half a screen of it, so it is ready when you pan. */
  const box = (c, S = c.L.S) => { const sx = S.x + c.x * S.z, sy = S.y + c.y * S.z, sw = W * S.z, sh = H * S.z, m = 0.5;
    return { sx, sy, sw, sh, lv: sw < 120 ? 0 : sw < 225 ? 1 : 2, seen: sx < R.width && sy < R.height && sx + sw > 0 && sy + sh > 0, near: sx < R.width * (1 + m) && sy < R.height * (1 + m) && sx + sw > -R.width * m && sy + sh > -R.height * m }; };
  const paint = (c) => {
    const b = box(c); if (!b.seen) return;
    ctx.clearRect(b.sx - 1, b.sy - 1, b.sw + 2, b.sh + 2); ctx.save(); ctx.beginPath(); ctx.roundRect(b.sx, b.sy, b.sw, b.sh, 10); ctx.fillStyle = c.writing ? "#17262a" : "#1b1f27"; ctx.fill();
    ctx.strokeStyle = c.writing ? "#2bb3a3" : "#3a4150"; ctx.stroke(); ctx.clip();
    ctx.fillStyle = "#d8dde6"; ctx.font = "600 14px system-ui,sans-serif"; ctx.fillText(name(c), b.sx + 12, b.sy + 22);
    ctx.font = "12px system-ui,sans-serif"; ctx.fillStyle = "#9aa3b2"; ctx.fillText(b.lv === 1 && c.live ? c.tail.slice(-10).join(" ") : state(c), b.sx + 12, b.sy + 40);
    if (b.lv === 2) {
      ctx.font = "14px system-ui,sans-serif"; ctx.fillStyle = "#d8dde6";
      const w = b.sw - 24, key = Math.round(w);
      if (c.wrapW !== key) { c.wrapW = key; c.lines = texts[c.i].slice(0, -1).flatMap((t) => [...wrap(t, w), ""]); }
      const lines = [...c.lines, ...wrap(texts[c.i].at(-1) + (c.tail.length ? " " + c.tail.join(" ") : ""), w)], fit = Math.floor((b.sh - 60) / 20);
      lines.slice(-fit).forEach((l, k) => ctx.fillText(l, b.sx + 12, b.sy + 64 + k * 20));
    }
    ctx.restore();
  };
  /** Lays a card out again for layer l's view (the canvas: paints it). */
  const place = (c, l) => {
    c.L = l; if (!dom) return paint(c);
    l.el.append(c.el); const b = box(c), s = c.el.style; s.display = b.near ? "flex" : "none"; if (!b.near) return;
    Object.assign(s, { left: b.sx + "px", top: b.sy + "px", width: b.sw + "px", height: b.sh + "px" });
    c.doing.style.display = b.lv ? "" : "none"; c.body.style.display = b.lv === 2 ? "flex" : "none";
  };
  /** New words for one card a frame: a near live card at most every cfg.every ms, a far or quiet one twice a second. */
  const flush = (t) => {
    for (let n = 0; n < cards.length; n++) {
      const c = cards[(q = (q + 1) % cards.length)]; if (!c.writing || c.pending < 1) continue;
      const b = box(c), every = c.live && b.lv ? cfg.every : 500; if (!b.seen || t - c.at < every) continue;
      const words = Array.from({ length: Math.floor(c.pending) }, () => pool[(c.words++ * 7 + c.i) % pool.length]); c.pending -= words.length; c.at = t;
      if (c.live) { c.tail.push(...words); if (c.tail.length > 160) c.tail.splice(0, 80); }
      if (dom) {
        if (!c.live || !b.lv) c.doing.textContent = state(c);
        else if (b.lv === 1) c.doing.textContent = c.tail.slice(-10).join(" ");
        else { c.tailEl.append(" " + words.join(" ")); if (c.tailEl.childNodes.length > 80) { const p = document.createElement("p"); p.style.margin = "0 0 8px"; c.body.firstChild.remove(); c.body.append(p); c.tailEl = p; } }
      } else paint(c);
      g.changed = true; g.updates++; return;
    }
  };
  // Frames only while something moves or writes: woken by the board drawing a new view, or by words.
  let tl = 0, ticking = false, bv = window.__boardView;
  const kick = (g.kick = () => { if (!ticking) { ticking = true; tl = 0; requestAnimationFrame(frame); } });
  Object.defineProperty(window, "__boardView", { configurable: true, get: () => bv, set: (v) => { bv = v; kick(); } });
  const same = (a, b) => a && b && a.x === b.x && a.y === b.y && a.z === b.z;
  const frame = (t) => {
    const V = window.__boardView, dt = tl ? t - tl : 0; tl = t;
    if (!g.paused) for (const c of cards) if (c.writing) c.pending += dt * 0.04;
    if (V && !L) { L = mk({ ...V }); if (!dom) L.el.append(canvasEl); todo = [...cards]; }
    // Moving: every layer slides as a picture. 0.1 s after it stops the cards are laid out again for the new view, nearest
    // the middle first, cfg.stagger a frame (0: all at once); the rest stay pictures meanwhile.
    if (V && !same(V, V0)) { moved = t; V0 = { ...V }; for (const l of layers) { const k = V.z / l.S.z; l.el.style.transform = "translate(" + (V.x - l.S.x * k) + "px," + (V.y - l.S.y * k) + "px) scale(" + k + ")"; } }
    else if (V && t - moved > 100 && !same(V, L.S)) {
      if (dom) L = mk({ ...V }); else { L.S = { ...V }; L.el.style.transform = ""; ctx.clearRect(0, 0, R.width, R.height); }
      const mid = (c) => { const b = box(c, L.S); return Math.hypot(b.sx + b.sw / 2 - R.width / 2, b.sy + b.sh / 2 - R.height / 2); };
      todo = [...cards].sort((a, b) => mid(a) - mid(b));
    }
    if (todo.length && t - moved > 100) {
      for (const c of todo.splice(0, (dom && cfg.stagger) || todo.length)) place(c, L);
      for (const l of layers.splice(0)) if (l === L || l.el.childElementCount) layers.push(l); else l.el.remove();
      g.changed = true;
    } else if (t - moved > 100 && !g.paused) flush(t);
    if (t - moved < 300 || todo.length || !g.paused) requestAnimationFrame(frame); else ticking = false;
  };
  kick();
})()`;

// Every frame's gap, and whether the cards changed in it. Put in first, so its callback runs before the cards' in each frame.
// New words are drawn from a timer (cards) or in a frame, so the frame that has them and the one after both count as theirs.
const PROBE = `(() => { const p = (window.__probe = { on: false, gaps: [], upd: [] }); let last = 0, k = 0, was = 0;
  const speck = document.createElement("div"); speck.style.cssText = "position:fixed;left:0;bottom:0;width:2px;height:2px;background:#888;will-change:transform;pointer-events:none"; document.body.append(speck);
  const tick = (t) => { const now = window.__grid?.changed ? 1 : 0; speck.style.transform = "translateX(" + (k ^= 1) + "px)"; if (p.on && last) { p.gaps.push(+(t - last).toFixed(2)); p.upd.push(now || was ? 1 : 0); was = now; } if (window.__grid) window.__grid.changed = false; last = t; requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
  p.start = () => { p.gaps = []; p.upd = []; last = 0; p.on = true; }; p.stop = () => { p.on = false; return { gaps: p.gaps, upd: p.upd }; }; })()`;

const pct = (v, p) => [...v].sort((a, b) => a - b)[Math.max(0, Math.ceil(p * v.length) - 1)] ?? 0;
const stats = (v) => v.length ? { frames: v.length, p50: pct(v, 0.5), p95: pct(v, 0.95), p99: pct(v, 0.99), max: Math.max(...v), over: +((100 * v.filter((g) => g > BUDGET).length) / v.length).toFixed(1) } : null;
const show = (s) => (s ? `${String(s.frames).padStart(5)} frames  p50 ${s.p50.toFixed(2)}  p95 ${s.p95.toFixed(2)}  p99 ${s.p99.toFixed(2)}  max ${s.max.toFixed(1)}  over 4.17 ms ${s.over}%` : "none");

// The page's busy time over a still stretch, from a trace: tasks, timers and the functions that ran, by their own and nested time.
const traced = async (c, name) => {
  await c.evaluate(`(() => { const n = (window.__mut = {}), d = (e) => { let o = ""; for (let i = 0; e && e.nodeType && i < 3; i++, e = e.parentElement) o += (e.tagName || "#") + "." + String(e.className?.baseVal ?? e.className ?? "").split(" ").slice(0, 2).join(".") + " < "; return o; };
    window.__mo?.disconnect(); window.__mo = new MutationObserver((l) => { for (const m of l) { const k = m.type + (m.attributeName ? " " + m.attributeName : "") + " " + d(m.target); n[k] = (n[k] ?? 0) + 1; } }); window.__mo.observe(document, { subtree: true, childList: true, attributes: true, characterData: true }); })()`);
  const stop = await c.trace(false, ["devtools.timeline"]); await sleep(8000); const ev = await stop(), by = new Map(), fns = new Map(), add = (m, k, us) => { const r = m.get(k) ?? { ms: 0, n: 0 }; r.ms += us / 1000; r.n++; m.set(k, r); };
  for (const e of ev) if (e.ph === "X" && e.dur) { add(by, e.name, e.dur); if (e.name === "FunctionCall") { const d = e.args?.data ?? {}; add(fns, `${d.functionName || "(anon)"} ${String(d.url ?? "").split("/").slice(-2).join("/")}:${d.lineNumber}`, e.dur); } }
  const mut = JSON.parse(await c.evaluate("window.__mo.disconnect(), JSON.stringify(window.__mut)")); console.log(`DOM changes in 8 s, ${name}:`);
  for (const [k, v] of Object.entries(mut).sort((a, b) => b[1] - a[1]).slice(0, 8)) console.log(`  ${String(v).padStart(5)}  ${k.slice(0, 200)}`);
  console.log(`trace, ${name}, 8 s (busy ms, count):`);
  for (const k of ["RunTask", "TimerFire", "FunctionCall", "FireAnimationFrame", "UpdateLayoutTree", "Layout", "PrePaint", "Paint", "XHRReadyStateChange", "ResourceReceiveResponse", "EventDispatch", "RunMicrotasks"]) if (by.has(k)) console.log(`  ${by.get(k).ms.toFixed(1).padStart(8)} ms x${String(by.get(k).n).padStart(5)}  ${k}`);
  for (const [k, v] of [...fns].sort((a, b) => b[1].ms - a[1].ms).slice(0, 10)) console.log(`  ${v.ms.toFixed(1).padStart(8)} ms x${String(v.n).padStart(5)}  fn ${k}`);
};
async function open(capped, cpu = CPU) {
  const b = await browser({ ...SCREENS[SCREEN], cpu, capped });
  await b.cdp("Page.addScriptToEvaluateOnNewDocument", { source: `try{localStorage.setItem("multizone.local.session",${JSON.stringify(JSON.stringify({ baseUrl: ENV.api, token: ENV.token }))})}catch{}` });
  await b.cdp("Page.navigate", { url: (opt("ui") ?? ENV.api) + "/" }); await sleep(3000);
  await api("/layout/show", "POST", { tab: `board:${board.id}`, show: "tab" });
  for (let i = 0; i < 100 && !(await b.evaluate(`!!document.querySelector('[data-board-tab="${board.id}"] canvas')?.width`)); i++) await sleep(100);
  await sleep(2000);
  return b;
}
/** Puts the cards in, or says why it couldn't: a silent failure would time the bare board. */
const addCards = async (b) => { if (REAL) { for (let i = 0; i < 50 && !(await b.evaluate("document.querySelectorAll('.mz-gc').length")); i++) await sleep(100); if (await b.evaluate("document.querySelectorAll('.mz-gc').length") < Math.min(CFG.n, FRAMES ? 24 : CFG.n)) throw new Error("the board has " + (await b.evaluate("document.querySelectorAll('.mz-gc').length")) + " chat cards, not " + CFG.n);
  for (let i = 0; i < 100 && REVIEWS && (await b.evaluate("document.querySelectorAll('.mz-rc').length")) < REVIEWS; i++) await sleep(100);
  if (REVIEWS) console.log("review cards", await b.evaluate("JSON.stringify([...document.querySelectorAll('.mz-rc')].map((e) => e.style.display ? '-' : 'shown'))"));
  return; }
  const r = await b.cdp("Runtime.evaluate", { expression: CARDS }); if (r.exceptionDetails || !(await b.evaluate("!!window.__grid"))) throw new Error("the cards didn't go in: " + JSON.stringify(r.exceptionDetails?.exception?.description ?? r.exceptionDetails ?? "no __grid")); };
const keys = (b) => async (k, code = k, modifiers = 0) => { const o = { key: k, code, modifiers, windowsVirtualKeyCode: k.length === 1 ? k.toUpperCase().charCodeAt(0) : undefined }; await b.cdp("Input.dispatchKeyEvent", { type: "rawKeyDown", ...o }); await b.cdp("Input.dispatchKeyEvent", { type: "keyUp", ...o }); };

// ── Frames ──
const b = await open(false), gpu = await b.gpu(), key = keys(b), CTRL = 2, SHIFT = 8;
const bx = await b.evaluate(`(()=>{const r=document.querySelector('[data-board-tab="${board.id}"] canvas').getBoundingClientRect();return [r.x,r.y,r.width,r.height]})()`);
const cx = Math.round(bx[0] + bx[2] / 2), cy = Math.round(bx[1] + bx[3] / 2);
const home = async () => { await b.evaluate(`document.querySelector('[data-board-tab="${board.id}"]').focus()`); await key("Escape"); await key("0", "Digit0", CTRL); await sleep(800); };
await home();
await b.evaluate(PROBE);
if (CFG.mode !== "none") await addCards(b);
let sent = [];
const send = (m, p) => sent.push(b.cdp(m, p).catch((e) => console.error("  " + e.message)));
const pace = async (n, every, f) => { const t0 = performance.now(); for (let i = 0; i < n; i++) { const w = t0 + i * every - performance.now(); if (w > 1) await sleep(w); f(i); } await Promise.all(sent); sent = []; };
const wheel = (dx, dy, modifiers = 0) => send("Input.dispatchMouseEvent", { type: "mouseWheel", x: cx, y: cy, deltaX: dx, deltaY: dy, modifiers });
const fingers = (type, pts) => send("Input.dispatchTouchEvent", { type, touchPoints: pts.map(([x, y], id) => ({ x, y, id, radiusX: 5, radiusY: 5 })) });
const writing = (on) => REAL ? null : b.evaluate(`window.__grid && (window.__grid.paused = ${!on}, window.__grid.kick())`);

const rows = [];
const round = async (name, run, { trace = false } = {}) => {
  const stop = trace ? await b.trace() : null;
  await b.evaluate("window.__probe.start()"); await run(); await sleep(300);
  const { gaps, upd } = await b.evaluate("window.__probe.stop()");
  const row = { name, all: stats(gaps), updating: stats(gaps.filter((_, i) => upd[i])), updates: await b.evaluate("window.__grid?.updates ?? 0") };
  if (stop) { const ev = await stop(), ts = ev.filter((e) => e.ph === "X").map((e) => e.ts); row.trace = perFrame(ev, ts.reduce((m, t) => Math.min(m, t), Infinity), ts.reduce((m, t) => Math.max(m, t), 0)); }
  rows.push(row);
  console.log(`${name.padEnd(34)} all ${show(row.all)}`);
  if (row.updating?.frames) console.log(`${"".padEnd(34)} new words ${show(row.updating)}`);
  if (row.trace) console.log(`${"".padEnd(34)} per frame (p50, p95 ms): ${Object.entries(row.trace).filter(([k]) => k !== "frames").map(([k, v]) => `${k} ${v.join("/")}`).join("  ")}`);
};
const still = () => sleep(SECS * 1000);
const pan = () => pace(240, 8.3, (i) => wheel(i < 120 ? 14 : -14, i < 120 ? 9 : -9));
const zoom = async () => { for (let i = 0; i < 24; i++) { wheel(0, i < 8 ? 120 : i < 18 ? -120 : 120, CTRL); await sleep(90); } await Promise.all(sent); sent = []; };
const pinch = async () => { const at = (d) => [[cx - d, cy - d / 2], [cx + d, cy + d / 2]]; fingers("touchStart", at(300)); await pace(240, 8.3, (i) => fingers("touchMove", at(300 - 260 * Math.sin((i / 239) * Math.PI)))); fingers("touchEnd", []); await Promise.all(sent); sent = []; };

console.log(`${CFG.mode}: ${CFG.n} cards, ${CFG.writing} writing, ${CFG.live} of them live; ${SCREEN} at ${CPU}x CPU, board ${Math.round(bx[2])}x${Math.round(bx[3])} px; pixels by ${gpu}`);
if (!argv.includes("--cpu-only")) { // --cpu-only: only the processor share below, for repeated A/B runs
await round("still, none writing", still);
talk(); await sleep(1500); await writing(true); await sleep(1000);
await round(`still, ${CFG.writing} writing`, still);
if (opt("shot")) writeFileSync(opt("shot"), await b.shot());
if (argv.includes("--quick")) { await hush(); await b.close(); console.log(JSON.stringify(rows.map((r) => ({ name: r.name, overPerSec: +((r.all.frames * r.all.over) / 100 / SECS).toFixed(1) })))); process.exit(0); } // the still rounds only
await round("pan with the wheel, writing", pan);
await round("wheel zoom far to near, writing", zoom);
await round("a zoom, then the cards laid out again", async () => { await zoom(); await sleep(1500); }); // the frames after it stops, when each card is laid out for its new size
await home();
await round("pinch out and in, writing", pinch);
await home();
await key("!", "Digit1", SHIFT); await sleep(1200);
await round(`zoomed to fit, ${CFG.writing} writing`, still);
await round("pan zoomed to fit, writing", pan);
await home(); await sleep(500);
await round(`traced: still, ${CFG.writing} writing`, () => sleep(4000), { trace: true });
await round("traced: pan with the wheel", pan, { trace: true });
}
await hush(); await b.close();

// ── Processor, at 60 Hz with nothing else moving: the page and the process that draws, in % of one core ──
const cpuRows = [];
if (!argv.includes("--no-cpu")) {
  const c = await open(true, 1), ck = keys(c); // never slowed: the slowdown is itself a busy loop, about 60% of a core
  await c.evaluate(`document.querySelector('[data-board-tab="${board.id}"]').focus()`); await ck("0", "Digit0", CTRL); await sleep(800);
  const use = async () => { const l = (await c.root("SystemInfo.getProcessInfo")).processInfo, of = (t) => l.filter((p) => p.type === t).reduce((n, p) => n + p.cpuTime, 0); return { page: of("renderer"), gpu: of("GPU"), at: performance.now() }; };
  const measure = async (name) => { await sleep(1500); const a = await use(); await sleep(SECS * 1000); const z = await use(), s = (z.at - a.at) / 1000;
    const r = { name, page: +((100 * (z.page - a.page)) / s).toFixed(1), gpu: +((100 * (z.gpu - a.gpu)) / s).toFixed(1) }; cpuRows.push(r);
    console.log(`cpu ${name.padEnd(30)} page ${String(r.page).padStart(5)}%  drawing ${String(r.gpu).padStart(5)}%  together ${(r.page + r.gpu).toFixed(1)}%`); };
  if (REAL) { // the cards are part of the board: still, then with their chats writing
    await addCards(c);
    await measure(`board with ${CFG.n} cards, still`);
    if (argv.includes("--prof")) await traced(c, "board, still");
    talk(); await sleep(1500);
    await measure(`cards, ${CFG.writing} writing`);
    if (WINDOWS) { // the view on the windows: into the first (it glides up), Esc, then out a little so several are in sight
      await hush(); await sleep(1500);
      await api(`/boards/${board.id}/cards/open`, "POST", { tab: WINDOW_TABS[0][0], ...(WINDOW_TABS[0][1] ? { chat: winChat.id } : {}) }); await sleep(1500);
      await ck("Escape"); await sleep(300);
      for (let i = 0; i < +opt("winzoom", 2); i++) { await ck("-", "Minus", 2); await sleep(200); }
      await sleep(7000); // the first seconds after a zoom take pictures and drop what left the view: measure once it is still
      const seen = await c.evaluate(`JSON.stringify({ real: document.querySelectorAll('.mz-gc-live[data-tab="1"][data-shown="1"]').length, pictures: [...document.querySelectorAll('.mz-wn')].filter((e) => e.style.display !== "none" && e.style.visibility !== "hidden" && e.querySelector('.mz-wn-shot')).length, waiting: [...document.querySelectorAll('.mz-wn')].filter((e) => e.style.display !== "none" && e.style.visibility !== "hidden" && !e.querySelector('.mz-wn-shot')).length, moving: document.getAnimations().filter((a) => a.playState === "running").length, movingInPictures: document.getAnimations().filter((a) => a.playState === "running" && a.effect?.target?.closest?.('.mz-wn-shot')).length })`);
      console.log("windows in the view:", seen);
      if (argv.includes("--prof")) await traced(c, "windows in view, first 8 s"); // what the page does while they sit still
      await measure("windows in view, still");
      talk(); await sleep(1500);
      await measure(`windows in view, ${CFG.writing} writing`);
    }
  } else {
  await measure("board alone, still");
  talk(); await sleep(1500);
  await measure(`board alone, ${CFG.writing} chats streaming`);
  }
  if (CFG.mode !== "none" && !REAL) {
    await addCards(c); await sleep(500);
    await measure("cards, streaming, none shown");
    await c.evaluate("window.__grid.paused = false; window.__grid.kick()");
    await measure(`cards, ${CFG.writing} writing`);
  }
  await hush(); await c.close();
}
if (opt("out")) writeFileSync(opt("out"), JSON.stringify({ cfg: CFG, screen: SCREEN, cpu: CPU, gpu, board: bx, rows, cpuRows }, null, 1));
// The questions are left waiting (they keep their review cards for the next run); the asks still open hold the process up.
if (REVIEWS) process.exit(0);
