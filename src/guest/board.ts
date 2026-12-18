// A shared board's guest page (docs/LIVE_SHARING.md, phase 2), served by the API at /guest/board.
// Small on purpose: it is not the app. The guest names themselves, then draws on the one board with a pen,
// notes and text, moves and erases items, and sees everyone's cursors. Saves merge with everyone else's
// (src/lib/boardLive.ts); undo takes back only the guest's own edits. A guest's token works on
// /api/guest/… only.
import { bounds, cleanItems, eraseAt, fitView, hits, moveItem, toBoard, zoomAt, type View } from "@/lib/board";
import { LiveSync, merge3, personColour, withIds } from "@/lib/boardLive";
import { joinPages, newPageId, normPages, splitPages, type BoardPage } from "@/lib/boardPages";
import { paintItem, paintPaper } from "@/components/Board/paint";
import { paintCursors, throttleLast, type SeenCursor } from "@/components/Board/livePaint";
import type { BoardCursor, BoardItem, BoardPaper } from "@/lib/types";
import { keepWho, who } from "./who";

const KEY = "mz-guest-board";
// For a dev page served by Vite: ?api=http://127.0.0.1:port. Served by the app, the API is this page's own origin.
const API = new URLSearchParams(location.search).get("api") ?? "";
const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

type Tool = "pen" | "select" | "note" | "text" | "eraser" | "pan" | "rect" | "ellipse" | "arrow";
interface Person { id: string; name: string; kind: string }

let token = "";
let me = { id: "", name: "", canEdit: true };
let items: BoardItem[] = []; // every page's
let pages: BoardPage[] = normPages();
let page = 0;
let view: View = { x: 0, y: 0, z: 1 };
let paper: BoardPaper = "plain";
let tool: Tool = "pen";
let colour = "ink";
let sel: string[] = [];
const undo: { b: BoardItem[]; a: BoardItem[] }[] = [];
const redo: { b: BoardItem[]; a: BoardItem[] }[] = [];
const cursors = new Map<string, SeenCursor>();
let drag: null | { kind: "pen" | "move" | "erase" | "pan" | "shape"; start: BoardItem[]; from: [number, number]; sx: number; sy: number; v: View; moved?: boolean } = null;
let saveTimer = 0;
let sync: LiveSync;
let es: EventSource | null = null;

const stored = () => { try { return JSON.parse(localStorage.getItem(KEY) ?? "null") as { token: string; code: string } | null; } catch { return null; } };
const store = (v: { token: string; code: string } | null) => { try { if (v) localStorage.setItem(KEY, JSON.stringify(v)); else localStorage.removeItem(KEY); } catch { /* private window */ } };

async function call(method: string, path: string, body?: unknown) {
  const r = await fetch(API + path, { method, headers: { "Content-Type": "application/json", ...(token ? { Authorization: `Bearer ${token}` } : {}) }, body: body === undefined ? undefined : JSON.stringify(body) });
  const j = r.status === 204 ? {} : await r.json().catch(() => ({}));
  if (r.status === 401) { ended(); throw new Error("ended"); }
  if (!r.ok) throw new Error(j.error ?? `HTTP ${r.status}`);
  return j;
}

const pageItems = () => splitPages(items, pages)[page] ?? [];
const pageId = () => (page ? pages[page]?.id ?? null : null);
const ink = () => (matchMedia("(prefers-color-scheme: dark)").matches ? "#ececf0" : "#1d1d1f");
const cv = () => $<HTMLCanvasElement>("cv");

function draw() {
  const c = cv(), ctx = c.getContext("2d")!, dpr = devicePixelRatio || 1;
  if (c.width !== c.clientWidth * dpr || c.height !== c.clientHeight * dpr) { c.width = c.clientWidth * dpr; c.height = c.clientHeight * dpr; }
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, c.width, c.height);
  ctx.setTransform(dpr * view.z, 0, 0, dpr * view.z, dpr * view.x, dpr * view.y);
  ctx.lineCap = ctx.lineJoin = "round";
  paintPaper(ctx, paper, view, c.clientWidth, c.clientHeight, ink());
  const shown = pageItems();
  for (const it of shown) paintItem(ctx, it, ink());
  ctx.strokeStyle = personColour(me.id || "me");
  ctx.lineWidth = 1.5 / view.z;
  for (const u of sel) { const it = shown.find((i) => i.u === u); if (it) { const b = bounds(it); ctx.strokeRect(b[0] - 4, b[1] - 4, b[2] - b[0] + 8, b[3] - b[1] + 8); } }
  paintCursors(ctx, dpr, view, cursors.values(), shown, pageId());
  (window as unknown as { __guestBoard?: unknown }).__guestBoard = { items, cursors: [...cursors.values()].map((x) => x.name), cursorSel: [...cursors.values()].flatMap((x) => x.sel), me, sel, view }; // read by the test scripts
}
let frame = 0;
const redraw = () => { if (!frame) frame = requestAnimationFrame(() => { frame = 0; draw(); }); };

/** One page's items changed by the guest: kept for undo, shown, and saved shortly. */
function commit(next: BoardItem[], before = items) {
  next = withIds(next);
  undo.push({ b: before, a: next });
  if (undo.length > 100) undo.shift();
  redo.length = 0;
  items = next;
  window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(() => sync.save(), 250);
  renderTools();
  redraw();
}
const withPage = (pageList: BoardItem[]) => { const lists = splitPages(items, pages); lists[page] = pageList; return joinPages(lists, pages); };

function step(back: boolean) {
  const ch = (back ? undo : redo).pop();
  if (!ch) return;
  (back ? redo : undo).push(ch);
  items = back ? merge3(ch.a, ch.b, items) : merge3(ch.b, ch.a, items); // only my edit, onto everyone's board as it is now
  sync.save();
  renderTools();
  redraw();
}

function renderTools() {
  const bar = $("tools");
  bar.replaceChildren();
  const b = (label: string, on: boolean, run: () => void, attrs: Record<string, string> = {}, off = false) => {
    const el = document.createElement("button");
    el.type = "button";
    el.textContent = label;
    el.setAttribute("aria-pressed", String(on));
    for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
    el.disabled = off;
    el.onclick = () => { letGo(); run(); }; // another finger on a button: what is being dragged ends on its own page first
    bar.append(el);
  };
  const edit = me.canEdit;
  for (const [t, label] of [["pen", "Pen"], ["select", "Select"], ["note", "Note"], ["text", "Text"], ["rect", "Box"], ["ellipse", "Ellipse"], ["arrow", "Arrow"], ["eraser", "Eraser"], ["pan", "Pan"]] as [Tool, string][])
    b(label, tool === t, () => { tool = t; renderTools(); }, { "data-tool": t }, !edit && t !== "pan");
  for (const [c, label] of [["ink", "Black"], ["#e5484d", "Red"], ["#2f6fde", "Blue"], ["#30a46c", "Green"]])
    b(label, colour === c, () => { colour = c; renderTools(); }, { "data-colour": c }, !edit);
  b("Picture", false, () => pick("image/png,image/jpeg,image/gif,image/webp", "image"), { "data-add": "image" }, !edit);
  b("PDF", false, () => pick("application/pdf", "pdf"), { "data-add": "pdf" }, !edit);
  b("Undo", false, () => step(true), { "data-undo": "" }, !edit || !undo.length);
  b("Redo", false, () => step(false), { "data-redo": "" }, !edit || !redo.length);
  if (sel.length) b("Delete", false, () => { const ss = new Set(sel); sel = []; commit(withPage(pageItems().filter((i) => !ss.has(i.u!)))); }, { "data-delete": "" }, !edit);
  b("+ Page", false, () => { pages = [...pages, { id: newPageId(), name: "" }]; page = pages.length - 1; sel = []; sync.save(); renderTools(); redraw(); }, { "data-add-page": "" }, !edit);
  if (sel.length) b("Front", false, () => { const ss = new Set(sel), l = pageItems(); commit(withPage([...l.filter((i) => !ss.has(i.u!)), ...l.filter((i) => ss.has(i.u!))])); }, { "data-front": "" }, !edit);
  if (pages.length > 1) for (let i = 0; i < pages.length; i++) b(pages[i].name || `Page ${i + 1}`, page === i, () => { page = i; sel = []; renderTools(); redraw(); });
  const n = $("notice");
  n.classList.toggle("hidden", edit);
  n.textContent = edit ? "" : "The host made you view-only: you can watch and move around, but not draw or ask the agent.";
  ($<HTMLButtonElement>("text")).disabled = !edit;
}

function renderPeople(people: Person[]) {
  const box = $("people");
  box.replaceChildren(...people.map((p) => {
    const s = document.createElement("span");
    s.className = "person";
    s.style.background = personColour(p.id);
    s.textContent = p.kind === "host" ? "Host" : p.id === me.id ? `${p.name} (you)` : p.name;
    return s;
  }));
  const here = new Set(people.map((p) => p.id));
  for (const id of cursors.keys()) if (!here.has(id)) cursors.delete(id);
  redraw();
}

const pt = (e: PointerEvent): [number, number] => { const r = cv().getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
const topAt = (x: number, y: number) => [...pageItems()].reverse().find((it) => !it.lk && hits(it, x, y, 6 / view.z)); // what the host locked stays where it is

const sendCursor = throttleLast((sx: number, sy: number) => {
  const [x, y] = toBoard(view, sx, sy);
  void call("POST", "/api/guest/board/cursor", { x, y, pg: pageId(), sel }).catch(() => {});
});

let held = -1; // the pointer that began the drag: a second finger or a resting palm must not join its line
function onDown(e: PointerEvent) {
  if (drag && e.pointerId !== held && !e.isPrimary) return;
  letGo(); // its lift never came
  held = e.pointerId;
  const [sx, sy] = pt(e), [x, y] = toBoard(view, sx, sy);
  cv().setPointerCapture(e.pointerId);
  const t: Tool = e.button === 1 || e.button === 2 || !me.canEdit ? "pan" : tool;
  const start = pageItems();
  if (t === "pan") { drag = { kind: "pan", start, from: [x, y], sx, sy, v: { ...view } }; return; }
  if (t === "pen") {
    drag = { kind: "pen", start, from: [x, y], sx, sy, v: view, moved: true };
    items = withPage([...start, { t: "stroke", c: colour, w: 3, p: [x, y, 0.5] }]);
  } else if (t === "rect" || t === "ellipse" || t === "arrow") {
    drag = { kind: "shape", start, from: [x, y], sx, sy, v: view, moved: false };
  } else if (t === "eraser") {
    drag = { kind: "erase", start, from: [x, y], sx, sy, v: view };
    onMove(e);
  } else if (t === "select") {
    const hit = topAt(x, y);
    sel = hit?.u ? [hit.u] : [];
    if (hit) drag = { kind: "move", start, from: [x, y], sx, sy, v: view };
    renderTools();
    sendCursor(sx, sy);
  } else {
    const s = prompt(t === "note" ? "The note says:" : "Text:");
    if (s?.trim()) commit(withPage([...start, t === "note" ? { t: "note", x, y, w: 180, h: 120, s: s.trim(), bg: "#ffe58a" } : { t: "text", x, y, s: s.trim(), c: colour, size: 22 }]));
  }
  redraw();
}

function onMove(e: PointerEvent) {
  const [sx, sy] = pt(e), [x, y] = toBoard(view, sx, sy);
  if (drag && e.pointerId !== held) return;
  sendCursor(sx, sy);
  if (!drag) return;
  if (drag.kind === "pan") { view = { ...drag.v, x: drag.v.x + sx - drag.sx, y: drag.v.y + sy - drag.sy }; }
  else if (drag.kind === "pen") {
    const list = pageItems(), last = list[list.length - 1];
    if (last?.t === "stroke") items = withPage([...list.slice(0, -1), { ...last, p: [...last.p, x, y, 0.5] }]);
  } else if (drag.kind === "shape") {
    const k = tool === "ellipse" ? "ellipse" : tool === "arrow" ? "arrow" : "rect", [x1, y1] = drag.from;
    items = withPage([...drag.start, { t: "shape", k, c: colour, w: 3, x1, y1, x2: x, y2: y }]);
    drag.moved = Math.hypot(x - x1, y - y1) > 4;
  } else if (drag.kind === "erase") {
    const list = pageItems(), left = eraseAt(list, x, y, 8 / view.z);
    if (left !== list) { items = withPage(left); drag.moved = true; }
  } else if (drag.kind === "move") {
    const [dx, dy] = [x - drag.from[0], y - drag.from[1]], ss = new Set(sel);
    items = withPage(drag.start.map((it) => (ss.has(it.u!) ? moveItem(it, dx, dy) : it)));
    drag.moved = true;
  }
  redraw();
}

function onUp(e: PointerEvent) { if (e.pointerId === held) letGo(); }
function letGo() {
  if (!drag) return;
  const d = drag;
  drag = null;
  if (d.kind === "pan" || !d.moved) return;
  const after = items;
  items = withPage(d.start);
  commit(after, items);
}

function onDouble(e: MouseEvent) {
  if (!me.canEdit) return;
  const r = cv().getBoundingClientRect(), [x, y] = toBoard(view, e.clientX - r.left, e.clientY - r.top);
  const hit = topAt(x, y);
  if (!hit || (hit.t !== "note" && hit.t !== "text")) return;
  const s = prompt("Change the text:", hit.s);
  if (s === null) return;
  commit(withPage(pageItems().map((it) => (it === hit ? { ...it, s } : it))));
}

/** One picture to the board (size-capped there); the host and everyone else get it through the board's stream. */
async function upload(blob: Blob, x: number, y: number, w: number, h: number) {
  const q = new URLSearchParams({ x: String(x), y: String(y), w: String(w), h: String(h) });
  const pg = pageId();
  if (pg) q.set("pg", pg);
  const r = await fetch(`${API}/api/guest/board/image?${q}`, { method: "POST", headers: { Authorization: `Bearer ${token}` }, body: blob });
  if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error ?? `HTTP ${r.status}`);
}

/** A picture or PDF from the guest's own files. A PDF is read here and its first pages (up to 3, 10 MB) go up as pictures. */
function pick(accept: string, what: "image" | "pdf") {
  const inp = document.createElement("input");
  inp.type = "file";
  inp.accept = accept;
  inp.onchange = async () => {
    const f = inp.files?.[0];
    if (!f) return;
    const [bx, by] = toBoard(view, cv().clientWidth / 2, cv().clientHeight / 2);
    try {
      if (what === "image") {
        const bm = await createImageBitmap(f), k = Math.min(1, 480 / Math.max(bm.width, bm.height));
        await upload(f, bx - (bm.width * k) / 2, by - (bm.height * k) / 2, bm.width * k, bm.height * k);
      } else {
        if (f.size > 10 << 20) throw new Error("a PDF can be at most 10 MB");
        const { readPdfPages } = await import("@/lib/pdf");
        const r = await readPdfPages(new Uint8Array(await f.arrayBuffer()), "1-3", "images", 3);
        let x = bx - 240;
        for (const p of r.pages) {
          if (!p.image) continue;
          const w = 320, h = (w * (p.height ?? 420)) / (p.width ?? 320);
          // Not fetch(): the page's content policy allows no connection to a data: address.
          await upload(new Blob([Uint8Array.from(atob(p.image.slice(p.image.indexOf(",") + 1)), (c) => c.charCodeAt(0))]), x, by - h / 2, w, h);
          x += w + 20;
        }
      }
      sync.pull();
    } catch (e) { const n = $("notice"); n.textContent = String(e instanceof Error ? e.message : e); n.classList.remove("hidden"); }
  };
  inp.click();
}

async function loadBoard(first = false) {
  const v = await call("GET", "/api/guest/board");
  me = v.me;
  $("title").textContent = v.board.title;
  paper = v.board.paper;
  const fresh = cleanItems(v.board.items), ps = normPages(v.board.pages);
  sync.reset(fresh, ps, v.board.updatedAt);
  items = fresh;
  pages = ps;
  if (first) { const c = cv(); view = fitView(pageItems(), c.clientWidth, c.clientHeight, 60, 1); }
  renderPeople(v.people);
  renderTools();
  redraw();
}

async function refreshMe() {
  const v = await call("GET", "/api/guest/me").catch(() => null);
  if (v && v.me.canEdit !== me.canEdit) { me = v.me; if (!me.canEdit) { tool = "pan"; drag = null; } renderTools(); }
}

type KeyView = { ownKey?: boolean; keyFor?: { provider: string; host: string } };
/** The guest's own API key (phase 3): sent once, held only in the host app's memory for this visit, never stored here. */
function keyBox(v: KeyView) {
  $("keyBox").classList.toggle("hidden", !v.keyFor && !v.ownKey);
  if (v.keyFor) $("keyFor").textContent = `Pay for your own questions with your ${v.keyFor.provider} key. It goes only to ${v.keyFor.host}, is held in memory for this visit, and is never saved.`;
  $("keyForm").classList.toggle("hidden", !!v.ownKey);
  $("keyOff").classList.toggle("hidden", !v.ownKey);
}

async function loadMessages() {
  const rows: { role: string; content: string; author?: string | null }[] = await call("GET", "/api/guest/messages").catch(() => []);
  const log = $("log");
  log.replaceChildren(...rows.map((m) => {
    const d = document.createElement("div");
    let text = m.content;
    try { const v = JSON.parse(m.content); if (Array.isArray(v)) text = v.filter((p) => p.type === "text").map((p) => p.text).join("\n"); } catch { /* plain text */ }
    const who = document.createElement("div");
    who.className = "who";
    who.textContent = m.role === "assistant" ? "Agent" : m.author ?? "Host";
    const body = document.createElement("div");
    body.className = "body";
    body.textContent = text;
    d.append(who, body);
    return d;
  }));
  log.scrollTop = log.scrollHeight;
}

function ended() {
  es?.close();
  store(null);
  $("room").classList.add("hidden");
  $("join").classList.add("hidden");
  $("ended").classList.remove("hidden");
}

function listen() {
  es = new EventSource(`${API}/api/guest/events?token=${encodeURIComponent(token)}`);
  es.addEventListener("boards-changed", () => sync.pull());
  es.addEventListener("board-cursor", (ev) => {
    const c = JSON.parse((ev as MessageEvent).data) as BoardCursor;
    if (c.id === me.id) return;
    cursors.set(c.id, { ...c, at: Date.now() });
    redraw();
  });
  es.addEventListener("share-presence", (ev) => { renderPeople(JSON.parse((ev as MessageEvent).data).people); void refreshMe(); });
  let msgTimer = 0;
  es.addEventListener("stream", () => { window.clearTimeout(msgTimer); msgTimer = window.setTimeout(() => void loadMessages(), 400); });
  es.addEventListener("ended", ended);
}

async function enter() {
  sync = new LiveSync({
    get: async () => { const v = await call("GET", "/api/guest/board"); return { items: cleanItems(v.board.items), pages: normPages(v.board.pages), rev: v.board.updatedAt }; },
    put: async (list, ps, baseRev) => (await call("PUT", "/api/guest/board", { items: list, pages: ps, baseRev, knows: ["chat"] })).rev, // it draws chat cards (as private boxes): leaving one out deletes it
    local: () => ({ items, pages }),
    apply: (list, ps) => { items = list; pages = ps; page = Math.min(page, pages.length - 1); const here = new Set(pageItems().map((i) => i.u)); sel = sel.filter((u) => here.has(u)); redraw(); },
    idle: () => !drag,
    error: (e) => { const n = $("notice"); n.textContent = String(e instanceof Error ? e.message : e); n.classList.remove("hidden"); },
  });
  $("join").classList.add("hidden");
  $("room").classList.remove("hidden");
  await loadBoard(true);
  void call("GET", "/api/guest/me").then(keyBox).catch(() => {});
  listen();
  void loadMessages();
}

function setup() {
  const c = cv();
  c.addEventListener("pointerdown", onDown);
  c.addEventListener("pointermove", onMove);
  c.addEventListener("pointerup", onUp);
  c.addEventListener("pointercancel", onUp);
  c.addEventListener("dblclick", onDouble);
  c.addEventListener("contextmenu", (e) => e.preventDefault());
  c.addEventListener("wheel", (e) => {
    e.preventDefault();
    const [sx, sy] = [e.offsetX, e.offsetY];
    view = e.ctrlKey || e.metaKey ? zoomAt(view, sx, sy, Math.exp(-e.deltaY / 200)) : { ...view, x: view.x - e.deltaX, y: view.y - e.deltaY };
    redraw();
  }, { passive: false });
  addEventListener("resize", redraw);
  addEventListener("keydown", (e) => {
    if ((e.target as HTMLElement).closest("input, textarea") || !me.canEdit) return;
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "z") { e.preventDefault(); letGo(); step(!e.shiftKey); }
    else if ((e.key === "Delete" || e.key === "Backspace") && sel.length) { letGo(); const ss = new Set(sel); sel = []; commit(withPage(pageItems().filter((i) => !ss.has(i.u!)))); }
  });
  $("keyForm").onsubmit = (e) => {
    e.preventDefault();
    const k = $<HTMLInputElement>("key"), key = k.value.trim();
    k.value = "";
    if (key) call("POST", "/api/guest/key", { key }).then(keyBox).catch((err) => { const n = $("notice"); n.textContent = err.message; n.classList.remove("hidden"); });
  };
  $("keyOff").onclick = () => void call("DELETE", "/api/guest/key").then(() => call("GET", "/api/guest/me")).then(keyBox).catch(() => {});
  $("askBtn").onclick = () => { const a = $("ask"); a.classList.toggle("hidden"); $("askBtn").setAttribute("aria-pressed", String(!a.classList.contains("hidden"))); };
  $("say").onsubmit = (e) => {
    e.preventDefault();
    const t = $<HTMLTextAreaElement>("text"), text = t.value.trim();
    if (!text) return;
    call("POST", "/api/guest/messages", { text }).then(() => { t.value = ""; $("notice").classList.add("hidden"); void loadMessages(); }).catch((err) => { const n = $("notice"); n.textContent = err.message; n.classList.remove("hidden"); });
  };
  $("joinForm").onsubmit = async (e) => {
    e.preventDefault();
    const code = ($<HTMLInputElement>("code")).value, name = ($<HTMLInputElement>("name")).value;
    try {
      const r = await call("POST", "/api/guest/join", { code, name, icon: who().icon });
      keepWho({ ...who(), name });
      if (!r.boardId) { location.replace(`/guest#${code}`); return; } // an invite to a chat, not a board
      token = r.token;
      store({ token, code });
      await enter();
    } catch (err) { $("joinErr").textContent = err instanceof Error ? err.message : String(err); }
  };
  ($<HTMLInputElement>("name")).value = who().name; // from last time
  const code = decodeURIComponent(location.hash.slice(1));
  const kept = stored();
  if (kept && (!code || kept.code === code)) { token = kept.token; void enter().catch(() => { token = ""; store(null); $("ended").classList.add("hidden"); $("join").classList.remove("hidden"); }); }
  else { ($<HTMLInputElement>("code")).value = code; $("join").classList.remove("hidden"); }
}

setup();
