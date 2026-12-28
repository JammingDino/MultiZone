import type { BoardChat, BoardItem, BoardWidget, Message, UsageDay, WidgetFilter } from "./types";
import { bounds, type Clear, type View } from "./board.ts";

// Chats as live cards on a board (The Grid, step 1: docs/designs/grid-on-boards.md, docs/designs/r29-grid.md): what a
import { cut } from "./scripts.ts";
// card shows and how it looks. No DOM here, so it is tested on its own; components/Board/chatCards.ts puts it on screen.

/** How a card's chat is doing. "private": a box a guest gets; "gone": the chat was deleted; "locked": behind its lock. */
export type CardState = "needs" | "working" | "done" | "idle" | "gone" | "locked" | "private" | "finished" | "failed";

export const CARD_RADIUS = 12;
/** What a card shows by its size on screen (never by the zoom number): its summary (farPlan); then its name, state, what it is doing and its last
 * words; then the chat itself, drawn as in its tab, once there is room to read it. */
export const levelOf = (screenW: number, screenH = Infinity): 0 | 1 | 2 => (screenW < 200 || screenH < 120 ? 0 : screenW < 280 || screenH < 150 ? 1 : 2);
/** A goal's or automation's frame shows its summary (farPlan) while one of its cards, `cardW` wide on the board, is too narrow on screen for its name (one narrow on the board too, till it is as big as it gets). */
export const FAR_CARD = 116;
export const isFar = (cardW: number, z: number) => Math.max(cardW, 150) * z < FAR_CARD;
/** What a summary has to say, for how much of it fits. `big`: how many figures wide its number is, `of`: how many letters say what it is of; `short`: how many figures wide the two are as "1/5"; `first`: its number before its name (a widget); `word`: how many letters say how it is. */
export interface FarHas { title: string; big?: number; of?: number; short?: number; first?: boolean; word?: number; need?: boolean; bar?: boolean; /** How many letters its line has, and whether that is a question for you: that is never cut to a few words. */ now?: number; asks?: boolean; sub?: boolean; rows?: number; /** How many letters the longest name of its steps has. */ long?: number }
export interface FarPlan { pad: number; gap: number; /** Sizes in px: its name, its number, the rest. */ t: number; b: number; s: number; lines: number; /** How it is: under its name, beside it, or only its mark (in its name, or `below` it). */ word: "" | "under" | "beside" | "mark" | "below"; big: boolean; of: boolean; need: boolean; bar: boolean; /** How many lines of what it is at. */ now: number; sub: boolean; rows: number; cols: number; /** Its steps' names take a second line before they are cut. */ two: boolean; /** Its steps, each only by how it went: beside how it is, or on a line of their own. */ marks: "" | "beside" | "under" }
/**
 * What a goal, automation, widget or window says from far out, and how big, in `w` by `h` px on screen: a page of its own, laid out
 * for that room, never a shrunken copy. Its name first (a widget's number), then how it is and what needs you, then the rest as far
 * as whole lines of it fit; no words under 12 px.
 */
export function farPlan(w: number, h: number, has: FarHas): FarPlan {
  const clamp = (a: number, v: number, z: number) => Math.max(a, Math.min(z, v));
  const letters = has.title.length * 0.56, pad = clamp(3, Math.min(w, h) * 0.075, 20), side = Math.max(pad, w < 80 ? 4 : 7), iw = Math.max(1, w - 2 * side), ih = h - 2 * pad, gap = clamp(2, ih * 0.035, 10);
  const s = clamp(12, Math.min(iw / 20, ih / 11), 16), most = clamp(12, Math.min(iw / 9.5, ih / (has.first ? 6 : has.rows ? 5.6 : 4.6)), 26), t = Math.min(most, Math.max(14, iw / (letters + 1.5))) /* a long name is a little smaller before it is cut */, line = t * 1.22;
  const wide = (digits: number) => iw / (Math.max(2, digits) * 0.64), n = has.big || 1, said = has.of ?? 0, small = (iw - 5 - said * 6.6) / (n * 0.64); // its number with what that is of in words of 12 px
  const all = small < 26 ? small : Math.max(26, wide(n + 1 + said * 0.45)), of = said > 0 && all >= 15; // the words go before the number gets small
  let b = has.big ? clamp(13, Math.min(of ? all : wide(has.short ?? n), ih * (has.first ? 0.62 : 0.3)), has.first ? 84 : 58) : 0;
  const two = letters * t > iw * 0.92 && ih - 2 * line - gap >= 26 ? 2 : 1;
  if (has.first && ih - line - gap >= 13) b = Math.min(b, (ih - two * line - gap) / 1.05); // the number never pushes its own name out, nor a long one's second line
  let left = ih + gap; // each line brings the gap before it, the first has none
  const take = (want: unknown, tall: number) => { const ok = !!want && left >= tall + gap; if (ok) left -= tall + gap; return ok; };
  const plan: FarPlan = { pad, gap, t, b, s, lines: 1, word: "", big: false, of, need: false, bar: false, now: 0, sub: false, rows: 0, cols: 1, two: false, marks: "" };
  if (w < 56 || h < 22) return { ...plan, lines: has.first && has.big ? 0 : has.word ? 0 : 1, word: has.first ? "" : has.word ? "mark" : "", big: !!has.first && !!has.big }; // a speck: one thing
  if (has.first) plan.big = take(has.big, b * 1.05);
  if (!take(true, line) && plan.big) plan.lines = 0;
  // A long name is cut to a few letters on a small card: its second line comes before a line for how it is (that goes in the
  // name). So too where a button under it already says what it waits for.
  const kept = iw < 128 ? 0 : (has.big ? b * 1.05 + gap : 0) + s * 1.75 + gap; // on a bigger one the number and the button keep their room
  if ((iw < 128 || has.need) && plan.lines && !has.first && letters * t > iw * 0.92 && left >= line + gap + kept && take(true, line)) { plan.lines = 2; plan.need = take(has.need, s * 1.75); plan.big = take(has.big, b * 1.05); } // before how it is, which can be a mark
  const chip = has.word ? has.word * s * 0.56 + 30 : 0;
  const steps = has.rows && !has.now, low = steps && ih < line + s * 1.5 + s * 1.7 + 2 * gap; // too low for its name, how it is and its steps under each other
  if (chip) plan.word = low && chip + letters * t + 24 <= iw ? "beside" : take(chip <= iw, s * 1.5) ? "under" : iw >= 72 && chip + letters * t + 24 <= iw ? "beside" : iw < 72 && take(true, s * 1.35) ? "below" : "mark";
  plan.need ||= take(has.need, s * 1.75);
  if (!has.first) plan.big ||= take(has.big, b * 1.05);
  for (const need = letters * t + (iw < 72 ? 0 : 20); plan.lines && plan.lines < (has.first || has.asks ? 2 : 3) && need > plan.lines * iw * 0.92 && left >= line && !(has.first && !plan.big); ) { plan.lines++; left -= line; }
  plan.bar = take(has.bar && (plan.big || !has.big), 7);
  if (has.rows) { // its steps, each with its name: side by side where their names fit whole, or as many as it takes to show them all while a name still reads
    const step = s * ((has.long ?? 0) * 0.54 + 3.05); // a mark, the longest name and the gap after it
    const tall = Math.floor((left - gap) / (s * 1.7)), across = clamp(1, Math.floor(iw / (has.now ? 140 : left - gap >= s * 2.95 ? 88 : s * 10)), 6); // on one line a narrow one is three letters and "…"
    if (tall > 0 && (!has.now || tall * across >= has.rows)) { // where they would be cut, what it is at now says more
      plan.cols = clamp(1, Math.max(Math.ceil(has.rows / tall), Math.min(3, Math.floor((iw + s * 1.2) / Math.max(180, step)))), across); plan.rows = Math.min(tall, Math.ceil(has.rows / plan.cols));
      plan.two = plan.cols * step > iw + s * 1.2 && plan.rows * s * 2.95 + gap <= left;
      left -= plan.rows * s * (plan.two ? 2.95 : 1.7) + gap;
    }
  }
  if (steps && !plan.rows) { const run = has.rows! * s * 1.6; plan.marks = plan.word === "under" && chip + 8 + run <= iw ? "beside" : run <= iw && take(true, s * 1.4) ? "under" : ""; }
  if (!plan.rows && has.now) { // a question as far as it takes, or not at all: a few words of it say nothing
    const want = Math.min(has.asks ? 5 : 2, Math.ceil((has.now * s * 0.54) / (iw * 0.9))), n = Math.min(want, Math.floor((left - gap) / (s * 1.4)));
    if (n >= (has.asks ? Math.min(3, want) : 1) && take(true, n * s * 1.4)) plan.now = n;
  }
  plan.sub = take(has.sub, s * 1.4);
  return plan;
}
const NAME = 7; // px a letter of a 14 px name takes, about
/** How wide a goal's name stands beside its summary, on two lines at most. */
export const besideWide = (title: string) => Math.ceil(Math.min(title.length * NAME + 12, Math.max(80, (title.length * NAME) / 2 + 16)));
/**
 * The goals of a board, seen at zoom `z` in a window `W` px wide, whose names stand in the empty board at their right: only where a
 * name would be cut on its summary, and then every such name has room there, so the board reads one way. The room ends at the next
 * thing at a goal's height, and at the window's edge as it is with the whole board in the middle: moving about changes nothing.
 */
export function namesBeside(items: readonly BoardItem[], z: number, W: number, title: (goal: string) => string): Set<BoardItem> {
  const small = items.filter((it): it is Extract<BoardItem, { t: "goal" }> => it.t === "goal" && it.w * z < 150), out = new Set<BoardItem>();
  const cut = (it: (typeof small)[number]) => title(it.goal).length * NAME + 20 > 2 * (it.w * z - 14);
  if (!small.some(cut)) return out;
  const boxes = items.map(bounds), left = Math.min(...boxes.map((b) => b[0])), right = Math.max(...boxes.map((b) => b[2])), spare = (W / z - (right - left)) / 2;
  for (const c of small) {
    let to = right + spare;
    for (const [x, y, X, Y] of boxes) if (Y > c.y && y < c.y + c.h && X > c.x + c.w) to = Math.min(to, x >= c.x + c.w ? x : x <= c.x ? X : c.x + c.w); // a frame round it ends it too
    if ((to - c.x - c.w) * z >= besideWide(title(c.goal)) + 12) out.add(c); else if (cut(c)) return new Set();
  }
  return out;
}
/** How tall a summary `w` px wide is drawn where the board is empty under it: a tile its words fit on, not the thin strip its place has shrunk to. */
export const farTall = (w: number) => Math.min(w * 1.28, Math.max(96, Math.min(w * 0.6, 220)));
/** How far below its foot (board units) every card, widget, window and automation of a board could go and touch nothing: the least of them all, so a row stays even. A frame or ink right round one ends it too. */
export function roomUnder(items: readonly BoardItem[]): number {
  const boxes = items.map(bounds);
  let room = Infinity;
  for (const [k, c] of items.entries()) if ((c.t === "chat" && !c.sub) || c.t === "widget" || c.t === "window" || c.t === "auto" || c.t === "notebook") { // a goal's own cards stay as its frame lays them out
    const foot = c.y + c.h;
    for (let i = 0; i < boxes.length; i++) {
      if (i === k) continue;
      const [x, y, X, Y] = boxes[i];
      if (X <= c.x + 4 || x >= c.x + c.w - 4 || Y <= foot) continue; // beside it, over it or on it
      room = Math.min(room, y >= foot ? y - foot : y <= c.y ? Y - foot : 0);
    }
    if (room <= ROOM_LEFT) return 0;
  }
  return room - ROOM_LEFT;
}
const ROOM_LEFT = 12; // kept free, board units
/** However far out, a card that needs you stays this tall on screen, and this wide. */
export const NEEDS_MIN: [number, number] = [64, 40];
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

const PLAN_WAITS = "A plan is waiting for you";

/** The state behind a card's word, for a card given only its word (an export that includes the chats). */
export function stateOfWord(word: string): CardState {
  const k = word.toLowerCase();
  return k.startsWith("needs") || word === PLAN_WAITS ? "needs" : /^(working|writing|thinking|using)/.test(k) ? "working" : k.startsWith("done") || k.startsWith("new") ? "done" : k === "locked" ? "locked" : k.includes("deleted") ? "gone" : "idle";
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
  /** A plan of its waits for the user (homeFeed's `planWaits`). */
  plan?: boolean;
  unseen: boolean;
}
/** The state, and the word that says it (colour is never the only sign). */
export function stateOf(chat: string, f: CardFacts): { state: CardState; word: string } {
  if (!chat) return { state: "private", word: "Private chat" };
  if (!f.exists) return { state: "gone", word: "This chat was deleted" };
  if (f.locked) return { state: "locked", word: "Locked" };
  if (f.approvals || f.questions) return { state: "needs", word: f.questions && !f.approvals ? "Needs your answer" : "Needs you" };
  if (f.plan) return { state: "needs", word: PLAN_WAITS };
  const st = f.streaming;
  if (st?.phase === "away") return { state: "idle", word: "Connection lost" };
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
  return v.length > 60 ? cut(v, 59) + "…" : v;
}
/** A tool's name in plain words: read_file → read file. */
export const toolWord = (name: string) => cut(name.replace(/^mcp__[^_]+__/, "").replace(/[_-]+/g, " ").trim(), 40);

/** One block of a card's words: a paragraph, a heading, a list line, code, or the user's own message. */
export interface Block { k: "p" | "h" | "li" | "code" | "you"; s: string }
const plain = (s: string) => s.replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/(\*\*|__|~~)(.+?)\1/g, "$2").replace(/`([^`]+)`/g, "$1").replace(/<[^>]+>/g, "");

/** A message's words as blocks, light enough to lay out thirty times over: markdown's shape, not its every detail. */
export function blocksOf(text: string, you = false): Block[] {
  if (you) { const s = plain(text).replace(/\s+/g, " ").trim(); return s ? [{ k: "you", s: s.length > 240 ? cut(s, 239) + "…" : s }] : []; }
  const out: Block[] = [];
  let para: string[] = [], code: string[] | null = null;
  const flush = () => { if (para.length) out.push({ k: "p", s: plain(para.join(" ")) }); para = []; };
  for (const line of text.split("\n")) {
    if (/^\s*(```|~~~)/.test(line)) { if (code) { out.push({ k: "code", s: code.join("\n") }); code = null; } else { flush(); code = []; } continue; }
    if (code) { code.push(line); continue; }
    const t = line.trim();
    if (!t) { flush(); continue; }
    const h = /^#{1,6}\s+(.*)$/.exec(t), li = /^([-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?(.*)$/.exec(t);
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
    const m = msgs[i]!, from = m.text.length - Math.max(chars * 2, 400); // from the start of a line, or its list or checkbox mark would be cut in two
    const bs = blocksOf(m.role === "user" || from <= 0 ? m.text : m.text.slice(m.text.lastIndexOf("\n", from) + 1), m.role === "user");
    for (let k = bs.length - 1; k >= 0 && left > 0; k--) {
      const b = bs[k]!;
      if (b.s.length > left) { // cut: on from a word, with no list mark
        const end = b.s.slice(b.s.length - left).replace(/^\S*\s+/, "");
        out.push({ k: b.k === "li" ? "p" : b.k, s: "… " + (b.k === "code" ? end : end.replace(/^[^\p{L}\p{N}]+(?=[\p{L}\p{N}])/u, "")) }); left = 0;
      }
      else { out.push(b); left -= b.s.length + 20; } // a block's own line costs room too
    }
  }
  return out.reverse();
}

/** What a step's card says of its chat in a few lines: the opening of its last answer, or while it writes, what it is on now; never code, a table or a row of figures. */
export function gistOf(msgs: { role: string; text: string; cut?: boolean }[], writing: string): string {
  const m = msgs.filter((x) => x.role === "assistant" && x.text.trim()).at(-1), words = (t: string, cut?: boolean) => {
    const all = blocksOf(t).slice(cut ? 1 : 0); // its start is missing: from the next whole one
    return all.filter((b) => b.k !== "code" && b.k !== "h" && !/^[[{]/.test(b.s) && (b.s.match(/\p{L}/gu)?.length ?? 0) > b.s.length / 2).map((b) => b.s);
  };
  return (writing && words(writing).at(-1)) || (m ? words(m.text, m.cut)[0] ?? "" : "");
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
  if (!items.some((it) => it.t === "chat" || it.t === "goal" || it.t === "widget" || it.t === "window" || it.t === "auto" || it.t === "notebook" || (it.t === "image" && it.from))) return items;
  // shortcut: a goal frame is always a private box in a picture, even when the chats are included; draw its cards once asked
  const shown = new Set(items.flatMap((it) => (it.t === "chat" && it.title !== undefined ? [it.chat] : []))); // an agent's picture shows when its chat does
  return items.map((it) => ((it.t === "chat" && it.title === undefined) || it.t === "goal" || it.t === "widget" || it.t === "window" || it.t === "auto" || it.t === "notebook" || (it.t === "image" && it.from && !shown.has(it.from)) ? { t: "chat", chat: "", x: it.x, y: it.y, w: it.w, h: it.h, ...(it.pg ? { pg: it.pg } : {}) } : it));
}

// ── Step 2: cards you use (the real chat inside a card) ──

/** Under this size on screen a card shows its still words, not the real chat (it is too small to read or type in). */
export const READ_MIN: [number, number] = [300, 220];
/** The size on screen a chat card is brought to when you go into it, as far as the board has room: its words and its message box both have a place. */
export const USE_MIN: [number, number] = [400, 290];
/** The box card `c` takes while you are in it: a low one (a goal's finished step is one line) grows down to where a chat fits. */
export const usedBox = <T extends { w: number; h: number }>(c: T): T => (c.h >= c.w * 0.7 ? c : { ...c, h: c.w * 0.725 });
/** How many cards keep their real chat ready at once (the last you used); the rest go back to still cards. */
export const LIVE_DEFAULT = 4;

/**
 * Where the view goes so card `c` can be used: as it is, if all of it is in sight, clear of the bars (`clear`), and already big
 * enough to read (`min`, on screen); else zoomed in until it is, and centred between the bars with room round it. `null`: no need to move.
 * Never smaller than its chat can be used at: where that is more than the room there is, its foot and its left edge, where the buttons are, are what shows.
 */
export function readingView(c: { x: number; y: number; w: number; h: number }, W: number, H: number, v: { x: number; y: number; z: number }, clear: Clear = { l: 0, t: 0, r: 0, b: 0 }, pad = 48, min = READ_MIN): { x: number; y: number; z: number } | null {
  if (W - clear.l - clear.r <= 84 || H - clear.t - clear.b <= 84) clear = { l: 0, t: 0, r: 0, b: 0 }; // nothing left between them
  const sx = v.x + c.x * v.z, sy = v.y + c.y * v.z, sw = c.w * v.z, sh = c.h * v.z;
  const big = sw >= min[0] && sh >= min[1], L = clear.l, T = clear.t, w = W - L - clear.r, h = H - T - clear.b, inSight = sx >= L && sy >= T && sx + sw <= L + w && sy + sh <= T + h;
  if (big && inSight) return null;
  const m = Math.min(pad, w / 16, h / 16), fit = Math.min((w - 2 * m) / c.w, (h - 2 * m) / c.h);
  const least = Math.max(min[0] / c.w, min[1] / c.h) * 1.001; // a hair over: a rounding under it and the chat would not show
  const z = Math.max(least, big ? Math.min(v.z, fit) : Math.min(fit, Math.max(1, v.z, min[0] / c.w, min[1] / c.h)));
  return { x: L + Math.max(0, (w - c.w * z) / 2) - c.x * z, y: T + Math.min(h - c.h * z, (h - c.h * z) / 2) - c.y * z, z };
}

/** Under this zoom a card's words are too small to read (an ordinary card, 440 wide, then shows only its name: levelOf). */
export const READ_ZOOM = 0.65;
/**
 * Where the view goes when `b` was just added, on a board W by H whose bars and panels cover `clear` of it. `null`: it stays.
 * Things land at their own size on the board, as a card's words are laid out for it, and it is the view that comes to them:
 * too far out to read, or too close to see all of it, to `most` (100%) or to where the whole of it fits.
 * Just out of sight, it slides over at the same zoom, unless the place was chosen (`chosen`).
 */
export function landingView(b: Box, W: number, H: number, v: View, { l, t: top, r, b: bottom }: Clear, chosen: boolean, most = 1): View | null {
  if (W - l - r <= 84 || H - top - bottom <= 84) l = top = r = bottom = 0; // nothing left between them
  const M = 12, room = H - top - bottom, across = W - l - r, slide = (at: number, size: number, lo: number, hi: number) => (at < lo || at + size > hi ? Math.max(lo + M, Math.min(at, hi - M - size)) : at);
  const sx = v.x + b.x * v.z, sy = v.y + b.y * v.z, sw = b.w * v.z, sh = b.h * v.z;
  if (v.z >= READ_ZOOM * most && sw <= across && sh <= room) {
    const x = slide(sx, sw, l, W - r), y = slide(sy, sh, top, H - bottom);
    return chosen || (x === sx && y === sy) ? null : { x: v.x + x - sx, y: v.y + y - sy, z: v.z };
  }
  const z = Math.max(0.01, Math.min(most, (across - 2 * M) / b.w, (room - 2 * M) / b.h));
  const at = (size: number, lo: number, span: number) => lo + Math.max(M, (span - size) / 2);
  return { x: at(b.w * z, l, across) - b.x * z, y: at(b.h * z, top, room) - b.y * z, z };
}

/**
 * What lies on top of a chat card (after it in the list, and over it): the board draws these again above the cards, so ink
 * on a card is seen. `items`: their indices; `cards`: the cards' indices. Nothing on a card: both empty, and nothing extra
 * is drawn.
 */
export function overCards(items: BoardItem[]): { items: number[]; cards: number[] } {
  const cards: number[] = [], out: number[] = [];
  items.forEach((it, i) => {
    if (it.t === "chat" || it.t === "widget" || it.t === "window" || it.t === "notebook") { cards.push(i); return; }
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
  items: { id: string; title: string; status: ItemStatus; chatId: string | null; attempts: number; spentUsd?: number | null; note?: string | null }[];
}
export interface GoalSlot extends Box { id: string; i: number; chat: string; title: string; status: ItemStatus; above: boolean; attempts: number; spent?: number | null; note: string; jx: number }
export interface GoalShape { head: Box; lead: Box | null; trunkY: number; x0: number; end: [number, number]; slots: GoalSlot[] }

/** The goal frame's band at its top (name, state, progress, spend), and the room round what is in it, in board units. */
export const GOAL_HEAD = 96;
const PAD = 28, STEM = 44, GAP = 28, END_R = 22;
/** What there is to finish: an item left out of the plan is not waited for (Rust `itemsTotal`). */
export const plannedCount = (items: { status: ItemStatus }[]) => items.filter((i) => i.status !== "skipped").length;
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
    return { id: it.id, i, chat: it.chatId ?? "", title: it.title, status: it.status, above, attempts: it.attempts, spent: it.spentUsd, note: it.note ?? "",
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
// What waits for your yes (a tool approval, an agent's question, changes staged for review, a goal's card waiting for you
// look) is a card beside what it belongs to: the chat's card, or the goal's frame. Laid out here; nothing of it is stored.

export type ReviewKind = "approval" | "question" | "changes" | "goal";
/** A review card's size on the board (board units): room for a short diff, the question's options, a goal card's rating. */
export const REVIEW_SIZE: Record<ReviewKind, [number, number]> = { approval: [440, 340], question: [400, 300], changes: [460, 360], goal: [400, 380] };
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
    case "goal": return "Waiting for you";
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
export const WIDGET_SIZE: Record<string, [number, number]> = { chats: [380, 460], needs: [380, 460], spend: [380, 218], goal: [380, 218], "goals-week": [380, 218] };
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
export function spendToday(days: UsageDay[], today: string): { total: number; requests: number; priced: boolean; part: boolean; zones: { name: string; cost: number }[] } {
  const rows = days.filter((d) => d.day === today);
  const by = new Map<string, number>();
  let total = 0, requests = 0, priced = false, part = false;
  for (const d of rows) {
    requests += d.requests;
    if (d.cost == null) { part ||= d.requests > 0; continue; }
    priced = true; total += d.cost;
    const k = d.zoneName || "Other";
    by.set(k, (by.get(k) ?? 0) + d.cost);
  }
  const zones = [...by].map(([name, cost]) => ({ name, cost })).filter((z) => z.cost > 0).sort((a, b) => b.cost - a.cost).slice(0, 3);
  // Free, and more that isn't known: not known.
  return { total, requests, priced: priced && (total > 0 || !part), part, zones };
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

/** Which of the widgets there were (`was`, by index) each one of `items` is: the same one, else the same but for one change (moved,
 * another size, another filter). By their order alone, words typed in one list went into another's filter once a widget was taken off or came in front. */
export function sameWidgets(was: BoardWidget[], items: BoardItem[]): [number, BoardWidget][] {
  const now = new Set(items.filter((it): it is BoardWidget => it.t === "widget")), left = new Set(was.keys()), out: [number, BoardWidget][] = [];
  const at = (w: BoardWidget) => [w.x, w.y, w.w, w.h].join(), what = (w: BoardWidget) => JSON.stringify(Object.entries(w.filter ?? {}).sort());
  for (const same of [(a, b) => a === b, (a, b) => at(a) === at(b) && what(a) === what(b), (a, b) => at(a) === at(b), (a, b) => what(a) === what(b)] as ((a: BoardWidget, b: BoardWidget) => boolean)[]) {
    if (!now.size || !left.size) break;
    for (const it of now) for (const i of left) if (was[i]!.kind === it.kind && same(was[i]!, it)) { out.push([i, it]); left.delete(i); now.delete(it); break; }
  }
  return out;
}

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

/** Elements of windows' pictures kept for going back to a board: about 25 windows of a usual size, near 20 MB. */
const KEEP_PARTS = 12_000;
/** The windows' pictures to let go of: those `gone` (their chat locked or deleted), and past KEEP_PARTS the ones taken longest ago. One an open board shows (`shown`) stays. */
export function winPicturesToDrop(pictures: ReadonlyMap<string, { at: number; parts: number }>, shown: ReadonlySet<string>, gone: (key: string) => boolean): string[] {
  let parts = 0;
  return [...pictures].sort((a, b) => b[1].at - a[1].at).filter(([key, p]) => gone(key) || (!shown.has(key) && (parts += p.parts) > KEEP_PARTS)).map(([key]) => key);
}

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
