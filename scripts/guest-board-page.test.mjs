// A shared board's guest page (src/guest/board.ts) run whole, on a stand-in for the browser and the host: what a guest sees
// follows the board, and what they drew isn't lost.
import test, { after, afterEach } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "vite";

const vite = await createServer({ server: { middlewareMode: true, hmr: false, ws: false }, appType: "custom", logLevel: "error", optimizeDeps: { noDiscovery: true } });
after(() => vite.close());
const later = globalThis.setTimeout, waiting = new Set();
/** A page that is gone does nothing more: one that waits to try its host again (5 s) would find the next page's, and draw on it. */
const gone = () => { waiting.forEach(clearTimeout); waiting.clear(); };
afterEach(async () => { Stream.all.forEach((s) => s.send("ended")); await sleep(20); gone(); });

const sleep = (ms) => new Promise((ok) => later(ok, ms));
const until = async (what, why) => { for (let i = 0; i < 200; i++) { if (what()) return; await sleep(20); } assert.fail(why); };
const store = () => { const m = new Map(); return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => void m.set(k, String(v)), removeItem: (k) => void m.delete(k) }; };
class Heard { on = {}; addEventListener(n, f) { (this.on[n] ??= []).push(f); } removeEventListener() {} fire(n, e = {}) { for (const f of this.on[n] ?? []) f(e); } }
class El extends Heard {
  constructor(tag) { super(); this.tag = tag; }
  classes = new Set(); children = []; attrs = {}; style = {}; value = ""; textContent = ""; disabled = false; clientWidth = 800; clientHeight = 600; offsetWidth = 10; offsetHeight = 10; painted = [];
  classList = { add: (c) => this.classes.add(c), remove: (c) => this.classes.delete(c), contains: (c) => this.classes.has(c), toggle: (c, on = !this.classes.has(c)) => void (on ? this.classes.add(c) : this.classes.delete(c)) };
  setAttribute(k, v) { this.attrs[k] = v; }
  getAttribute(k) { return this.attrs[k] ?? null; }
  append(...l) { for (const e of l) { e.parent = this; this.children.push(e); } }
  insertBefore(e, at) { e.remove(); e.parent = this; this.children.splice(at ? this.children.indexOf(at) : this.children.length, 0, e); }
  replaceChildren(...l) { if (this.children.includes(document.activeElement)) document.activeElement = document.body; this.children = l; }
  click() {} setPointerCapture() {} closest() { return null; }
  /** Taken out, or moved, it loses the focus. */
  remove() { const l = this.parent?.children ?? [], i = l.indexOf(this); if (i < 0) return; l.splice(i, 1); this.parent = null; if (document.activeElement === this) document.activeElement = document.body; }
  focus() { document.activeElement = this; }
  getBoundingClientRect() { return { left: 0, top: 0 }; }
  getContext() { const l = this.painted; return new Proxy({}, { get: (o, k) => o[k] ?? (k === "measureText" ? (s) => ({ width: s.length * 8 }) : k === "getTransform" ? () => ({ a: 1 }) : (...a) => void l.push([k, ...a])), set: (o, k, v) => { o[k] = v; l.push([k, v]); return true; } }); }
}
/** The page's event stream, as the host writes it. One that is over takes no more. */
class Stream {
  static all = [];
  constructor(signal) { this.body = new ReadableStream({ start: (c) => { this.to = c; } }); signal.addEventListener("abort", () => this.end()); Stream.all.push(this); }
  send(n, d = {}) { if (this.to) this.to.enqueue(new TextEncoder().encode(`event: ${n}\ndata: ${JSON.stringify(d)}\n\n`)); }
  end() { this.to?.close(); this.to = null; }
}

/** A host with one board, as the guest routes answer. `down`: it can't be reached. `out`: the invite has ended. */
const host = (board = {}) => ({ board: { id: "b", title: "Plan", paper: "plain", paperColor: "", unit: "px", scale: 1, pages: [], items: [], updatedAt: 1, ...board }, joins: 0, saves: [], down: false, out: false, canEdit: true });
const line = (u, y = 0) => ({ t: "stroke", c: "ink", w: 3, u, p: [0, y, 0.5, 40, y, 0.5] });

/** The page opened afresh. `kept`: this tab's and this browser's storage, for a reload. */
async function open(h, { local = store(), session = store(), joined = true } = {}) {
  const els = new Map(), page = new Heard();
  gone();
  globalThis.setTimeout = (f, ms) => { const t = later(() => { waiting.delete(t); f(); }, ms); waiting.add(t); return t; };
  Stream.all = [];
  if (joined && !local.getItem("mz-guest-board")) local.setItem("mz-guest-board", JSON.stringify({ token: "t".repeat(32), code: "ABCD-EFGH-JKMN" }));
  const doc = { documentElement: new El("html"), body: new El("body"), fonts: { status: "loaded", ready: Promise.resolve() }, createElement: (t) => (t === "input" ? (page.picked = new El(t)) : new El(t)), getElementById: (id) => els.get(id) ?? (els.set(id, new El(id)), els.get(id)), addEventListener() {}, visibilityState: "visible" };
  doc.activeElement = doc.body;
  const answer = (status, body) => ({ ok: status < 400, status, headers: new Headers(), json: async () => body });
  Object.assign(globalThis, {
    document: doc, localStorage: local, sessionStorage: session, devicePixelRatio: 1, location: { search: "", hash: "", pathname: "/guest/board", replace() {}, assign: () => page.fire("pagehide"), reload() {} },
    matchMedia: () => page, addEventListener: (n, f) => page.addEventListener(n, f), removeEventListener() {}, requestAnimationFrame: (f) => setTimeout(f, 0), prompt: () => page.typed,
    fetch: async (url, { method = "GET", body, headers = {}, signal } = {}) => {
      h.last = headers.Authorization; (h.asked ??= []).push(url);
      await sleep(1);
      if (h.down) throw new TypeError("Failed to fetch");
      const path = url.replace("/api/guest", ""), sent = typeof body === "string" ? JSON.parse(body) : body;
      if (path === "/join") { h.joins++; return answer(201, { token: "t".repeat(32), chatId: "c", boardId: "b" }); }
      if (h.out) return answer(401, { error: "this invite has ended" });
      if (path === "/events") return { ...answer(200), body: new Stream(signal).body };
      const me = { me: { id: h.id ?? "ana", name: "Ana", canEdit: h.canEdit }, people: [] };
      if (path === "/board" && method === "PUT") { if (sent.baseRev !== h.board.updatedAt) return answer(409, { error: "stale: saved since" }); h.saves.push(sent); Object.assign(h.board, { items: sent.items, pages: sent.pages, updatedAt: h.board.updatedAt + 1 }); return answer(200, { rev: h.board.updatedAt }); }
      if (path === "/board") return answer(200, { ...me, board: structuredClone(h.board) });
      return answer(200, path === "/messages" ? [] : me);
    },
  });
  globalThis.window = globalThis;
  delete globalThis.__guestBoard;
  vite.moduleGraph.invalidateAll();
  await vite.ssrLoadModule("/src/guest/board.ts");
  const $ = (id) => doc.getElementById(id), at = (type, x, y, more) => $("cv").fire(type, { type, pointerId: 1, pointerType: "mouse", isPrimary: true, button: 0, clientX: x, clientY: y, ...more });
  const p = { $, page, local, session, at, es: () => Stream.all.at(-1), items: () => globalThis.__guestBoard?.items ?? [], tools: () => $("tools").children, tool: (label) => $("tools").children.find((b) => b.textContent === label),
    draw: (y) => { at("pointerdown", 10, y); at("pointermove", 60, y); at("pointerup", 60, y); } };
  if (joined) await until(() => p.tools().length && globalThis.__guestBoard, "the board never opened");
  return p;
}
const strokes = (l) => l.filter((i) => i.t === "stroke").length;

test("a double tap on Join joins once", async () => {
  const h = host(), p = await open(h, { joined: false });
  p.$("name").value = "Ana"; p.$("code").value = "ABCD-EFGH-JKMN";
  const e = { preventDefault() {} };
  p.$("joinForm").onsubmit(e); p.$("joinForm").onsubmit(e);
  await until(() => globalThis.__guestBoard, "never in");
  await sleep(50);
  assert.equal(h.joins, 1);
  assert.equal(Stream.all.length, 1);
});

test("a stream that drops opens again, with the invite sent as every other call sends it", async () => {
  const h = host(), p = await open(h);
  p.es().end();
  for (let i = 0; i < 3 && Stream.all.length < 2; i++) await sleep(1500);
  assert.equal(Stream.all.length, 2);
  assert.ok(h.asked.includes("/api/guest/events") && !h.asked.some((u) => u.includes("t".repeat(32))));
});

test("a page that slept through the end of the share says so by itself", async () => {
  const h = host(), p = await open(h);
  h.out = true;
  p.es().end();
  await until(() => !p.$("ended").classes.has("hidden") && p.$("room").classes.has("hidden"), "the board stays on the screen, and nothing says it ended");
});

test("a host that can't be reached is said, and no longer once it answers", async () => {
  const h = host(), p = await open(h);
  h.down = true;
  p.es().end();
  await until(() => /reach the host/.test(p.$("notice").textContent) && !p.$("notice").classes.has("hidden"), "nothing says the host is away");
  h.down = false;
  await until(() => Stream.all.length === 2, "never opened again");
  p.es().send("ready");
  await until(() => p.$("notice").classes.has("hidden"), "still says so");
});

test("what the host changes about the board itself shows: its pages, name and paper, and the page in front stays", async () => {
  const h = host({ pages: [{ id: "p1", name: "One" }, { id: "p2", name: "Two" }], items: [line("a")] }), p = await open(h);
  p.tool("Two").onclick();
  Object.assign(h.board, { title: "New name", paper: "grid", pages: [{ id: "p1", name: "One" }, { id: "p9", name: "Between" }, { id: "p2", name: "Two" }], updatedAt: 5 });
  p.es().send("boards-changed");
  await until(() => p.tool("Between"), "the new page has no button");
  assert.equal(p.tool("Two").getAttribute("aria-pressed"), "true", "the page in front is another one now");
  assert.equal(p.$("title").textContent, "New name");
});

test("what was drawn while the host was away is there after a reload, and goes when it answers", async () => {
  const h = host({ items: [line("a")] }), p = await open(h);
  h.down = true;
  p.draw(100);
  await sleep(400);
  p.page.fire("pagehide");
  h.board.items = [line("a"), line("host", 9)]; h.board.updatedAt = 7; h.down = false;
  const again = await open(h, p);
  await until(() => h.saves.length, "the stroke is lost");
  assert.equal(strokes(h.board.items), 3);
  assert.equal(strokes(again.items()), 3);
  // Nothing waits any more: another reload draws nothing twice.
  again.page.fire("pagehide");
  await open(h, again);
  await sleep(300);
  assert.equal(strokes(h.board.items), 3);
});

test("a picture shows as soon as it has come, not at the next touch", async () => {
  const pics = [];
  globalThis.Image = class { complete = false; naturalWidth = 0; naturalHeight = 0; constructor() { pics.push(this); } };
  const h = host({ items: [{ t: "image", u: "i", x: 0, y: 0, w: 50, h: 50, src: "data:image/png;base64,AAAA" }] }), p = await open(h);
  await sleep(100);
  p.$("cv").painted.length = 0;
  Object.assign(pics[0], { complete: true, naturalWidth: 2, naturalHeight: 2 }).onload();
  await sleep(50);
  assert.ok(p.$("cv").painted.some(([k]) => k === "drawImage"), "still an empty box");
});

test("a board is drawn for a guest in its own paper colour, unit and scale", async () => {
  const h = host({ paper: "plain", paperColor: "#112233", unit: "mm", scale: 0.5, items: [{ t: "dim", u: "d", c: "ink", w: 2, x1: 0, y1: 0, x2: 200, y2: 0, off: 0 }] }), p = await open(h);
  await sleep(50);
  const words = p.$("cv").painted.filter(([k]) => k === "fillText").map(([, s]) => s);
  assert.deepEqual(words.map((s) => s.trim()), ["100.0 mm"]);
  assert.equal(p.$("cv").style.backgroundColor, "#112233");
});

test("the keyboard stays on the button that was pressed", async () => {
  const p = await open(host());
  p.tool("Red").focus();
  p.tool("Red").onclick();
  assert.equal(document.activeElement.textContent, "Red");
  assert.equal(document.activeElement, p.tool("Red"));
});

test("a toolbar button stays the same one, pressed or not, while others come and go beside it", async () => {
  const p = await open(host({ items: [{ t: "note", u: "a", x: 0, y: 0, w: 180, h: 120, s: "hi", bg: "#ffe58a" }] })), labels = () => p.tools().map((b) => b.textContent), was = [...p.tools()], words = labels();
  assert.equal(p.tool("Black").attrs["aria-pressed"], "true");
  p.tool("Red").onclick();
  assert.deepEqual([p.tool("Black"), p.tool("Red")].map((b) => b.attrs["aria-pressed"]), ["false", "true"]);
  p.tool("Select").focus();
  p.tool("Select").onclick();
  p.at("pointerdown", 400, 300); p.at("pointerup", 400, 300);
  assert.deepEqual(labels(), words.flatMap((w) => (w === "+ Page" ? ["Delete", w, "Front"] : [w])));
  p.tool("+ Page").onclick();
  assert.deepEqual(labels(), [...words, "Page 1", "Page 2"]);
  assert.ok(was.every((b) => p.tools().includes(b)));
  assert.equal(document.activeElement, p.tool("Select"));
});

test("the view is not another board's", async () => {
  const h = host({ items: [line("a")] }), p = await open(h);
  p.session.setItem("mzGuestBack", JSON.stringify({ view: { x: 9999, y: 9999, z: 3 }, page: 0, me: "ben" }));
  await open(h, p);
  assert.notEqual(globalThis.__guestBoard.view.x, 9999);
});

test("a line begun as the host made the guest view-only goes, and is not left as if it were on the board", async () => {
  const h = host(), p = await open(h);
  p.at("pointerdown", 10, 10); p.at("pointermove", 60, 10);
  h.canEdit = false;
  p.es().send("share-presence", { people: [], changed: true });
  await until(() => p.tool("Pen").disabled, "never told");
  await sleep(50);
  assert.equal(strokes(p.items()), 0);
});

test("the ink follows the device from light to dark", async () => {
  const p = await open(host());
  await sleep(50);
  p.$("cv").painted.length = 0;
  p.page.fire("change");
  await sleep(50);
  assert.ok(p.$("cv").painted.length);
});

test("two tabs on two boards each come back to their own", async () => {
  const kept = (c) => JSON.stringify({ token: c.repeat(32), code: `${c.repeat(4)}-EFGH-JKMN` }), local = store(), one = store();
  one.setItem("mz-guest-board", kept("A")); local.setItem("mz-guest-board", kept("B"));
  const h = host(), p = await open(h, { local, session: one });
  assert.equal(h.last, `Bearer ${"A".repeat(32)}`);
  p.es().send("ended");
  await until(() => !one.getItem("mz-guest-board"), "its own invite is still here");
  assert.equal(local.getItem("mz-guest-board"), kept("B"), "the other tab's invite is kept");
});

test("a question typed and not sent is there after a reload, until it is sent", async () => {
  const h = host(), p = await open(h);
  p.$("text").value = "how wide is it?";
  p.page.fire("pagehide");
  const again = await open(h, p);
  await until(() => again.$("text").value === "how wide is it?", "the question is gone");
  again.$("text").value = "";
  again.page.fire("pagehide");
  await sleep(50);
  const third = await open(h, again);
  await sleep(50);
  assert.equal(third.$("text").value, "");
});

test("a picture that can't be sent says so plainly, and the end of the share ends the page", async () => {
  let unpacked = 0;
  globalThis.createImageBitmap = async () => (unpacked++, { width: 10, height: 10, close: () => unpacked-- });
  const h = host(), p = await open(h);
  const send = async () => { p.tool("Picture").onclick(); p.page.picked.files = [new Blob(["x"])]; await p.page.picked.onchange(); };
  h.down = true;
  await send();
  assert.match(p.$("notice").textContent, /^Couldn't reach the host/);
  Object.assign(h, { down: false, out: true });
  await send();
  assert.equal(unpacked, 0, "a picture left unpacked in memory");
  assert.ok(!p.$("ended").classes.has("hidden"));
});

test("the answers already in the Ask panel stay put while a new one is written", async () => {
  const p = await open(host()), msg = (id, content) => ({ type: "assistant_saved", message: { id, role: "assistant", content } });
  p.es().send("stream", { event: msg("one", "first words") });
  await until(() => p.$("log").children.length === 1, "never drawn");
  const first = p.$("log").children[0];
  p.es().send("stream", { event: { type: "assistant_start" } });
  p.es().send("stream", { event: { type: "token", delta: "more" } });
  await until(() => p.$("log").children.length === 2, "never drawn");
  assert.equal(p.$("log").children[0], first);
  assert.equal(p.$("log").attrs["aria-busy"], "true");
  p.es().send("stream", { event: { type: "done" } });
  await until(() => p.$("log").attrs["aria-busy"] === "false", "still busy");
});

test("a step without words is no answer of its own in the Ask panel, only the one being worked on (T459)", async () => {
  const p = await open(host()), send = (event) => p.es().send("stream", { event });
  const said = () => p.$("log").children.map((d) => d.children[1].textContent);
  for (const id of ["s1", "s2"]) {
    send({ type: "assistant_start", messageId: id });
    send({ type: "tool_call_start", name: "smart_search" });
    send({ type: "assistant_saved", message: { id, role: "assistant", content: "", steps: ["smart_search"] } });
  }
  await until(() => p.$("log").children.length > 0, "never drawn");
  assert.deepEqual(said(), ["…"]);
  send({ type: "assistant_start", messageId: "a" });
  send({ type: "token", delta: "the answer" });
  await until(() => said().includes("the answer"), "never drawn");
  assert.deepEqual(said(), ["the answer"]);
  send({ type: "done" });
  await until(() => p.$("log").attrs["aria-busy"] === "false", "still busy");
  assert.deepEqual(said(), ["the answer"]);
});
