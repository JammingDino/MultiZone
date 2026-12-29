// A shared board's guest page (docs/LIVE_SHARING.md, phase 2), served by the API at /guest/board.
// Small on purpose: it is not the app. The guest names themselves, then draws on the one board with a pen,
// notes and text, moves and erases items, and sees everyone's cursors. Saves merge with everyone else's
// (src/lib/boardLive.ts); undo takes back only the guest's own edits. A guest's token works on
// /api/guest/… only.
import { bounds, PX, cleanItems, undrawn, eraseAt, fitView, hits, inlineTex, moveItem, toBoard, zoomAt, type Units, type View } from "@/lib/board";
import { isLight } from "@/lib/ink";
import { isUnreachable, LiveSync, merge3, mergePages, personColour, personInk, sameList, Unheard, withIds } from "@/lib/boardLive";
import { joinPages, newPageId, normPages, splitPages, type BoardPage } from "@/lib/boardPages";
import { onImageLoaded, paintItem, paintPaper } from "@/components/Board/paint";
import { paintCursors, throttleLast, type SeenCursor } from "@/components/Board/livePaint";
import type { BoardCursor, BoardItem, BoardPaper } from "@/lib/types";
import { plainError } from "@/lib/errors";
import { holdImeKeys } from "@/lib/keyboard";
import { noPage, uuid } from "@/lib/plainHttp";
import { emptyAsk, onStream, reread, stripThink, type HostAsk } from "@/lib/hostAsk";
import type { GuestCards } from "./cards";
import { beOn, CHATS, codeIn, draftOf, forgetChat, fromBoard, joinedChats, keepChat, keepDraft, leaveBoard, linkCode } from "./chats";
import { askOnce } from "./once";
import { follow } from "./stream";
import { BOARD_KEY as KEY, keepWho, recall, recallHere, remember, rememberHere, who } from "./who";

// For a dev page served by Vite: ?api=http://127.0.0.1:port. Served by the app, the API is this page's own origin.
const API = (import.meta.env.DEV && new URLSearchParams(location.search).get("api")) || "";
const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
holdImeKeys(window);

type Tool = "pen" | "select" | "note" | "text" | "eraser" | "pan" | "rect" | "ellipse" | "arrow";
type Box = Extract<BoardItem, { t: "chat" }>;
interface Person { id: string; name: string; kind: string }

let token = "";
let me = { id: "", name: "", canEdit: true };
let items: BoardItem[] = []; // every page's
let pages: BoardPage[] = normPages();
let page = 0;
let view: View = { x: 0, y: 0, z: 1 };
let paper: BoardPaper = "plain", paperColour = "", units: Units = PX;
let tool: Tool = "pen";
let colour = "ink";
let sel: string[] = [];
const undo: { b: BoardItem[]; a: BoardItem[] }[] = [];
const redo: { b: BoardItem[]; a: BoardItem[] }[] = [];
const cursors = new Map<string, SeenCursor>();
let drag: null | { kind: "pen" | "move" | "erase" | "pan" | "shape"; start: BoardItem[]; from: [number, number]; sx: number; sy: number; v: View; moved?: boolean } = null;
let saveTimer = 0;
let sync: LiveSync;
let live: AbortController | null = null; // the event stream
let open: Record<string, string> = {}; // the boxes whose chats this guest may open, `{u: chat id}`: from the host, for the chat tokens held here
let cards: GuestCards | null = null;
let pinch: { v: View; d: number; mx: number; my: number } | null = null;
const fingers = new Map<number, [number, number]>();
let tap: { id: number; sx: number; sy: number; at: number; box: Box; was: boolean; start: BoardItem[] } | null = null;

type Kept = { token: string; code: string };
/** The board this tab is on, else the last one here; with a code in the address, the one of that code. */
const stored = (code: string) => [recallHere(KEY), recall(KEY)].map((k) => { try { return JSON.parse(k ?? "null") as Kept | null; } catch { return null; } }).find((k) => k && (!code || k.code === code)) ?? null;
const store = (v: Kept) => { for (const keep of [remember, rememberHere]) keep(KEY, JSON.stringify(v)); };
/** The invite of `token` has ended: another tab's board stays. */
const forget = (token: string) => { if (!token) return; if (recall(KEY)?.includes(token)) remember(KEY, null); if (recallHere(KEY)?.includes(token)) rememberHere(KEY, null); };

/** The words `isUnreachable` (boardLive.ts) knows: an edit then waits for the host. */
const AWAY = "Couldn't reach the host just now. Try again in a moment.";
const LOST = "Can't reach the host just now. This page keeps trying.";

async function call(method: string, path: string, body?: unknown, chats?: string) {
  const headers = { ...(body instanceof Blob ? {} : { "Content-Type": "application/json" }), ...(token ? { Authorization: `Bearer ${token}` } : {}), ...(chats ? { "X-Guest-Chats": chats } : {}) };
  const once = method === "POST" && (path === "/api/guest/join" || path === "/api/guest/messages");
  const r = await (once ? askOnce(API + path, { method, headers, body: JSON.stringify(body) }) : fetch(API + path, { method, headers, body: body === undefined || body instanceof Blob ? body : JSON.stringify(body) }).then(noPage)).catch(() => { throw new Error(AWAY); });
  const j = r.status === 204 ? {} : await r.json().catch(() => ({}));
  if (r.status === 401) { ended(); throw new Error("ended"); }
  if (r.status === 423 && live) { live.abort(); location.reload(); } // locked while this page was away: what it shows goes, and the invite is kept
  if (r.status === 502 || r.status === 504) throw new Error(AWAY); // something in between, answering for a host that is away
  if (!r.ok) throw new Error(j.error ? plainError(j.error) : `HTTP ${r.status}`);
  return j;
}

/** The board, and which of its boxes the chat tokens held here open. */
async function readBoard() {
  const v = await call("GET", "/api/guest/board", undefined, joinedChats().map((c) => c.token).join(","));
  open = v.openChats ?? {};
  if (!cards && Object.keys(open).length) {
    const m = await import("./cards").catch(() => null); // out of reach: the boxes stay private until the next read
    if (m && !cards && Object.keys(open).length) cards = new m.GuestCards(API, $("over"), { open: openChat, changed: redraw, ended: () => { redraw(); say("The host has stopped sharing a chat with you. Its box is private again."); } });
  }
  return v;
}
const say = (text: string) => { const n = $("notice"); n.textContent = text; n.classList.remove("hidden"); };

/** To the chat's own shared page, and back here from there. */
function openChat(chat: string) {
  const c = joinedChats().find((x) => x.chat === chat);
  if (!c) return;
  beOn(c.token, c.code);
  leaveBoard({ view, page, me: me.id });
  window.clearTimeout(saveTimer);
  if (me.canEdit) sync.save();
  const go = () => (sync.busy ? void setTimeout(go, 30) : location.assign(import.meta.env.DEV ? `/guest-chat.html${location.search}` : "/guest")); // my last edit first
  go();
}

const pageItems = () => splitPages(items, pages)[page] ?? [];
const pageId = () => (page ? pages[page]?.id ?? null : null);
const root = document.documentElement;
const ink = () => {
  const light = isLight(paperColour); // on its own paper as the board's own page has it (BoardTab's inkOf)
  if (light !== null) return light ? "#111827" : "#e5e7eb";
  return (root.classList.contains("mz-worn") ? root.classList.contains("dark") : matchMedia("(prefers-color-scheme: dark)").matches) ? "#ececf0" : "#1d1d1f";
};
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
  for (const it of shown) if (!isTypeset(it)) paintItem(ctx, it, ink(), units);
  typeset(shown);
  cards?.show(shown, open, joinedChats(), view);
  const top = overCards(shown, dpr) ?? ctx;
  marks(top, dpr, shown);
  (window as unknown as { __guestBoard?: unknown }).__guestBoard = { items, cursors: [...cursors.values()].map((x) => x.name), cursorSel: [...cursors.values()].flatMap((x) => x.sel), me, sel, view }; // read by the test scripts
}
let maths: typeof import("./maths") | null = null, fetching = false;
/** Its words are the typeset layer's, as the board's own page has it (a note's paper is still painted). */
const isTypeset = (it: BoardItem) => !!maths && it.t !== "note" && (it.t === "math" || !!inlineTex(it));
function typeset(shown: BoardItem[]) {
  if (!maths) {
    if (fetching || !shown.some((it) => it.t === "math" || inlineTex(it))) return;
    fetching = true;
    void import("./maths").then((m) => { maths = m; redraw(); }, () => { fetching = false; });
    return;
  }
  if (maths.showMaths($("maths"), shown, view, ink())) redraw();
  if (document.fonts.status === "loading") void document.fonts.ready.then(redraw); // measured again in KaTeX's own letters
}
/** With chats open: a canvas above them, with what was drawn on them. */
function overCards(shown: BoardItem[], dpr: number): CanvasRenderingContext2D | null {
  const o = $<HTMLCanvasElement>("over"), c = cv();
  o.classList.toggle("hidden", !cards?.size);
  if (!cards?.size) return null;
  if (o.width !== c.width || o.height !== c.height) { o.width = c.width; o.height = c.height; }
  const ctx = o.getContext("2d")!;
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, o.width, o.height);
  ctx.setTransform(dpr * view.z, 0, 0, dpr * view.z, dpr * view.x, dpr * view.y);
  ctx.lineCap = ctx.lineJoin = "round";
  const on: Box[] = [], over: BoardItem[] = [];
  for (const it of shown) {
    if (it.t === "chat" && cards.has(it.u)) { on.push(it); continue; }
    if (it.t === "frame" || !on.length) continue;
    const b = bounds(it);
    if (on.some((k) => b[0] < k.x + k.w && b[2] > k.x && b[1] < k.y + k.h && b[3] > k.y)) over.push(it);
  }
  if (over.length) {
    ctx.save();
    ctx.beginPath();
    for (const k of on) ctx.roundRect(k.x, k.y, k.w, k.h, Math.min(12, k.w / 4, k.h / 4));
    ctx.clip();
    for (const it of over) if (!isTypeset(it)) paintItem(ctx, it, ink(), units);
    ctx.restore();
  }
  return ctx;
}
/** What is selected, and everyone's cursors. */
function marks(ctx: CanvasRenderingContext2D, dpr: number, shown: BoardItem[]) {
  ctx.strokeStyle = personColour(me.id || "me");
  ctx.lineWidth = 1.5 / view.z;
  for (const u of sel) { const it = shown.find((i) => i.u === u); if (it) { const b = bounds(it); ctx.strokeRect(b[0] - 4, b[1] - 4, b[2] - b[0] + 8, b[3] - b[1] + 8); } }
  paintCursors(ctx, dpr, view, cursors.values(), shown, pageId());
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

const made = new Map<string, HTMLButtonElement>();
/** The toolbar as it is now. A button stays the same element, so a screen reader and the keyboard keep their place on it. */
function renderTools() {
  const bar = $("tools"), now: HTMLButtonElement[] = [];
  const b = (label: string, on: boolean, run: () => void, attrs: Record<string, string>, off = false) => {
    const id = JSON.stringify(attrs), el = made.get(id) ?? document.createElement("button");
    if (!made.has(id)) {
      made.set(id, el);
      el.type = "button";
      for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v);
    }
    if (el.textContent !== label) el.textContent = label;
    if (el.getAttribute("aria-pressed") !== String(on)) el.setAttribute("aria-pressed", String(on));
    el.disabled = off;
    el.onclick = () => { letGo(); run(); }; // another finger on a button: what is being dragged ends on its own page first
    now.push(el);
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
  if (pages.length > 1) for (let i = 0; i < pages.length; i++) b(pages[i].name || `Page ${i + 1}`, page === i, () => { page = i; sel = []; renderTools(); redraw(); }, { "data-page": String(i) });
  for (const el of [...bar.children]) if (!now.includes(el as HTMLButtonElement)) el.remove();
  now.forEach((el, i) => { if (bar.children[i] !== el) bar.insertBefore(el, bar.children[i] ?? null); }); // only new ones: moved, one loses the focus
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
    s.style.color = personInk(p.id);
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
const YOUNG = 300; // ms: a second finger this soon after the first is a pinch, not a palm beside a line
const between = () => { const [a, b] = [...fingers.values()]; return { d: Math.hypot(a[0] - b[0], a[1] - b[1]) || 1, mx: (a[0] + b[0]) / 2, my: (a[1] + b[1]) / 2 }; };
let downAt = 0;
function onDown(e: PointerEvent) {
  closeOffer();
  if (e.pointerType === "touch") {
    fingers.set(e.pointerId, pt(e));
    if (fingers.size === 2 && (!drag || drag.kind === "pan" || performance.now() - downAt < YOUNG)) {
      if (drag && drag.kind !== "pan") items = withPage(drag.start);
      drag = tap = null;
      cv().setPointerCapture(e.pointerId);
      pinch = { v: { ...view }, ...between() };
      redraw();
      return;
    }
    if (fingers.size > 1) return;
  }
  downAt = performance.now();
  if (drag && e.pointerId !== held && !e.isPrimary) return;
  letGo(); // its lift never came
  held = e.pointerId;
  const [sx, sy] = pt(e), [x, y] = toBoard(view, sx, sy);
  cv().setPointerCapture(e.pointerId);
  const t: Tool = e.button === 1 || e.button === 2 || !me.canEdit ? "pan" : tool;
  const start = pageItems(), top = e.button === 0 && (t === "pan" || t === "select" || (t === "pen" && e.pointerType !== "pen")) ? [...start].reverse().find((it) => hits(it, x, y, 0)) : undefined;
  tap = top?.t === "chat" ? { id: e.pointerId, sx, sy, at: performance.now(), box: top, was: sel.includes(top.u!), start } : null;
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
  if (fingers.has(e.pointerId)) fingers.set(e.pointerId, [sx, sy]);
  if (pinch) {
    if (fingers.size < 2) return;
    const n = between(), z = zoomAt(pinch.v, pinch.mx, pinch.my, n.d / pinch.d);
    view = { ...z, x: z.x + n.mx - pinch.mx, y: z.y + n.my - pinch.my };
    redraw();
    return;
  }
  if (drag && e.pointerId !== held) return;
  if (tap && Math.hypot(sx - tap.sx, sy - tap.sy) > (e.pointerType === "touch" ? 10 : 5)) tap = null;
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

function onUp(e: PointerEvent) {
  fingers.delete(e.pointerId);
  if (pinch) { if (!fingers.size) pinch = null; return; }
  const t = tap?.id === e.pointerId && e.type === "pointerup" && performance.now() - tap.at < 500 ? tap : null;
  if (tap?.id === e.pointerId) tap = null;
  if (e.pointerId !== held) return;
  if (!t) { letGo(); return; }
  if (drag?.kind === "pen") items = withPage(t.start); // the dot a tap would leave
  drag = null;
  redraw();
  const chat = t.box.u && cards?.has(t.box.u) ? open[t.box.u] : undefined;
  if (!chat) offer(t.box);
  else if (tool !== "select" || !me.canEdit || t.was) openChat(chat); // with Select the first tap selects it
}

// ─── "Have a link to this chat?" ────────────────────────────────────────────
// The same words on every private box, whatever is under it: a guest can't tell from it which chats are shared.
let asked: Box | null = null;
let joining = false; // a double tap joins once: each time makes another guest
function offer(box: Box) {
  asked = box;
  const f = $("offer"), c = cv();
  $("offerErr").textContent = "";
  $<HTMLInputElement>("link").value = "";
  f.classList.remove("hidden");
  const x = view.x + box.x * view.z, y = view.y + box.y * view.z + Math.min(56, box.h * view.z);
  f.style.left = `${Math.max(8, Math.min(x + 8, c.clientWidth - f.offsetWidth - 8))}px`;
  f.style.top = `${Math.max(8, Math.min(y, c.clientHeight - f.offsetHeight - 8))}px`;
}
function closeOffer() { asked = null; $("offer").classList.add("hidden"); $<HTMLInputElement>("link").value = ""; }
/** The chat's link, pasted: joined under the name used here, then the host is asked again which boxes that opens. */
async function useLink(e: Event) {
  e.preventDefault();
  if (joining) return;
  const box = asked, f = $<HTMLInputElement>("link"), err = $("offerErr"), c = codeIn(f.value);
  err.textContent = "";
  if (!c) { err.textContent = "That isn't a chat's link. It looks like http://…/guest#ABCD-EFGH-JKMN."; return; }
  const BOARDS = "That link is for a board. Paste the one for the chat.";
  if (c.board) { err.textContent = BOARDS; return; }
  joining = true;
  try {
    const r = await call("POST", "/api/guest/join", { code: c.code, name: who().name || me.name, icon: who().icon });
    if (r.boardId) { err.textContent = BOARDS; return; }
    keepChat({ chat: r.chatId, token: r.token, code: c.code });
    await readBoard();
    redraw();
    if (asked !== box) return;
    if (box?.u && open[box.u] === r.chatId) closeOffer();
    else { f.value = ""; err.textContent = Object.values(open).includes(r.chatId) ? "That chat is in another box here. It's open now." : "You're in that chat now, but it isn't on this board."; }
  } catch (x) { err.textContent = (x instanceof Error ? x.message : String(x)); } finally { joining = false; }
}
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
  // Its own `u`: sent again by the browser, it is the picture that is there already.
  const q = new URLSearchParams({ x: String(x), y: String(y), w: String(w), h: String(h), u: uuid().replace(/-/g, "").slice(0, 12) });
  const pg = pageId();
  if (pg) q.set("pg", pg);
  await call("POST", `/api/guest/board/image?${q}`, blob);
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
        const [w, h] = [bm.width * k, bm.height * k];
        bm.close(); // the whole picture, unpacked: not left for the browser to clear up
        await upload(f, bx - w / 2, by - h / 2, w, h);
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

/** What the board is, beside what is on it. */
function wear(b: { title: string; paper: BoardPaper; paperColor: string } & Units) {
  $("title").textContent = b.title;
  paper = b.paper;
  cv().style.backgroundColor = paperColour = b.paperColor;
  units = b;
}

/** What the host hasn't got yet outlives this page in its tab: a reload, a tab the browser cleared, a chat opened while the host is away. */
const UNSENT = "mzGuestUnsent";
function keepUnsent() {
  if (!token || !me.id) return; // not open yet: what is kept waits to be put back
  keepDraft(me.id, $<HTMLTextAreaElement>("text").value);
  const sent = !me.canEdit || (!sync.unheard.sent().pages.length && sameList(items, sync.base) && JSON.stringify(pages) === JSON.stringify(sync.basePages));
  rememberHere(UNSENT, sent ? null : JSON.stringify({ me: me.id, items: withIds(items), pages, base: sync.base, basePages: sync.basePages, unheard: sync.unheard.sent() }));
}
/** Put back what `keepUnsent` kept, merged like any save. */
function bringBack() {
  try {
    const k = JSON.parse(recallHere(UNSENT) ?? "null");
    if (k?.me !== me.id || !me.canEdit) return;
    const was = new Unheard(k.unheard).since({ items: k.base, pages: k.basePages }, items, pages);
    items = merge3(was.items, k.items, items);
    pages = mergePages(was.pages, k.pages, pages);
    sync.save();
  } catch { /* none */ }
}

let odd: BoardItem[] = []; // what this page can't draw: part of every save, so drawing here deletes none of it
async function loadBoard(first = false) {
  const v = await readBoard();
  me = v.me;
  wear(v.board);
  odd = undrawn(v.board.items);
  const fresh = cleanItems(v.board.items), ps = normPages(v.board.pages);
  sync.reset(fresh, ps, v.board.updatedAt);
  items = fresh;
  pages = ps;
  if (first) { bringBack(); $<HTMLTextAreaElement>("text").value ||= draftOf(me.id); const c = cv(); view = fitView(pageItems(), c.clientWidth, c.clientHeight, 60, 1); standAgain(); }
  renderPeople(v.people);
  renderTools();
  redraw();
}

/** Back from a chat opened here: the board stands where it was left. */
function standAgain() {
  try {
    const b = JSON.parse(fromBoard() ?? "null");
    if (b.me !== me.id || ![b.view.x, b.view.y, b.view.z].every(Number.isFinite) || !pages[b.page]) return;
    view = b.view;
    page = b.page;
  } catch { /* a first visit */ }
}

/** Chat tokens the board has no box for may be dead ones: those the host no longer takes are forgotten. */
async function tidyChats() {
  const on = new Set(Object.values(open));
  for (const c of joinedChats()) {
    if (on.has(c.chat)) continue;
    const r = await fetch(`${API}/api/guest/me`, { headers: { Authorization: `Bearer ${c.token}` } }).catch(() => null);
    if (r?.status === 401 || r?.status === 423) forgetChat(c.token);
  }
}

async function refreshMe() {
  const v = await call("GET", "/api/guest/me").catch((e) => { if (token && !sync.offline && isUnreachable(e)) say(LOST); return null; });
  if (v && v.me.canEdit !== me.canEdit) { me = v.me; if (!me.canEdit) { if (drag && drag.kind !== "pan") items = withPage(drag.start); tool = "pan"; drag = null; } renderTools(); redraw(); }
}

type KeyView = { ownKey?: boolean; keyFor?: { provider: string; host: string } };
/** The guest's own API key (phase 3): sent once, held only in the host app's memory for this visit, never stored here. */
function keyBox(v: KeyView) {
  $("keyBox").classList.toggle("hidden", !v.keyFor && !v.ownKey);
  if (v.keyFor) $("keyFor").textContent = `Pay for your own questions with your ${v.keyFor.provider} key. It goes only to ${v.keyFor.host}, is held in memory for this visit, and is never saved.`;
  $("keyForm").classList.toggle("hidden", !!v.ownKey);
  $("keyOff").classList.toggle("hidden", !v.ownKey);
}

/** The board's chat as it stands: read once, then kept from the host's events, so words show as they come. */
let ask: HostAsk = emptyAsk, askTimer = 0, asking = false;
async function loadMessages() {
  const got = await Promise.all([call("GET", "/api/guest/me"), call("GET", "/api/guest/messages")]).catch(() => null);
  if (got) { ask = reread(ask, ...got); drawAsk(); }
}
function drawAsk(toEnd = false) {
  const log = $("log"), follow = toEnd || log.scrollHeight - log.scrollTop - log.clientHeight < 40;
  log.setAttribute("aria-busy", String(ask.busy)); // read out once an answer is whole
  // A step that only used a tool has no words to show; the last one stands for the work going on.
  const shown = ask.msgs.filter((m, i) => m.role === "user" || stripThink(m.text) || (ask.busy && i === ask.msgs.length - 1));
  // Only what changed is touched: words someone has selected stay selected while an answer is written.
  shown.forEach((m, i) => {
    if (!log.children[i]) {
      const d = document.createElement("div"), who = document.createElement("div"), body = document.createElement("div");
      who.className = "who";
      body.className = "body";
      d.append(who, body);
      log.append(d);
    }
    [m.role === "assistant" ? "Agent" : m.author ?? "Host", stripThink(m.text) || "…"].forEach((text, n) => {
      const el = log.children[i].children[n];
      if (el.textContent !== text) el.textContent = text;
    });
  });
  [...log.children].slice(shown.length).forEach((d) => d.remove());
  if (follow) log.scrollTop = log.scrollHeight;
}

function ended() {
  live?.abort();
  cards?.drop();
  cards = null;
  open = {};
  closeOffer();
  forget(token);
  token = "";
  rememberHere(UNSENT, null);
  $("room").classList.add("hidden");
  $("join").classList.add("hidden");
  $("ended").classList.remove("hidden");
}

function listen() {
  const stop = (live = new AbortController()), heard: Record<string, (d: any) => void> = {};
  heard["boards-changed"] = () => sync.pull();
  heard["board-cursor"] = (c: BoardCursor) => {
    if (c.id === me.id) return;
    cursors.set(c.id, { ...c, at: Date.now() });
    redraw();
  };
  heard["share-presence"] = (d) => { renderPeople(d.people); void refreshMe(); };
  heard.stream = ({ perspectiveZoneId, event }) => {
    if (perspectiveZoneId) return;
    ask = onStream(ask, event);
    if (event?.type === "error") say(ask.notice);
    askTimer ||= window.setTimeout(() => { askTimer = 0; drawAsk(); }, 100);
  };
  // On every (re)connect, and when the page fell behind: what was missed may be a whole answer.
  heard.ready = heard.lagged = () => { if ([AWAY, LOST].includes($("notice").textContent!)) renderTools(); void loadMessages(); sync.pull(); };
  heard.ended = ended;
  // A stream that dropped may be a share that has ended: the host is asked which.
  void follow(`${API}/api/guest/events`, token, stop.signal, (name, d) => { if (!stop.signal.aborted) heard[name]?.(d); }, (status) => (status === 401 ? ended() : location.reload()), () => void refreshMe());
}

async function enter() {
  sync = new LiveSync({
    get: async () => { const v = await readBoard(); wear(v.board); odd = undrawn(v.board.items); return { items: cleanItems(v.board.items), pages: normPages(v.board.pages), rev: v.board.updatedAt }; },
    put: async (list, ps, baseRev) => (await call("PUT", "/api/guest/board", { items: [...list, ...odd], pages: ps, baseRev, knows: ["chat"] })).rev, // it draws chat cards (as private boxes): leaving one out deletes it
    local: () => ({ items, pages }),
    apply: (list, ps) => {
      const front = pages[page]?.id, was = JSON.stringify([pages, sel]);
      items = list; pages = ps;
      const at = ps.findIndex((p) => p.id === front); // others may put a page before it
      page = at < 0 ? Math.min(page, ps.length - 1) : at;
      const here = new Set(pageItems().map((i) => i.u));
      sel = sel.filter((u) => here.has(u));
      if (JSON.stringify([pages, sel]) !== was) renderTools();
      redraw();
    },
    idle: () => !drag,
    offline: (on) => { if (on) say("Can't reach the host just now. Keep this page open: what you draw is saved when it answers."); else $("notice").classList.add("hidden"); },
    error: (e) => { const n = $("notice"); n.textContent = String(e instanceof Error ? e.message : e); n.classList.remove("hidden"); },
  });
  $("join").classList.add("hidden");
  $("room").classList.remove("hidden");
  $("cv").style.pointerEvents = "none"; // the second tap of a double tap on Join draws no dot
  setTimeout(() => { $("cv").style.pointerEvents = ""; }, 400);
  await loadBoard(true);
  void call("GET", "/api/guest/me").then(keyBox).catch(() => {});
  listen();
  void tidyChats();
}

function setup() {
  // A chat's link opened, or a chat ended, in another tab of this browser.
  addEventListener("storage", (e) => { if (e.key === CHATS && sync) void readBoard().then(redraw, () => {}); });
  // Nothing of a chat waits in the browser's memory for its Back button; coming back that way starts afresh.
  addEventListener("pagehide", () => { keepUnsent(); cards?.drop(); cards = null; });
  document.addEventListener("visibilitychange", keepUnsent); // a phone may clear a hidden tab without another word
  addEventListener("pageshow", (e) => { if (e.persisted) location.reload(); });
  $("offer").onsubmit = (e) => void useLink(e);
  $("offerX").onclick = closeOffer;
  $("offer").onkeydown = (e) => { if (e.key === "Escape") closeOffer(); };
  const c = cv();
  c.addEventListener("pointerdown", onDown);
  c.addEventListener("pointermove", onMove);
  c.addEventListener("pointerup", onUp);
  c.addEventListener("pointercancel", onUp);
  c.addEventListener("dblclick", onDouble);
  c.addEventListener("contextmenu", (e) => e.preventDefault());
  c.addEventListener("wheel", (e) => {
    e.preventDefault();
    closeOffer();
    const [sx, sy] = [e.offsetX, e.offsetY];
    view = e.ctrlKey || e.metaKey ? zoomAt(view, sx, sy, Math.exp(-e.deltaY / 200)) : { ...view, x: view.x - e.deltaX, y: view.y - e.deltaY };
    redraw();
  }, { passive: false });
  addEventListener("resize", redraw);
  onImageLoaded(redraw);
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", redraw);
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
  $("askBtn").onclick = () => { const a = $("ask"); a.classList.toggle("hidden"); $("askBtn").setAttribute("aria-pressed", String(!a.classList.contains("hidden"))); drawAsk(true); /* hidden, it could not scroll: it opens at the latest */ };
  $("say").onsubmit = (e) => {
    e.preventDefault();
    const t = $<HTMLTextAreaElement>("text"), sent = t.value, text = sent.trim();
    if (!text) return;
    if (asking) return; // a double click asks once
    asking = true;
    $("notice").classList.add("hidden");
    call("POST", "/api/guest/messages", { text }).then(() => { if (t.value.startsWith(sent)) t.value = t.value.slice(sent.length); drawAsk(true); }).catch((err) => say(err.message)).finally(() => { asking = false; });
  };
  $("joinForm").onsubmit = async (e) => {
    e.preventDefault();
    if (joining) return;
    joining = true;
    const code = ($<HTMLInputElement>("code")).value, name = ($<HTMLInputElement>("name")).value;
    try {
      const r = await call("POST", "/api/guest/join", { code, name, icon: who().icon });
      keepWho({ ...who(), name });
      if (!r.boardId) { beOn(r.token, code); location.replace(`/guest#${code}`); return; } // an invite to a chat, not a board: its page goes on as who just joined
      token = r.token;
      store({ token, code });
      await enter();
    } catch (err) { $("joinErr").textContent = err instanceof Error ? err.message : String(err); } finally { joining = false; }
  };
  ($<HTMLInputElement>("name")).value = who().name; // from last time
  const code = linkCode(), kept = stored(code);
  const again = () => void enter().catch((e) => {
    // Only the host's "you are out" (`ended`, which drops the token) ends an invite: away, locked or in trouble, it is kept.
    if (token) { say(isUnreachable(e) ? LOST : `${e.message} This page keeps trying.`); window.setTimeout(again, 4000); return; }
    $("ended").classList.add("hidden");
    $("join").classList.remove("hidden");
  });
  if (kept) { token = kept.token; rememberHere(KEY, JSON.stringify(kept)); again(); }
  else { ($<HTMLInputElement>("code")).value = code; $("join").classList.remove("hidden"); }
}

setup();
