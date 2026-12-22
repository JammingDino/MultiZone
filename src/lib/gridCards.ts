import type { BoardChat, BoardItem, BoardWidget, Message, Trigger, TriggerRun, TriggerStep, UsageDay, WidgetFilter } from "./types";
import { bounds, type View } from "./board.ts";

// Chats as live cards on a board (The Grid, step 1: docs/designs/grid-on-boards.md, docs/designs/r29-grid.md): what a
// card shows and how it looks. No DOM here, so it is tested on its own; components/Board/chatCards.ts puts it on screen.

/** How a card's chat is doing. "private": a box a guest gets; "gone": the chat was deleted; "locked": behind its lock. */
export type CardState = "needs" | "working" | "done" | "idle" | "gone" | "locked" | "private" | "finished" | "failed";

export const CARD_RADIUS = 12;
/** What a card shows by its size on screen (never by the zoom number): name and state; then what it is doing and its last
 * words; then the chat itself, drawn as in its tab, once there is room to read it. */
export const levelOf = (screenW: number, screenH = Infinity): 0 | 1 | 2 => (screenW < 120 ? 0 : screenW < 280 || screenH < 150 ? 1 : 2);
/** However far out, a card that needs you stays this tall on screen, and this wide. */
export const NEEDS_MIN: [number, number] = [96, 40];
/** How big on screen, at zoom `z`, waiting card `it` is drawn: that much at least, but only as far as halfway to the other waiting
 * ones (`others`), so none lies on another's words. The same for both of a pair, whichever is asked for. */
export function waitingSize(it: Box, others: Box[], z: number): [number, number] {
  const big = (b: Box) => [Math.max(b.w * z, NEEDS_MIN[0]), Math.max(b.h * z, NEEDS_MIN[1])] as const, [bw, bh] = big(it);
  let w = bw, h = bh;
  for (const o of others) {
    const [ow, oh] = big(o), dx = Math.abs(it.x + it.w / 2 - o.x - o.w / 2) * z, dy = Math.abs(it.y + it.h / 2 - o.y - o.h / 2) * z;
    if (dx >= (bw + ow) / 2 || dy >= (bh + oh) / 2) continue;
    const gx = dx - ((it.w + o.w) * z) / 2, gy = dy - ((it.h + o.h) * z) / 2; // the room between the two as they are
    if (gx >= gy) w = Math.min(w, it.w * z + Math.max(0, gx - 2)); else h = Math.min(h, it.h * z + Math.max(0, gy - 2));
  }
  return [w, h];
}

/** The state behind a card's word, for a card given only its word (an export that includes the chats). */
export function stateOfWord(word: string): CardState {
  const k = word.toLowerCase();
  return k.startsWith("needs") ? "needs" : /^(working|writing|thinking|using)/.test(k) ? "working" : k.startsWith("done") || k.startsWith("new") ? "done" : k === "locked" ? "locked" : k.includes("deleted") ? "gone" : "idle";
}

/** A card's state in a word or two for its chip, whatever its size: the colour is never the only sign. */
export function chipWord(state: CardState, word: string): string {
  switch (state) {
    case "needs": return "Needs you";
    case "working": return "Working";
    case "done": return "New answer";
    case "gone": return "Deleted";
    default: return word.replace(/^✓ /, "").split(" · ")[0]!;
  }
}
// Made once: making one costs more than all else in a card's head.
const CLOCK = new Intl.DateTimeFormat([], { hour: "2-digit", minute: "2-digit" }), WEEKDAY = new Intl.DateTimeFormat([], { weekday: "short" }), DAY = new Intl.DateTimeFormat([], { day: "numeric", month: "short" });
/** When a chat last moved on, as a card has it: the time today, the day this week, else the date. Never "2m ago": a card that
 * nothing changes is not drawn again, so that would go stale. */
export function whenWord(at: number, now = new Date()): string {
  const d = new Date(at), days = Math.round((new Date(now).setHours(0, 0, 0, 0) - new Date(at).setHours(0, 0, 0, 0)) / 86_400_000);
  return (days <= 0 ? CLOCK : days < 7 ? WEEKDAY : DAY).format(d);
}

/** What a card knows of its chat, from the store: enough to say its state in a word. */
export interface CardFacts {
  exists: boolean;
  locked: boolean;
  streaming: { phase?: string; runningTool?: string | null; pendingTools?: { name: string; args?: string }[]; content?: string } | null;
  approvals: number;
  questions: number;
  unseen: boolean;
}
/** The state, and the word that says it (colour is never the only sign). */
export function stateOf(chat: string, f: CardFacts): { state: CardState; word: string } {
  if (!chat) return { state: "private", word: "Private chat" };
  if (!f.exists) return { state: "gone", word: "This chat was deleted" };
  if (f.locked) return { state: "locked", word: "Locked" };
  if (f.approvals || f.questions) return { state: "needs", word: f.questions && !f.approvals ? "Needs your answer" : "Needs you" };
  const st = f.streaming;
  if (st) {
    const tool = st.runningTool ?? st.pendingTools?.at(-1)?.name;
    const on = tool ? toolTarget(st.pendingTools?.filter((t) => t.name === tool).at(-1)?.args ?? "") : "";
    return { state: "working", word: tool ? `Using ${toolWord(tool)}${on ? `: ${on}` : ""}` : st.content ? "Writing" : "Thinking" };
  }
  return f.unseen ? { state: "done", word: "Done · new" } : { state: "idle", word: "Idle" };
}
/** What a tool works on, from its arguments as far as they have come: the file, the command, the address, the words. */
export function toolTarget(args: string): string {
  const m = /"(?:path|file_path|file|filename|command|cmd|url|query|pattern|name|title)"\s*:\s*"((?:[^"\\]|\\.){1,200})/.exec(args);
  if (!m) return "";
  const v = m[1]!.replace(/\\n/g, " ").replace(/\\(.)/g, "$1").replace(/\s+/g, " ").trim();
  return v.length > 60 ? v.slice(0, 59) + "…" : v;
}
/** A tool's name in plain words: read_file → read file. */
export const toolWord = (name: string) => name.replace(/^mcp__[^_]+__/, "").replace(/[_-]+/g, " ").trim().slice(0, 40);

/** One block of a card's words: a paragraph, a heading, a list line, code, or the user's own message. */
export interface Block { k: "p" | "h" | "li" | "code" | "you"; s: string }
const plain = (s: string) => s.replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/(\*\*|__|~~)(.+?)\1/g, "$2").replace(/`([^`]+)`/g, "$1").replace(/<[^>]+>/g, "");

/** A message's words as blocks, light enough to lay out thirty times over: markdown's shape, not its every detail. */
export function blocksOf(text: string, you = false): Block[] {
  if (you) { const s = plain(text).replace(/\s+/g, " ").trim(); return s ? [{ k: "you", s: s.length > 240 ? s.slice(0, 239) + "…" : s }] : []; }
  const out: Block[] = [];
  let para: string[] = [], code: string[] | null = null;
  const flush = () => { if (para.length) out.push({ k: "p", s: plain(para.join(" ")) }); para = []; };
  for (const line of text.split("\n")) {
    if (/^\s*(```|~~~)/.test(line)) { if (code) { out.push({ k: "code", s: code.join("\n") }); code = null; } else { flush(); code = []; } continue; }
    if (code) { code.push(line); continue; }
    const t = line.trim();
    if (!t) { flush(); continue; }
    const h = /^#{1,6}\s+(.*)$/.exec(t), li = /^([-*+]|\d+[.)])\s+(.*)$/.exec(t);
    if (h) { flush(); out.push({ k: "h", s: plain(h[1]!) }); }
    else if (li) { flush(); out.push({ k: "li", s: plain(li[2]!) }); }
    else if (/^\|.*\|$/.test(t)) { flush(); if (!/^\|[\s:|-]+\|$/.test(t)) out.push({ k: "code", s: t }); } // a table row, as it is
    else para.push(t);
  }
  if (code) out.push({ k: "code", s: code.join("\n") }); // still being written
  flush();
  return out;
}

/** About how many letters a card `w` x `h` on screen can show of its conversation (13 px words, 19 px lines). */
export const charsFor = (w: number, h: number) => Math.max(80, Math.round(((Math.max(0, w - 28) / 7) * Math.max(0, h - 64)) / 19));

/**
 * Only the end of the conversation that fits (`chars`): the newest blocks, the first of them cut at its start. A card keeps
 * this, not the whole answer, so laying one out stays cheap however long the chat is.
 */
export function tailOf(msgs: { role: string; text: string }[], chars: number): Block[] {
  const out: Block[] = [];
  let left = chars;
  for (let i = msgs.length - 1; i >= 0 && left > 0; i--) {
    const m = msgs[i]!, bs = blocksOf(m.role === "user" ? m.text : m.text.slice(-Math.max(chars * 2, 400)), m.role === "user");
    for (let k = bs.length - 1; k >= 0 && left > 0; k--) {
      const b = bs[k]!;
      if (b.s.length > left) { out.push({ ...b, s: "… " + b.s.slice(b.s.length - left).replace(/^\S*\s+/, "") }); left = 0; }
      else { out.push(b); left -= b.s.length + 20; } // a block's own line costs room too
    }
  }
  return out.reverse();
}

/**
 * A chat's newest messages for its card close up: those read for it (`read`), and those the window heard of since (`live`; for
 * a chat not opened in it, only what came while it was running). The window's own list as it is when it has them all.
 */
export function joinRows(read: Message[], live: Message[] | undefined): Message[] {
  if (!live?.length) return read;
  const have = new Set(live.map((m) => m.id)), only = read.filter((m) => !have.has(m.id));
  return only.length ? [...only, ...live].sort((a, b) => a.createdAt - b.createdAt) : live;
}

/** How long to leave it after `fails` failures in a row before asking again: 1 s, then twice as long each time, a minute at most. */
export const retryIn = (fails: number) => Math.min(60_000, 1000 * 2 ** fails);
/**
 * Something read for each chat a card shows, kept for the `max` chats last asked for: read once, again when the chat has moved
 * on, and after a failure when `retryIn` says. `told` hears when a chat's answer came, or it is worth asking for again.
 */
export class ChatReads<T> {
  private m = new Map<string, { at: number; v: T | null; asked: boolean; fails: number; wait: number }>();
  private max: number; private read: (chat: string, was: T | null) => Promise<T>; private told: (chat: string) => void;
  constructor(max: number, read: (chat: string, was: T | null) => Promise<T>, told: (chat: string) => void) { this.max = max; this.read = read; this.told = told; }
  /** What was last read for `chat`, null when nothing was yet; reads it (again) if that is from before `updatedAt`. */
  get(chat: string, updatedAt: number): T | null {
    const e = this.m.get(chat) ?? { at: -1, v: null, asked: false, fails: 0, wait: 0 };
    this.m.delete(chat); this.m.set(chat, e); // the last asked for goes last
    for (const old of this.m.keys()) { if (this.m.size <= this.max) break; this.m.delete(old); }
    if (e.at < updatedAt && !e.asked && Date.now() >= e.wait) {
      e.asked = true;
      const again = () => { if (this.m.get(chat) === e) this.told(chat); }; // let go of meanwhile: nobody is told
      this.read(chat, e.v).then((v) => { e.asked = false; e.v = v; e.at = updatedAt; e.fails = 0; again(); }, () => {
        const ms = retryIn(e.fails++);
        e.asked = false; e.wait = Date.now() + ms;
        setTimeout(again, ms);
      });
    }
    return e.v;
  }
  /** What was read for `chat`, however old; reads nothing. */
  peek(chat: string): T | null { return this.m.get(chat)?.v ?? null; }
  drop(chat: string) { this.m.delete(chat); }
  /** Lets go of every chat `ok` turns down. */
  keep(ok: (chat: string) => boolean) { for (const chat of [...this.m.keys()]) if (!ok(chat)) this.m.delete(chat); }
}

/** The cards that need you, nearest the middle of the view first: where "N need you" goes, in turn. */
export function needsOrder<T extends { x: number; y: number; w: number; h: number }>(cards: T[], mid: [number, number]): T[] {
  return [...cards].sort((a, b) => Math.hypot(a.x + a.w / 2 - mid[0], a.y + a.h / 2 - mid[1]) - Math.hypot(b.x + b.w / 2 - mid[0], b.y + b.h / 2 - mid[1]));
}

/**
 * The items as any picture of the board has them (export, copy as a picture, send to a chat, the agent's look at it): each
 * chat card an empty "Private chat" box, unless it was given its name to show (an export that includes the chats).
 */
export function pictureItems(items: BoardItem[]): BoardItem[] {
  if (!items.some((it) => it.t === "chat" || it.t === "goal" || it.t === "widget" || it.t === "window" || it.t === "auto" || (it.t === "image" && it.from))) return items;
  // shortcut: a goal frame is always a private box in a picture, even when the chats are included; draw its cards once asked
  const shown = new Set(items.flatMap((it) => (it.t === "chat" && it.title !== undefined ? [it.chat] : []))); // an agent's picture shows when its chat does
  return items.map((it) => ((it.t === "chat" && it.title === undefined) || it.t === "goal" || it.t === "widget" || it.t === "window" || it.t === "auto" || (it.t === "image" && it.from && !shown.has(it.from)) ? { t: "chat", chat: "", x: it.x, y: it.y, w: it.w, h: it.h, ...(it.pg ? { pg: it.pg } : {}) } : it));
}

// ── Step 2: cards you use (the real chat inside a card) ──

/** Under this size on screen a card shows its still words, not the real chat (it is too small to read or type in). */
export const READ_MIN: [number, number] = [300, 220];
/** How many cards keep their real chat ready at once (the last you used); the rest go back to still cards. */
export const LIVE_DEFAULT = 4;

/**
 * Where the view goes so card `c` can be used: as it is, if it is in sight and already big enough to read; else zoomed in
 * (never out) until it is, and centred, with room round it. `null`: no need to move.
 */
export function readingView(c: { x: number; y: number; w: number; h: number }, W: number, H: number, v: { x: number; y: number; z: number }, pad = 48): { x: number; y: number; z: number } | null {
  const sx = v.x + c.x * v.z, sy = v.y + c.y * v.z, sw = c.w * v.z, sh = c.h * v.z;
  const big = sw >= READ_MIN[0] && sh >= READ_MIN[1], inSight = sx >= 0 && sy >= 0 && sx + sw <= W && sy + sh <= H;
  if (big && inSight) return null;
  const fit = Math.min((W - 2 * pad) / c.w, (H - 2 * pad) / c.h);
  const z = big ? Math.min(v.z, fit) : Math.max(Math.min(fit, Math.max(READ_MIN[0] / c.w, READ_MIN[1] / c.h, 1)), v.z);
  return { x: W / 2 - (c.x + c.w / 2) * z, y: H / 2 - (c.y + c.h / 2) * z, z };
}

/** Under this zoom a card's words are too small to read (an ordinary card, 440 wide, then shows only its name: levelOf). */
export const READ_ZOOM = 0.65;
/**
 * Where the view goes when `b` was just added, on a board W by H whose bars cover `top` and `bottom` of it. `null`: it stays.
 * Things land at their own size on the board, as a card's words are laid out for it, and it is the view that comes to them:
 * too far out to read, or too close to see all of it, to `most` (100%) or what fits; what can't be read whole, from its start.
 * Just out of sight, it slides over at the same zoom, unless the place was chosen (`chosen`).
 */
export function landingView(b: Box, W: number, H: number, v: View, top: number, bottom: number, chosen: boolean, most = 1): View | null {
  const M = 12, room = H - top - bottom, slide = (at: number, size: number, lo: number, hi: number) => (at < lo || at + size > hi ? Math.max(lo + M, Math.min(at, hi - M - size)) : at);
  const sx = v.x + b.x * v.z, sy = v.y + b.y * v.z, sw = b.w * v.z, sh = b.h * v.z;
  if (v.z >= READ_ZOOM && sw <= W && sh <= room) {
    const x = slide(sx, sw, 0, W), y = slide(sy, sh, top, H - bottom);
    return chosen || (x === sx && y === sy) ? null : { x: v.x + x - sx, y: v.y + y - sy, z: v.z };
  }
  const wide = (W - 2 * M) / b.w, tall = (room - 2 * M) / b.h, fits = Math.min(wide, tall), z = Math.min(most, fits >= READ_ZOOM ? fits : Math.max(READ_ZOOM, wide));
  const at = (size: number, lo: number, span: number) => lo + Math.max(M, (span - size) / 2);
  return { x: at(b.w * z, 0, W) - b.x * z, y: at(b.h * z, top, room) - b.y * z, z };
}

/**
 * What lies on top of a chat card (after it in the list, and over it): the board draws these again above the cards, so ink
 * on a card is seen. `items`: their indices; `cards`: the cards' indices. Nothing on a card: both empty, and nothing extra
 * is drawn.
 */
export function overCards(items: BoardItem[]): { items: number[]; cards: number[] } {
  const cards: number[] = [], out: number[] = [];
  items.forEach((it, i) => {
    if (it.t === "chat" || it.t === "widget" || it.t === "window") { cards.push(i); return; }
    if (!cards.length || it.t === "frame" || it.t === "goal" || it.t === "auto") return;
    const b = bounds(it);
    if (cards.some((k) => { const c = items[k] as BoardChat; return b[0] < c.x + c.w && b[2] > c.x && b[1] < c.y + c.h && b[3] > c.y; })) out.push(i);
  });
  return { items: out, cards: out.length ? cards : [] };
}

type Box = { x: number; y: number; w: number; h: number };
/** Whether box `it` is in sight in view `v` of a board `W` by `H`, or within `m` screens of it. */
export const inSight = (it: Box, v: View, W: number, H: number, m = 0) => { const x = v.x + it.x * v.z, y = v.y + it.y * v.z; return x < W * (1 + m) && y < H * (1 + m) && x + it.w * v.z > -W * m && y + it.h * v.z > -H * m; };
/** What was laid out for view `from`, as a picture in view `to`: moved by x, y and scaled by k. */
export const through = (from: View, to: View) => { const k = to.z / from.z; return { x: to.x - from.x * k, y: to.y - from.y * k, k }; };

/** What a chat card takes along when it is moved: what lies on it (after it, its middle inside), as a frame does. */
export function onCards(items: BoardItem[], sel: number[]): number[] {
  const cs = sel.filter((i) => items[i]?.t === "chat");
  if (!cs.length) return [];
  const own = new Set(sel);
  return items.flatMap((it, i) => {
    if (own.has(i) || it.t === "chat" || it.t === "frame" || it.t === "goal" || it.t === "auto") return [];
    const b = bounds(it);
    const cx = (b[0] + b[2]) / 2, cy = (b[1] + b[3]) / 2;
    return cs.some((k) => { const c = items[k] as BoardChat; return k < i && cx >= c.x && cx <= c.x + c.w && cy >= c.y && cy <= c.y + c.h; }) ? [i] : [];
  });
}

/** The phone's list of a board's chats: those that need you, then those working, then the rest. */
export function chatsByState<T extends { state: CardState }>(cards: T[]): { needs: T[]; working: T[]; rest: T[] } {
  return { needs: cards.filter((c) => c.state === "needs"), working: cards.filter((c) => c.state === "working"), rest: cards.filter((c) => c.state !== "needs" && c.state !== "working") };
}

// ── Step 3: goals in detail ──
// A goal on a board is a frame ({t: "goal", goal}): the lead's chat on the left, the goal's line running right from it to
// the end, and each sub-agent a card on the line (one above, one below, in the plan's order), the line into it lit while it
// works. Finished ones are grey and small; merged work fills the line in up to it. Laid out here from the goal; nothing of it
// is stored but the goal's id.

export type ItemStatus = "pending" | "working" | "merged" | "done" | "failed" | "skipped";
/** What a goal frame needs of a goal (GET /api/goals/:id). */
export interface GoalFacts {
  leadChatId: string | null;
  items: { id: string; title: string; status: ItemStatus; chatId: string | null; attempts: number; spentUsd?: number; note?: string | null }[];
}
export interface GoalSlot extends Box { id: string; i: number; chat: string; title: string; status: ItemStatus; above: boolean; attempts: number; spent: number; note: string; jx: number }
export interface GoalShape { head: Box; lead: Box | null; trunkY: number; x0: number; end: [number, number]; slots: GoalSlot[] }

/** The goal frame's band at its top (name, state, progress, spend), and the room round what is in it, in board units. */
export const GOAL_HEAD = 96;
const PAD = 28, STEM = 44, GAP = 28, END_R = 22;
export const finishedStatus = (s: ItemStatus) => s === "merged" || s === "done" || s === "skipped";

/** Where everything of goal `g` goes in frame `f` (board units). */
export function goalLayout(f: Box, g: GoalFacts): GoalShape {
  const bodyH = Math.max(120, f.h - GOAL_HEAD), trunkY = f.y + GOAL_HEAD + bodyH / 2;
  const lw = Math.max(240, Math.min(440, f.w * 0.26)), lh = Math.max(140, Math.min(bodyH - 2 * PAD, 440, lw * 1.05));
  const lead = g.leadChatId ? { x: f.x + PAD, y: trunkY - lh / 2, w: lw, h: lh } : null;
  const x0 = f.x + PAD + lw, endX = f.x + f.w - PAD - END_R;
  const n = g.items.length, cols = Math.max(1, Math.ceil(n / 2));
  const sx0 = x0 + 64, colW = Math.max(60, (endX - END_R - 48 - sx0 - (cols - 1) * GAP) / cols);
  const half = Math.max(48, bodyH / 2 - STEM - PAD / 2);
  const slots = g.items.map((it, i): GoalSlot => {
    const col = Math.floor(i / 2), above = i % 2 === 0, w = Math.min(colW, 560);
    const h = Math.min(half, finishedStatus(it.status) ? 68 : it.status === "pending" ? 92 : it.status === "failed" ? 168 : Math.max(160, w * 0.8));
    const jx = sx0 + col * (colW + GAP) + colW / 2;
    return { id: it.id, i, chat: it.chatId ?? "", title: it.title, status: it.status, above, attempts: it.attempts, spent: it.spentUsd ?? 0, note: it.note ?? "",
      x: jx - w / 2, y: above ? trunkY - STEM - h : trunkY + STEM, w, h, jx };
  });
  return { head: { x: f.x, y: f.y, w: f.w, h: GOAL_HEAD }, lead, trunkY, x0, end: [endX, trunkY], slots };
}

/** How a sub-agent's card reads: its state by the item first (finished, failed), then by its chat while it works. */
export function subState(status: ItemStatus, chat: { state: CardState; word: string }, note = ""): { state: CardState; word: string } {
  if (chat.state === "needs" || chat.state === "locked") return chat; // waiting on you comes first, whatever the item is at
  switch (status) {
    case "merged": return { state: "finished", word: "✓ Merged" };
    case "done": return { state: "finished", word: "✓ Done" };
    case "skipped": return { state: "finished", word: "Skipped" };
    case "failed": return { state: "failed", word: "Couldn't finish" };
    case "pending": return { state: "idle", word: "Waiting to start" };
    default: return chat.state === "working" ? chat : { state: "working", word: note.split("\n")[0]!.slice(0, 80) || "Checking the work" }; // between turns: waiting its turn, the merge, the tests
  }
}

/** Spend as it reads on a card: "$0.14", "<$0.01". */
export const money = (n: number) => (n > 0 && n < 0.005 ? "<$0.01" : `$${n.toFixed(2)}`);

/**
 * The lines of goal shape `s`, in board units: the goal's line from the lead to the end, the part of it merged work has
 * filled in, and a branch into each sub-agent (lit while it works). Paths for an SVG with that frame as its view box.
 */
export function goalLines(s: GoalShape): { trunk: string; done: string; stems: { d: string; kind: "lit" | "finished" | "failed" | "waiting" }[] } {
  const y = s.trunkY, r = 16;
  const stems = s.slots.map((t) => {
    const edge = t.above ? t.y + t.h : t.y, dy = t.above ? -1 : 1;
    const kind = t.status === "working" ? "lit" as const : finishedStatus(t.status) ? "finished" as const : t.status === "failed" ? "failed" as const : "waiting" as const;
    // Lit: the way from the lead along the line and into the card; otherwise only the branch off the line.
    const d = kind === "lit" ? `M${s.x0} ${y}H${t.jx - r}Q${t.jx} ${y} ${t.jx} ${y + dy * r}V${edge}` : `M${t.jx} ${y}V${edge}`;
    return { d, kind };
  });
  const far = s.slots.filter((t) => finishedStatus(t.status) && t.status !== "skipped").reduce((m, t) => Math.max(m, t.jx), s.x0);
  return { trunk: `M${s.x0} ${y}H${s.end[0] - END_R}`, done: far > s.x0 ? `M${s.x0} ${y}H${far}` : "", stems };
}

/** A goal frame's size for `n` sub-agents (at least room for 4): the lead, then a column of two for each pair. Mirrors
 * src-tauri commands/boards.rs goal_size, which POST /api/goals/:id/board uses. */
export function goalSize(n: number): [number, number] {
  const cols = Math.max(1, Math.ceil(Math.max(4, n) / 2));
  return [Math.min(6000, 420 + cols * 340 + 120), 900];
}

// ── Step 5: review cards ──
// What waits for your yes (a tool approval, an agent's question, changes staged for review, a goal's card ready for your
// look) is a card beside what it belongs to: the chat's card, or the goal's frame. Laid out here; nothing of it is stored.

export type ReviewKind = "approval" | "question" | "changes" | "goal";
/** A review card's size on the board (board units): room for a short diff, the question's options, a goal card's rating. */
export const REVIEW_SIZE: Record<ReviewKind, [number, number]> = { approval: [440, 340], question: [400, 300], changes: [460, 360], goal: [400, 320] };
/** On screen at least this big, a review card is drawn, with the chat's own buttons; smaller, the chat's card (or the goal's band) says it waits. */
export const REVIEW_READ: [number, number] = [280, 180];
export const reviewReads = (r: Box, z: number) => r.w * z >= REVIEW_READ[0] && r.h * z >= REVIEW_READ[1];
/** What "N need you" brings into view on a board `W` by `H`: card `c` with its review cards, or only the first of those where both
 * would not leave it big enough to answer on. */
export function askReach(c: Box, revs: Box[], W: number, H: number, pad = 48): Box {
  const all = [c, ...revs], x = Math.min(...all.map((b) => b.x)), y = Math.min(...all.map((b) => b.y)), w = Math.max(...all.map((b) => b.x + b.w)) - x, h = Math.max(...all.map((b) => b.y + b.h)) - y;
  const z = Math.min((W - 2 * pad) / w, (H - 2 * pad) / h);
  return !revs.length || revs.every((r) => reviewReads(r, z)) ? { x, y, w, h } : revs[0]!;
}
const RGAP = 24;
const hits = (a: Box, b: Box) => a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y;
/** The word a review card says what it waits for with (colour is never the only sign). */
export function reviewWord(kind: ReviewKind, n = 1): string {
  switch (kind) {
    case "approval": return n > 1 ? `${n} tools wait for your yes` : "A tool waits for your yes";
    case "question": return "A question for you";
    case "changes": return n === 1 ? "1 change to look over" : `${n} changes to look over`;
    case "goal": return "Ready for your look";
  }
}

/**
 * Where review cards go: each group (the same `of`, in order) a column beside what it belongs to, on its right, else its
 * left, under it or over it, never on anything else on the board (`blocks`: every item's box; what `of` itself lies in, a
 * frame or ink round it, doesn't count) nor on another group's column. Where a side is taken it goes on past what is there,
 * and the side that keeps it nearest wins. Answers a box for each, in the order given. A group whose boxes in `prev` still
 * stand free keeps them: a card moves only when something now really lies on its place.
 */
export function reviewPlaces(wants: { kind: ReviewKind; of: Box }[], blocks: Box[], prev: (Box | undefined)[] = []): Box[] {
  const out: Box[] = new Array(wants.length), cols: Box[] = [];
  const groups = new Map<Box, number[]>();
  wants.forEach((w, i) => { const g = groups.get(w.of); if (g) g.push(i); else groups.set(w.of, [i]); });
  for (const [of, idx] of groups) {
    const W = Math.max(...idx.map((i) => REVIEW_SIZE[wants[i]!.kind][0])), H = idx.reduce((s, i) => s + REVIEW_SIZE[wants[i]!.kind][1], 0) + RGAP * (idx.length - 1);
    const taken = [...blocks.filter((b) => !(b.x <= of.x && b.y <= of.y && b.x + b.w >= of.x + of.w && b.y + b.h >= of.y + of.h)), ...cols];
    const old = idx.map((i) => prev[i]), at = old[0];
    let ny = at?.y ?? 0;
    if (at && old.every((o, k) => { const [w, h] = REVIEW_SIZE[wants[idx[k]!]!.kind], ok = o && o.x === at.x && o.y === ny && o.w === w && o.h === h; ny += h + RGAP; return ok; }) && !taken.some((t) => hits({ x: at.x, y: at.y, w: W, h: H }, t))) {
      cols.push({ x: at.x, y: at.y, w: W, h: H }); idx.forEach((i, k) => { out[i] = old[k]!; }); continue;
    }
    const sides = ([[1, 0], [-1, 0], [0, 1], [0, -1]] as const).map(([dx, dy]) => {
      const c = { x: dx > 0 ? of.x + of.w + RGAP : dx < 0 ? of.x - RGAP - W : of.x, y: dy > 0 ? of.y + of.h + RGAP : dy < 0 ? of.y - RGAP - H : of.y, w: W, h: H }, x0 = c.x, y0 = c.y;
      for (let b; (b = taken.find((t) => hits(c, t))); ) { // each step goes past one of them, so it ends
        if (dx) c.x = dx > 0 ? b.x + b.w + RGAP : b.x - RGAP - W; else c.y = dy > 0 ? b.y + b.h + RGAP : b.y - RGAP - H;
      }
      return { c, far: Math.abs(c.x - x0) + Math.abs(c.y - y0) };
    });
    const col = sides.reduce((a, b) => (b.far < a.far ? b : a)).c;
    cols.push(col);
    let y = col.y;
    for (const i of idx) { const [w, h] = REVIEW_SIZE[wants[i]!.kind]; out[i] = { x: col.x, y, w, h }; y += h + RGAP; }
  }
  return out;
}

/**
 * Where a new thing goes when its place was not chosen: at `c` if that is free, else the nearest place beside what is in
 * the way, never on anything there. A frame, a shape or a pen line that goes right round a place doesn't fill it. Nothing
 * free after 500 tries (a page full of ink): under all of it.
 */
export function freeSpot(c: Box, items: readonly BoardItem[]): [number, number] {
  const all = items.map((it) => { const [x, y, X, Y] = bounds(it); return { it, x, y, w: X - x, h: Y - y }; }).filter((b) => [b.x, b.y, b.w, b.h].every(Number.isFinite));
  const round = ({ it, ...b }: (typeof all)[number], at: Box) => (it.t === "frame" || it.t === "shape" || it.t === "stroke") && b.x <= at.x && b.y <= at.y && b.x + b.w >= at.x + at.w && b.y + b.h >= at.y + at.h
    && !(it.t === "stroke" && it.p.some((x, i) => i % 3 === 0 && x > at.x && x < at.x + at.w && it.p[i + 1]! > at.y && it.p[i + 1]! < at.y + at.h));
  const far = (p: [number, number]) => Math.hypot(p[0] - c.x, p[1] - c.y), seen = new Set<string>(), next: [number, number][] = [[c.x, c.y]];
  for (let n = 0; n < 500 && next.length; n++) {
    const [p] = next.splice(next.reduce((best, q, i) => (far(q) < far(next[best]!) ? i : best), 0), 1), at = { ...c, x: p![0], y: p![1] }, b = all.find((t) => hits(at, t) && !round(t, at));
    if (!b) return p!;
    for (const q of [[b.x + b.w + RGAP, at.y], [b.x - RGAP - c.w, at.y], [at.x, b.y + b.h + RGAP], [at.x, b.y - RGAP - c.h]] as [number, number][]) if (!seen.has(`${q}`)) { seen.add(`${q}`); next.push(q); }
  }
  return [c.x, Math.max(...all.map((b) => b.y + b.h)) + RGAP];
}

// ── Step 7: widgets ──
// A widget on a board ({t: "widget", kind, filter}) is a card the window fills in from the app: a list of chats filtered by
// zone, project, state and words; the chats that need you; today's spend; a goal's progress. Nothing of what it shows is
// stored. components/Board/chatCards.ts puts it on screen, at most `gridCardUpdatesPerSecond` times a second.

/** A widget's size when none is given, by kind: tall enough for the rows it lists. */
export const WIDGET_SIZE: Record<string, [number, number]> = { chats: [380, 460], needs: [380, 320], spend: [320, 200], goal: [380, 210], "goals-week": [340, 230] };
/** Its name in its head. */
export function widgetTitle(w: Pick<BoardWidget, "kind" | "filter">, names: { zone?: string; project?: string; goal?: string } = {}): string {
  const f = w.filter ?? {};
  switch (w.kind) {
    case "needs": return "Needs you";
    case "spend": return "Today's spend";
    case "goals-week": return names.goal ? `This week: ${names.goal}` : "Goals this week";
    case "goal": return names.goal || "A goal";
    case "chats": {
      const of = names.project || names.zone;
      const st = f.state === "needs" ? "Needing you" : f.state === "working" ? "Working" : f.state === "done" ? "Done" : "";
      return [st || "Chats", of ? `in ${of}` : "", f.q ? `with "${f.q}"` : ""].filter(Boolean).join(" ");
    }
    default: return "Widget";
  }
}

/** A chat as a widget's list has it: its name, where it is and how it is doing (gridCards stateOf). */
export interface WidgetChat { id: string; title: string; zoneId: string | null; projectId: string | null; updatedAt: number; state: CardState; word: string }
/** Which of a widget's three states a chat is in: needs you, working, or done (anything else that is there to open). */
export const stateGroup = (s: CardState): "needs" | "working" | "done" | null => (s === "needs" ? "needs" : s === "working" ? "working" : s === "done" || s === "idle" || s === "finished" || s === "failed" ? "done" : null);

/**
 * The chats a list widget shows, by its filter: in the zone and project, in the state, with every word in the name (any
 * case). Those that need you first, then those working, then the rest; newest first in each. Deleted, locked and guests'
 * private chats never show (a locked chat's name stays behind its lock).
 */
export function widgetRows(f: WidgetFilter | undefined, chats: WidgetChat[]): WidgetChat[] {
  const words = (f?.q ?? "").toLowerCase().split(/\s+/).filter(Boolean);
  const rank = (c: WidgetChat) => (c.state === "needs" ? 0 : c.state === "working" ? 1 : 2);
  return chats.filter((c) => {
    const g = stateGroup(c.state);
    if (!g || (f?.state && g !== f.state)) return false;
    if (f?.zone && c.zoneId !== f.zone) return false;
    if (f?.project && c.projectId !== f.project) return false;
    const name = c.title.toLowerCase();
    return words.every((w) => name.includes(w));
  }).sort((a, b) => rank(a) - rank(b) || b.updatedAt - a.updatedAt);
}

/** Today's spend from the usage history's days: the total, how many requests, and the zones that spent most (at most 3). */
export function spendToday(days: UsageDay[], today: string): { total: number; requests: number; priced: boolean; zones: { name: string; cost: number }[] } {
  const rows = days.filter((d) => d.day === today);
  const by = new Map<string, number>();
  let total = 0, requests = 0, priced = false;
  for (const d of rows) {
    requests += d.requests;
    if (d.cost == null) continue;
    priced = true; total += d.cost;
    const k = d.zoneName || "Other";
    by.set(k, (by.get(k) ?? 0) + d.cost);
  }
  const zones = [...by].map(([name, cost]) => ({ name, cost })).filter((z) => z.cost > 0).sort((a, b) => b.cost - a.cost).slice(0, 3);
  return { total, requests, priced, zones };
}
/** What each of the last `n` days cost, today last, for the widget's little line. */
export function spendDays(days: UsageDay[], today: Date, n = 7): number[] {
  return Array.from({ length: n }, (_, i) => { const d = localDay(new Date(today.getFullYear(), today.getMonth(), today.getDate() - (n - 1 - i))); return days.reduce((sum, u) => sum + (u.day === d ? u.cost ?? 0 : 0), 0); });
}
/** The local day as the usage history names it (YYYY-MM-DD). */
export const localDay = (d = new Date()) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

// ── Step 7: windows ──
// Any tab of the app on a board ({t: "window", tab, chat?}): far out a picture of itself (the last it showed), at reading size
// the real thing, at most `gridLiveWindows` real at once with the chat cards in use. components/Board/chatCards.ts lays them
// out; components/Chat/ChatPanel WindowInCard draws the real one.

/** A window's size when none is given (src-tauri commands/boards.rs WINDOW). */
export const WINDOW_SIZE: [number, number] = [560, 420];
/** The workspace sections a window can show, each about one chat (src-tauri commands/boards.rs WINDOW_SECTIONS). */
export const WINDOW_SECTIONS = ["browser", "terminals", "files", "plan", "context", "research", "review", "study", "chat"] as const;
export type WindowKind = "section" | "goal" | "goals" | "automations" | "everything" | "plan" | "study" | "file";
/** What tab `tab` is as a window and its name; null for a tab that can't sit on a board (a board, the new-chat screen, the sidebar, Settings, a chat: that is a chat card). */
export function windowOf(tab: string): { kind: WindowKind; name: string; section?: string } | null {
  if (tab.startsWith("@ws:")) {
    const s = tab.slice(4);
    if (!(WINDOW_SECTIONS as readonly string[]).includes(s)) return null;
    const name = { browser: "Browser", terminals: "Terminal", files: "Files", plan: "Plan", context: "Context", research: "Research", review: "Review", study: "Study", chat: "Chat details" }[s] ?? s;
    return { kind: "section", name, section: s };
  }
  if (tab === "goal:all") return { kind: "goals", name: "Goals" };
  if (tab.startsWith("goal:") && tab.length > 5) return { kind: "goal", name: "Goal" };
  if (tab === "@settings:automations") return { kind: "automations", name: "Automations" };
  if (tab === "@everything") return { kind: "everything", name: "Everything" };
  if (tab.startsWith("plan:") && tab.length > 5) return { kind: "plan", name: "Plan" };
  if (tab.startsWith("study:")) return { kind: "study", name: "Study" };
  if (/^(\/|\\\\|[A-Za-z]:[\\/])/.test(tab)) return { kind: "file", name: tab.slice(Math.max(tab.lastIndexOf("/"), tab.lastIndexOf("\\")) + 1) || tab };
  return null;
}
/** The chat a window's tab belongs to, if any: a workspace section's (stored beside it) or a plan's. Locked with it. */
export const windowChat = (w: { tab: string; chat?: string }): string | null => (w.tab.startsWith("@ws:") ? w.chat || null : w.tab.startsWith("plan:") ? w.tab.slice(5) : null);

/**
 * Which ready windows to make real now that the view is still: those in sight at reading size, nearest the middle first, as
 * many as there is room for under `max` beside those already real and shown (and the one you are in). The real ones out of
 * sight make room first, the longest unused first (`live` is most recent first).
 */
export function ripen<T extends { key: string; shown: boolean }>(live: T[], entered: T | null, want: string[], max: number): { add: string[]; drop: T[] } {
  const busy = live.filter((l) => l.shown || l === entered);
  const add = want.filter((k) => !live.some((l) => l.key === k)).slice(0, Math.max(0, max - busy.length));
  const over = live.length + add.length - max;
  const spare = live.filter((l) => !l.shown && l !== entered).reverse();
  return { add, drop: over > 0 ? spare.slice(0, over) : [] };
}

// ── Step 8: automations on a board ──
// An automation on a board is a frame ({t: "auto", trigger, np?}) of nodes read left to right: what sets it off, its first
// run, then each step (a zone and its prompt, or an approval that waits for your tick), each "only if" check as a node
// before its step. The arrows between them are the order. Laid out here from the automation; the frame stores only the
// trigger's id and the places of nodes moved by hand.

export type AutoNodeKind = "on" | "run" | "ok" | "if";
/** A node: `key` names it in the frame's `np` (on, s1, s2…, if2…), `step` its step number (1 is the automation's own run,
 * 0 what sets it off), `i` its index in the trigger's steps (-1 for on and s1). */
export interface AutoNode { key: string; kind: AutoNodeKind; step: number; i: number; title: string; body: string; zoneId: string | null }
export type AutoState = "idle" | "working" | "done" | "failed" | "waiting" | "skipped";
export interface AutoBox { key: string; x: number; y: number; w: number; h: number }

/** The frame's band at its top (name, on or off, last runs), in board units. */
export const AUTO_HEAD = 64;
const AUTO_PAD = 40, AUTO_GAP = 70;

const ON_WORDS: Record<string, string> = { folder: "A file in a folder", webhook: "A web call", schedule: "On a schedule", imap: "An email", gmail: "An email", calendar: "A calendar event", github: "On GitHub" };

/** What sets automation `t` off, in a few words: the folder, the time, the repo. */
function onBody(t: Pick<Trigger, "kind" | "config">): string {
  const c = t.config ?? {};
  switch (t.kind) {
    case "folder": return [c.path, Array.isArray(c.globs) && c.globs.length ? c.globs.join(", ") : ""].filter(Boolean).join(" · ");
    case "schedule": return c.repeat === "interval" ? `Every ${c.intervalMinutes ?? "?"} min` : c.repeat === "weekly" ? `Weekly at ${c.timeOfDay ?? "?"}` : `Daily at ${c.timeOfDay ?? "?"}`;
    case "imap": return [c.username, c.from && `from ${c.from}`, c.subject && `"${c.subject}"`].filter(Boolean).join(" · ");
    case "gmail": return c.query ?? "";
    case "calendar": return c.icsUrl ? `${c.minutesBefore ?? 15} min before each event` : c.mode === "new" ? "A new event" : `${c.minutesBefore ?? 15} min before an event`;
    case "github": return [c.repo, c.event].filter(Boolean).join(" · ");
    default: return c.public ? "From anywhere" : "From this computer";
  }
}

/** Only if…, in words. */
export function ifWords(c: { type: string; text?: string; question?: string; step?: number }): string {
  const of = c.step ? `step ${c.step}'s answer` : "the answer";
  return c.type === "model" ? `The model says yes: ${c.question ?? ""}` : `${of} ${c.type === "notContains" ? "doesn't contain" : "contains"} "${c.text ?? ""}"`;
}

/** The nodes of automation `t`, in order. */
export function autoNodes(t: Pick<Trigger, "kind" | "config" | "prompt" | "zoneId" | "steps">): AutoNode[] {
  const out: AutoNode[] = [
    { key: "on", kind: "on", step: 0, i: -1, title: ON_WORDS[t.kind] ?? "When it happens", body: onBody(t), zoneId: null },
    { key: "s1", kind: "run", step: 1, i: -1, title: "Step 1", body: t.prompt, zoneId: t.zoneId },
  ];
  (t.steps ?? []).forEach((st, i) => {
    const n = i + 2;
    if (st.if) out.push({ key: `if${n}`, kind: "if", step: n, i, title: "Only if", body: ifWords(st.if), zoneId: null });
    if (st.type === "approval") out.push({ key: `s${n}`, kind: "ok", step: n, i, title: "Wait for your tick", body: st.message ?? "", zoneId: null });
    else out.push({ key: `s${n}`, kind: "run", step: n, i, title: `Step ${n}`, body: st.prompt, zoneId: st.zoneId ?? t.zoneId });
  });
  return out;
}

/** Automation `t` with node `n`'s words (and zone, for a step that runs) changed: the pieces of a write that the frame's own Change saves. */
export function withNodeText(t: Pick<Trigger, "prompt" | "zoneId" | "steps">, n: Pick<AutoNode, "i" | "kind">, text: string, zoneId: string | null): { prompt: string; zoneId: string | null; steps: TriggerStep[] } {
  if (n.i < 0) return { prompt: text, zoneId: zoneId || t.zoneId, steps: t.steps };
  const steps = [...t.steps], st = steps[n.i]!;
  steps[n.i] = n.kind === "ok" ? { ...st, message: text } as TriggerStep : { ...st, type: "run", prompt: text, zoneId: zoneId || null } as TriggerStep;
  return { prompt: t.prompt, zoneId: t.zoneId, steps };
}

const NODE_W: Record<AutoNodeKind, number> = { on: 260, run: 260, ok: 260, if: 260 };
const NODE_H: Record<AutoNodeKind, number> = { on: 150, run: 210, ok: 150, if: 130 };

/** Where each node of frame `f` goes (board units): in a row along the middle, or where it was moved to (`np`, from the frame's corner). */
export function autoLayout(f: { x: number; y: number; w: number; h: number; np?: Record<string, [number, number]> }, nodes: AutoNode[]): AutoBox[] {
  const mid = f.y + AUTO_HEAD + Math.max(0, f.h - AUTO_HEAD) / 2;
  let x = f.x + AUTO_PAD;
  return nodes.map((n) => {
    const w = NODE_W[n.kind], h = Math.min(NODE_H[n.kind], Math.max(60, f.h - AUTO_HEAD - 24));
    const p = f.np?.[n.key];
    const b = p && p.every(Number.isFinite) ? { key: n.key, x: f.x + p[0], y: f.y + p[1], w, h } : { key: n.key, x, y: mid - h / 2, w, h };
    x += w + AUTO_GAP;
    return b;
  });
}

/** The arrows between the nodes, in order (board units): from each one's right side to the next one's left. */
export function autoLines(boxes: AutoBox[]): { into: string; d: string; head: [number, number, number] }[] {
  const out: { into: string; d: string; head: [number, number, number] }[] = [];
  for (let i = 0; i + 1 < boxes.length; i++) {
    const a = boxes[i]!, b = boxes[i + 1]!;
    const x1 = a.x + a.w, y1 = a.y + a.h / 2, x2 = b.x, y2 = b.y + b.h / 2, k = Math.max(30, Math.abs(x2 - x1) / 2);
    const d = Math.abs(y2 - y1) < 0.5 && x2 > x1 ? `M${x1} ${y1}H${x2 - 2}` : `M${x1} ${y1}C${x1 + k} ${y1} ${x2 - k} ${y2} ${x2 - 2} ${y2}`;
    out.push({ into: b.key, d, head: [x2, y2, 0] });
  }
  return out;
}

/** Where an arrow from a node starts: the middle of its lower edge, as fractions of the frame `f`. */
export function autoAnchor(f: { x: number; y: number; w: number; h: number }, b: { x: number; y: number; w: number; h: number }): [number, number] {
  return [(b.x + b.w / 2 - f.x) / f.w, (b.y + b.h - f.y) / f.h];
}

/** The board's items with the arrows that start from node `key` of frame `frame` leaving from `af`: they follow a node that was moved. */
export function followNode<T extends { t: string; a?: string; ap?: string; af?: [number, number] }>(items: T[], frame: string, key: string, af: [number, number]): T[] {
  return items.map((s) => (s.t === "shape" && s.a === frame && s.ap === key ? { ...s, af } : s));
}

/** How each node did in run `r` (none: nothing has run): its state, a word, and the chat it ran in. */
export function autoStates(nodes: AutoNode[], r: TriggerRun | null): Record<string, { state: AutoState; word: string; chat?: string }> {
  const out: Record<string, { state: AutoState; word: string; chat?: string }> = {};
  for (const n of nodes) out[n.key] = { state: "idle", word: n.kind === "ok" ? "Waits for your tick" : n.kind === "on" ? "Waiting for it" : "" };
  if (!r) return out;
  out.on = { state: "done", word: r.source };
  for (const n of nodes) {
    if (n.kind === "on") continue;
    const e = r.steps[n.step - 1];
    if (!e) continue;
    if (n.kind === "if") {
      const c = e.condition;
      if (c) out[n.key] = c.result ? { state: "done", word: "Yes" } : { state: "skipped", word: "No: the step was skipped" };
      continue;
    }
    const chat = e.chatId ?? e.attempts?.at(-1)?.chatId ?? undefined;
    const st = e.status;
    out[n.key] = st === "running" ? { state: "working", word: "Working", chat }
      : st === "retrying" ? { state: "working", word: `Trying again (${(e.attempts?.length ?? 0) + 1})`, chat }
      : st === "waiting" ? { state: "waiting", word: e.message ? "Waiting for your tick" : "Waiting for you", chat }
      : st === "done" ? { state: "done", word: "✓ Done", chat }
      : st === "approved" ? { state: "done", word: "✓ Ticked", chat }
      : st === "skipped" ? { state: "skipped", word: "Skipped", chat }
      : st === "rejected" ? { state: "failed", word: "Turned down", chat }
      : st === "stopped" ? { state: "failed", word: "Stopped", chat }
      : st === "cut_off" ? { state: "waiting", word: "Cut off: it asks you", chat }
      : { state: "failed", word: e.error ? `Failed: ${e.error}` : "Failed", chat };
  }
  return out;
}

/** An automation frame's size for `n` nodes. Mirrors src-tauri commands/boards.rs auto_size. */
export function autoSize(n: number): [number, number] {
  const k = Math.max(2, n);
  return [Math.min(6000, 190 + k * 260 + (k - 1) * 70), 440]; // and room after the last node for "+ Step" and "+ Tick"
}
