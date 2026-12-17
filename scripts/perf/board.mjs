// What happens inside a board, timed: `perf.mjs <binary> --board full,huge`. Every step is real input sent through the
// browser (a pen at 240 reports a second with pressure, fingers, a wheel, keys), never a call into the app.
import { SCREENS } from "./chromium.mjs";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const FINE = 1000 / 240; // ms between a pen's reports

// ── The boards. The same strokes each time: a seeded generator. ──
let seed = 11; const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
const r2 = (n) => Math.round(n * 100) / 100, r3 = (n) => Math.round(n * 1000) / 1000;
/** A written word: 24 to 90 samples, about what a pen leaves in a quarter of a second. */
const word = (x, y) => {
  const p = [], n = 24 + Math.floor(rnd() * 67); let a = rnd() * 6;
  for (let i = 0; i < n; i++) { a += 0.42 + (rnd() - 0.5) * 0.4; p.push(r3(x + (i * 62) / n + Math.cos(a) * 5), r3(y + Math.sin(a) * 9), r2(0.35 + rnd() * 0.35)); }
  return { t: "stroke", c: ["ink", "ink", "ink", "#e5484d", "#4f6bff"][Math.floor(rnd() * 5)], w: 2.2, p };
};
const words = (n, across, x = 0, y = 0) => Array.from({ length: n }, (_, i) => word(x + (i % across) * 84, y + Math.floor(i / across) * 36));
const note = (i, x, y) => ({ t: "note", id: `n${i}`, x, y, w: 190, h: 190, s: `Note ${i}: what to do about the beam`, bg: "#ffe58a", c: "ink" });
const box = (i, x, y) => ({ t: "shape", id: `s${i}`, k: i % 2 ? "rect" : "ellipse", c: "ink", w: 3, x1: x, y1: y, x2: x + 130, y2: y + 80, s: `Box ${i}` });
const link = (a, b) => ({ t: "shape", k: "arrow", he: "closed", c: "ink", w: 2, x1: 0, y1: 0, x2: 10, y2: 10, a: `s${a}`, b: `s${b}` });
/** Writing with a bit of everything on and round it: highlighter, notes with ink on them, tied boxes, type, maths, pictures. */
const everything = (n, across) => {
  const down = Math.ceil(n / across) * 36, wide = across * 84, at = (i, k) => [(i % k) * (wide / k), down + 60 + Math.floor(i / k) * 220];
  return [
    ...Array.from({ length: 12 }, (_, i) => ({ t: "image", x: (i * wide) / 12, y: -620, w: 400, h: 566, src: "PICTURE" })),
    ...words(n - 120, across),
    ...Array.from({ length: 30 }, (_, i) => ({ t: "stroke", c: "#ffd43b", w: 18, e: true, p: Array.from({ length: 20 }, (_, k) => [(i % 6) * 500 + k * 20, 20 + Math.floor(i / 6) * 252, 0.5]).flat() })),
    ...Array.from({ length: 40 }, (_, i) => note(i, ...at(i, 14))),
    ...words(90, 30, 12, down + 130),
    ...Array.from({ length: 40 }, (_, i) => box(i, at(i, 14)[0], down + 920 + Math.floor(i / 14) * 130)),
    ...Array.from({ length: 30 }, (_, i) => link(i, i + 1)),
    ...Array.from({ length: 20 }, (_, i) => ({ t: "text", c: "ink", x: (i % 10) * 330, y: down + 780 + Math.floor(i / 10) * 50, size: 18, s: `Line ${i} of the working, in type` })),
    ...Array.from({ length: 12 }, (_, i) => ({ t: "math", c: "ink", x: i * 270, y: down + 710, size: 22, s: `\\frac{x^2 + ${i}}{\\sqrt{1 + x}} = y_{${i}}` })),
  ];
};
export const BOARDS = {
  empty: { items: () => [] },
  page: { items: () => [...words(150, 12), ...Array.from({ length: 8 }, (_, i) => box(i, 1060, i * 100)), ...Array.from({ length: 6 }, (_, i) => ({ t: "text", c: "ink", x: 0, y: 500 + i * 40, size: 18, s: `Line ${i} of the working, in type` }))] },
  full: { items: () => [...words(1500, 40), ...Array.from({ length: 24 }, (_, i) => note(i, (i % 12) * 210, 1400 + Math.floor(i / 12) * 210)), ...Array.from({ length: 30 }, (_, i) => box(i, (i % 15) * 170, 1850 + Math.floor(i / 15) * 120))] },
  huge: { items: () => words(10000, 100) },
  mixed: { items: () => [...Array.from({ length: 60 }, (_, i) => ({ t: "math", c: "ink", x: (i % 6) * 260, y: Math.floor(i / 6) * 90, size: 22, s: `\\int_0^{${i}} \\frac{x^2 + ${i}}{\\sqrt{1 + x}}\\,dx = y_{${i}}` })), ...Array.from({ length: 80 }, (_, i) => note(i, 1700 + (i % 10) * 210, Math.floor(i / 10) * 210)), ...Array.from({ length: 80 }, (_, i) => box(i, (i % 10) * 170, 1000 + Math.floor(i / 10) * 120)), ...Array.from({ length: 79 }, (_, i) => link(i, i + 1))] },
  pictures: { items: () => [...Array.from({ length: 24 }, (_, i) => ({ t: "image", x: (i % 8) * 620, y: Math.floor(i / 8) * 860, w: 595, h: 842, src: "PICTURE" })), ...words(300, 40, 20, 40)] },
  busy: { items: () => everything(1500, 40) },
  crowded: { items: () => everything(10000, 100) },
  book: { pages: 40, items: () => Array.from({ length: 40 }, (_, p) => words(150, 12).map((s) => (p ? { ...s, pg: `p${p}` } : s))).flat() },
};
/** SQL that puts `n` fresh copies of a board in the profile: bb-<name>-1… */
export function seedBoards(names, n, picture) {
  const q = (s) => `'${s.replaceAll("'", "''")}'`, out = ["PRAGMA trusted_schema=ON;", "BEGIN;", "DELETE FROM boards WHERE id LIKE 'bb-%';"];
  for (const name of names) {
    seed = 11;
    const b = BOARDS[name], items = q(JSON.stringify(b.items()).replaceAll("PICTURE", picture));
    for (let i = 1; i <= n; i++) out.push(`INSERT INTO boards(id,title,items,paper,pages,created_at,updated_at) VALUES('bb-${name}-${i}','Bench ${name} ${i}',${items},'dots',${b.pages ? q(JSON.stringify(Array.from({ length: b.pages }, (_, p) => ({ id: `p${p}`, name: `Page ${p + 1}` })))) : "'[]'"},1,1);`);
  }
  return [...out, "COMMIT;"].join("\n");
}

/** Put in before the page loads: every canvas made, on the page or not, so what they hold can be added up. */
export const CANVASES = `(() => { const all = [], made = document.createElement; document.createElement = function (...a) { const e = made.apply(this, a); if (e instanceof HTMLCanvasElement) all.push(new WeakRef(e)); return e; };
  window.__canvasMB = () => all.reduce((n, r) => { const c = r.deref(); return n + (c ? c.width * c.height * 4 : 0); }, 0) / 1048576; })();`;

// ── In the page: what each frame cost, and how long after the pen its ink was handed over. ──
const PAGE = `(() => { if (window.__bench) return; window.__bench = { on: false, frames: [], ink: [], first: null, gaps: [], down: 0, up: 0, drawn: 0 };
  const b = window.__bench, now = () => performance.now(), port = new MessageChannel(); let last = 0, drew = 0, from = 0, pend = [];
  // A frame's cost: from its start to the next one's (nothing caps them). Frames in which the board drew, and any late one, count; the idle ones between don't.
  const draws = () => { const d = window.__boardDrawMs; if (!d) return false; const had = d.length > 0; d.length = 0; return had; };
  // Chromium drops to 60 frames a second once a frame has nothing new to show: a speck that moves keeps it going flat out.
  const speck = document.createElement("div"); speck.style.cssText = "position:fixed;left:0;bottom:0;width:2px;height:2px;background:#888;will-change:transform;pointer-events:none"; document.body.append(speck); let k = 0;
  /** What came in before by is on its way to the screen, if the board drew since. */
  const look = (by) => { const d = draws(), live = b.inked; drew = drew || d || live; if (d) b.draws++; b.inked = false; if (!(d || live) || !pend.length) return; const t = now(), late = pend.filter((p) => p[1] > by); for (const p of pend) if (p[1] <= by) { b.ink.push(+(t - p[0]).toFixed(2)); if (b.first === 0) b.first = b.ink.at(-1); } pend = late; };
  // A message comes after the frame is handed over; a page busy frame after frame gets to it late, so the next frame looks too.
  const tick = () => { const t = now(); look(last); speck.style.transform = "translateX(" + (k ^= 1) + "px)"; if (b.on && last) { const g = t - last; if (drew || g > 4.17) b.frames.push(+g.toFixed(2)); if (b.down) b.gaps.push([last, g]); if (drew) b.drawn = t; } last = t; drew = false; requestAnimationFrame(tick); queueMicrotask(() => port.port2.postMessage(0)); };
  port.port1.onmessage = () => look(Infinity);
  requestAnimationFrame(tick);
  // Raw reports paint the line straight away, between frames: the canvas says when.
  const fill = CanvasRenderingContext2D.prototype.fill; CanvasRenderingContext2D.prototype.fill = function (...a) { if (this.canvas.classList.contains("pointer-events-none")) b.inked = true; return fill.apply(this, a); };
  const take = (e) => { if (!b.on || !e.target.closest || !e.target.closest("[data-board-tab]")) return; if (e.type === "pointerdown") b.first = 0; if (e.buttons || e.type === "wheel") pend.push([e.timeStamp, now()]); };
  for (const k of ["pointerdown", "pointerrawupdate", "wheel"]) addEventListener(k, take, { capture: true, passive: true });
  addEventListener("pointerdown", (e) => { if (b.on && !b.down) b.down = e.timeStamp; }, true);
  addEventListener("pointerup", (e) => { if (b.on) b.up = e.timeStamp; }, true);
  /** The longest the page stood still within ms of t: what taking hold, or letting go, costs. */
  const stall = (t, ms) => (t ? Math.max(0, ...b.gaps.filter(([at, g]) => at + g > t && at < t + ms).map(([, g]) => g)) : null);
  b.start = () => { b.gaps = []; b.down = b.up = b.drawn = 0; b.draws = 0; b.frames = []; b.ink = []; b.first = null; pend = []; last = 0; window.__boardDrawMs ??= []; window.__boardDrawMs.length = 0; b.on = true; };
  b.stop = () => { b.on = false; return { frames: b.frames, ink: b.ink, first: b.first || null, grab: stall(b.down, 150), drop: stall(b.up, 600), sharp: b.up ? b.drawn - b.up : null }; };
})()`;

/** Plays the steps on board `id` in the browser `b`; gives [{ k: "board", name, frames, ink, first }]. */
export async function playBoard(b, { id, api, screen, prof, only, soak }) {
  const { cdp } = b, out = [], W = SCREENS[screen].width, H = SCREENS[screen].height;
  await api("/layout/show", "POST", { tab: `board:${id}`, show: "tab" });
  const tab = `[data-board-tab="${id}"]`;
  for (let i = 0; i < 100 && !(await b.evaluate(`!!document.querySelector('${tab} canvas')?.width`)); i++) await sleep(100);
  await b.evaluate(PAGE);
  await sleep(2500);
  const bx = await b.evaluate(`(()=>{const r=document.querySelector('${tab} canvas').getBoundingClientRect();return [r.x,r.y,r.width,r.height]})()`);
  if (!bx) throw new Error("the board never opened: " + id);
  const cx = Math.round(bx[0] + bx[2] / 2), cy = Math.round(bx[1] + bx[3] / 2), span = Math.min(bx[2], bx[3]) * 0.35;

  // Sent at the pen's own pace and not waited for, so a busy page falls behind and the browser gathers reports up, as with a real pen.
  let sent = [];
  const send = (m, p) => sent.push(cdp(m, p).catch((e) => console.error("  " + e.message)));
  const settle = async () => { await Promise.all(sent); sent = []; };
  const pace = async (n, every, f) => { const t0 = performance.now(); for (let i = 0; i < n; i++) { const due = t0 + i * every, w = due - performance.now(); if (w > 1) await sleep(w); f(i); } };
  const pen = (type, x, y, force = 0.5, extra = {}) => send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1, pointerType: "pen", force: type === "mouseReleased" ? 0 : force, ...extra });
  const hover = (x, y) => send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none", buttons: 0, pointerType: "pen" });
  /** The pen down along `at(0…1)` for `ms`. */
  const stroke = async (ms, at) => {
    const n = Math.max(2, Math.round(ms / FINE)), p0 = at(0);
    hover(p0[0], p0[1]); pen("mousePressed", p0[0], p0[1], 0.3);
    await pace(n, FINE, (i) => { const [x, y] = at((i + 1) / n); pen("mouseMoved", x, y, 0.35 + 0.3 * Math.sin(i / 25) ** 2); });
    const e = at(1); pen("mouseReleased", e[0], e[1]); await settle();
  };
  const wheel = (x, y, dx, dy, modifiers = 0) => send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: dx, deltaY: dy, modifiers });
  const fingers = (type, pts) => send("Input.dispatchTouchEvent", { type, touchPoints: pts.map(([x, y], id) => ({ x, y, id, radiusX: 5, radiusY: 5 })) });
  const key = async (k, code = k, modifiers = 0) => { const o = { key: k, code, modifiers, windowsVirtualKeyCode: k.length === 1 ? k.toUpperCase().charCodeAt(0) : undefined }; await cdp("Input.dispatchKeyEvent", { type: "rawKeyDown", ...o }); await cdp("Input.dispatchKeyEvent", { type: "keyUp", ...o }); };
  const tool = async (k) => { await b.evaluate(`document.querySelector('${tab}').focus()`); await key(k, "Key" + k.toUpperCase()); await sleep(150); };
  const CTRL = 2, SHIFT = 8;
  const steps = new Map();
  const step = (name, run, ready) => steps.set(name, { run, ready });
  const rec = async (name, run) => {
    const here = prof === name;
    if (here) { await cdp("Profiler.enable"); await cdp("Profiler.setSamplingInterval", { interval: 150 }); await cdp("Profiler.start"); }
    await b.evaluate("window.__bench.start()");
    const took = await run(); await settle(); // some steps are a wait: how long, in ms
    await sleep(700); // the save that follows, and the sharp set after a zoom, are felt too
    const r = await b.evaluate("window.__bench.stop()");
    if (here) printProfile(await cdp("Profiler.stop"), name);
    if (typeof took === "number") r.first = took;
    out.push({ k: "board", name, ...r });
  };
  const curve = (t) => [cx - span + 2 * span * t, cy + Math.sin(t * 14) * span * 0.5];
  const scrub = (t) => [cx - span + 2 * span * t, cy - span * 0.4 + Math.sin(t * 60) * span * 0.15];

  const home = async () => { await b.evaluate(`document.querySelector('${tab}').focus()`); await key("Escape"); await key("Escape"); await key("0", "Digit0", CTRL); await sleep(700); };
  const pick = (k) => async () => { await home(); await tool(k); };
  step("draw a long stroke", () => stroke(3000, curve), pick("p"));
  step("30 quick strokes", async () => { for (let i = 0; i < 30; i++) { const x = cx - span + (i % 10) * span * 0.2, y = cy - 120 + Math.floor(i / 10) * 60; await stroke(60, (t) => [x + t * 50, y + Math.sin(t * 6) * 16]); await sleep(50); } });
  step("save while drawing", async () => { await stroke(50, (t) => [cx - 200 + t * 30, cy + 200]); await stroke(4000, curve); });
  step("highlighter", () => stroke(2000, curve), pick("h"));
  step("rub out", () => stroke(2000, scrub), pick("e"));
  step("undo", async () => key("z", "KeyZ", CTRL));
  step("redo", async () => key("y", "KeyY", CTRL));
  step("10 undos", async () => { for (let i = 0; i < 10; i++) { await key("z", "KeyZ", CTRL); await sleep(30); } });
  step("10 redos", async () => { for (let i = 0; i < 10; i++) { await key("y", "KeyY", CTRL); await sleep(30); } });
  const ring = (t) => [cx + Math.cos(t * 6.4) * 260, cy + Math.sin(t * 6.4) * 180];
  step("lasso", () => stroke(1200, ring), pick("g"));
  step("drag a few", () => stroke(1500, (t) => [cx + t * 220, cy + Math.sin(t * 6) * 80]));
  step("drag everything", () => stroke(1500, (t) => [cx + t * 300, cy + Math.sin(t * 6) * 90]), async () => { await home(); await key("a", "KeyA", CTRL); await sleep(400); });
  step("pan with the wheel", () => pace(240, 8.3, (i) => wheel(cx, cy, i < 120 ? 14 : -14, i < 120 ? 9 : -9)), home);
  step("pan with a finger and let go", async () => { for (let k = 0; k < 4; k++) { const d = k % 2 ? -1 : 1; fingers("touchStart", [[cx, cy]]); await pace(50, 8.3, (i) => fingers("touchMove", [[cx + d * i * 9, cy + d * i * 5]])); fingers("touchEnd", []); await settle(); await sleep(700); } });
  step("pinch out and in", async () => { const at = (d) => [[cx - d, cy - d / 2], [cx + d, cy + d / 2]]; fingers("touchStart", at(300)); await pace(240, 8.3, (i) => fingers("touchMove", at(300 - 260 * Math.sin((i / 239) * Math.PI)))); fingers("touchEnd", []); }, home);
  step("wheel zoom from far to near", async () => { for (let i = 0; i < 24; i++) { wheel(cx + 60, cy + 90, 0, i < 8 ? 120 : i < 18 ? -120 : 120, CTRL); await sleep(90); } }, home);
  step("zoom to fit", async () => key("!", "Digit1", SHIFT), home);
  step("pan with the wheel, zoomed out", () => pace(160, 8.3, (i) => wheel(cx, cy, i < 80 ? 14 : -14, i < 80 ? 9 : -9)));
  step("draw, zoomed out", () => stroke(2000, curve), () => tool("p"));
  step("drag everything, zoomed out", () => stroke(1200, (t) => [cx + t * 300, cy + Math.sin(t * 6) * 90]), async () => { await key("a", "KeyA", CTRL); await sleep(400); });

  // Everything chosen, on the whole board in view: where its handles are on screen.
  const all = async () => {
    await settings({ boardActionBar: "off" }); // in older builds a pen's bar covered the turn handle
    await b.evaluate(`document.querySelector('${tab}').focus()`); await key("Escape"); await key("Escape"); await key("!", "Digit1", SHIFT); await sleep(900); await key("a", "KeyA", CTRL); await sleep(400);
    let { items, updatedAt } = await api(`/boards/${id}`);
    for (let was = -1; was !== updatedAt; ) { was = updatedAt; await sleep(1500); ({ items, updatedAt } = await api(`/boards/${id}`)); } // the last save of a full board comes late
    const v = await b.evaluate("({ ...window.__boardView })"), x = [], y = [];
    for (const it of items) if (!it.pg) { if (it.p) for (let i = 0; i < it.p.length; i += 3) { x.push(it.p[i]); y.push(it.p[i + 1]); } else if (it.x1 !== undefined) { x.push(it.x1, it.x2); y.push(it.y1, it.y2); } else { x.push(it.x, it.x + (it.w ?? 0)); y.push(it.y, it.y + (it.h ?? 0)); } }
    const lo = (l) => l.reduce((m, n) => Math.min(m, n), Infinity), hi = (l) => l.reduce((m, n) => Math.max(m, n), -Infinity), at = (X, Y) => [bx[0] + v.x + X * v.z, bx[1] + v.y + Y * v.z];
    return { corner: at(hi(x), hi(y)), turn: at((lo(x) + hi(x)) / 2, lo(y) - 30 / v.z), mid: at((lo(x) + hi(x)) / 2, (lo(y) + hi(y)) / 2) };
  };
  let box;
  const settings = (o) => api("/settings/app_settings", "PATCH", o), undoAll = async () => { for (let i = 0; i < 2; i++) await key("z", "KeyZ", CTRL); await sleep(1200); };
  step("resize everything", () => stroke(1200, (t) => [box.corner[0] - t * 260, box.corner[1] - t * 160]), async () => { box = await all(); });
  step("turn everything", () => stroke(1200, (t) => [box.turn[0] + Math.sin(t * 1.4) * 220, box.turn[1] + (1 - Math.cos(t * 1.4)) * 160]), async () => { await undoAll(); box = await all(); });
  step("move everything in view", () => stroke(1200, (t) => [box.mid[0] + t * 300, box.mid[1] + Math.sin(t * 6) * 90]), async () => { await undoAll(); box = await all(); });
  step("rub out part of a line", () => stroke(2000, scrub), async () => { await undoAll(); await settings({ boardEraser: "partial" }); await pick("e")(); });
  step("laser", () => stroke(1500, curve), async () => { await settings({ boardEraser: "object" }); await pick("q")(); });
  const typing = (text) => async () => { send("Input.dispatchMouseEvent", { type: "mousePressed", x: cx, y: cy, button: "left", buttons: 1, clickCount: 1 }); send("Input.dispatchMouseEvent", { type: "mouseReleased", x: cx, y: cy, button: "left", buttons: 0, clickCount: 1 }); await settle(); await sleep(250); await pace(text.length, 60, (i) => send("Input.insertText", { text: text[i] })); await settle(); await key("Escape"); };
  step("type words", typing("The beam spans three metres and carries two"), pick("t"));
  step("type maths", typing("so $M = \\frac{wL^2}{8} = 2.4$ kNm"), pick("t"));
  step("an agent adds things while you draw", async () => {
    let on = true;
    const add = (async () => { for (let i = 0; on && i < 5; i++) { const { items, updatedAt } = await api(`/boards/${id}`); await api(`/boards/${id}`, "PATCH", { items: [...items, { t: "note", x: i * 40, y: i * 30, w: 120, h: 90, s: `Agent ${i}`, bg: "#ffe58a", c: "ink" }], baseRev: updatedAt }).catch(() => {}); await sleep(500); } })();
    for (let i = 0; i < 4; i++) { await stroke(600, curve); await sleep(200); } on = false; await add;
  }, pick("p"));
  step("change page", async () => { for (let i = 0; i < 12; i++) { await key(i < 8 ? "PageDown" : "PageUp"); await sleep(120); } }, home);
  step("make the window smaller and bigger", async () => { for (let i = 0; i < 40; i++) { await b.screen({ ...SCREENS[screen], width: W - Math.round(Math.sin((i / 39) * Math.PI) * W * 0.3) }); await sleep(16); } }, home);
  step("present", async () => { await key("F5"); await sleep(500); for (let i = 0; i < 4; i++) { await key("PageDown"); await sleep(150); } await key("Escape"); await sleep(300); }, home);
  step("to a chat and back", async () => { for (let i = 0; i < 3; i++) { await api("/layout/show", "POST", { tab: "chat:pc-200", show: "tab" }); await sleep(300); await api("/layout/show", "POST", { tab: `board:${id}`, show: "tab" }); await sleep(400); } }, home);
  step("a picture of it", async () => { const t0 = performance.now(); await api(`/boards/${id}/snapshot`, "POST", {}).catch((e) => console.error("  " + e.message)); return performance.now() - t0; }, home);
  step("close and open", async () => { await api("/layout/show", "POST", { tab: `board:${id}`, show: "close" }); await sleep(600);
    const seen = b.evaluate("new Promise((ok) => { const t = performance.now(), n = window.__bench.draws, f = () => (window.__bench.draws > n ? ok(performance.now() - t) : requestAnimationFrame(f)); f(); })");
    await api("/layout/show", "POST", { tab: `board:${id}`, show: "tab" });
    const ms = await seen; await sleep(1000); return ms;
  }, home);

  for (const [name, s] of steps) if (!only || only.split(";").includes(name)) { await s.ready?.(); await rec(name, s.run); }
  const memory = async (when) => { await cdp("HeapProfiler.collectGarbage"); await sleep(300); out.push({ k: "memory", name: when, heap: (await cdp("Runtime.getHeapUsage")).usedSize / 1048576, canvas: await b.evaluate("window.__canvasMB?.() ?? 0") }); };
  if (!only) await memory("after the steps");
  // Everything turned and resized 20 times: once taken back each time, once all kept (which is what undo holds).
  if (!only || only.split(";").includes("20 drags")) {
    box = await all(); await memory("before 20 drags");
    const drag = async (i) => { const [x, y] = i % 2 ? box.corner : box.turn, d = i % 4 < 2 ? 1 : -1; await stroke(250, (t) => [x - d * t * 60, y - t * 30]); await sleep(1500); };
    for (let i = 0; i < 20; i++) { await drag(i); await key("z", "KeyZ", CTRL); await sleep(1500); }
    await sleep(2500); await memory("after 20 drags, each taken back");
    for (let i = 0; i < 20; i++) { box = await all(); await drag(i); } // the handles are where the last one left them
    await sleep(2500); await memory("after 20 more, kept (undo holds each)");
    await key("Escape"); await key("Escape"); await sleep(2500); await memory("then nothing chosen");
  }
  if (soak) {
    const until = Date.now() + soak * 60000;
    while (Date.now() < until) for (const [, s] of steps) { if (Date.now() > until) break; await s.ready?.(); await s.run(); await settle(); }
    await home(); await sleep(3000); await memory(`after ${soak} more minutes of all of it`);
  }
  return out;
}

function printProfile({ profile: pf }, name) {
  const self = new Map(), id = new Map(pf.nodes.map((n) => [n.id, n]));
  pf.samples.forEach((s, i) => { const f = id.get(s).callFrame, k = `${f.functionName || "anon"} ${f.url.split("/").pop()}:${f.lineNumber + 1}:${f.columnNumber}`; self.set(k, (self.get(k) ?? 0) + pf.timeDeltas[i] / 1000); });
  console.log(`  where "${name}" goes, ms of its own:\n` + [...self].sort((a, b) => b[1] - a[1]).slice(0, 25).map(([k, v]) => `    ${v.toFixed(1).padStart(8)}  ${k}`).join("\n"));
}
