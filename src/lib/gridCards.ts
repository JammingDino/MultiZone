import type { BoardItem } from "./types";

// Chats as live cards on a board (The Grid, step 1: docs/designs/grid-on-boards.md, docs/designs/r29-grid.md): what a
// card shows and how it looks. No DOM here, so it is tested on its own; components/Board/chatCards.ts puts it on screen.

/** How a card's chat is doing. "private": a box a guest gets; "gone": the chat was deleted; "locked": behind its lock. */
export type CardState = "needs" | "working" | "done" | "idle" | "gone" | "locked" | "private";

export const CARD_RADIUS = 12;
/** What a card shows by its width on screen (never by the zoom number): name and state; then what it is doing and its
 * last words; then the end of the conversation laid out. */
export const levelOf = (screenW: number): 0 | 1 | 2 => (screenW < 120 ? 0 : screenW <= 225 ? 1 : 2);
/** However far out, a card that needs you stays this tall on screen, and this wide. */
export const NEEDS_MIN: [number, number] = [96, 28];

export interface Tone { fill: string; edge: string; edgeW: number; text: string; word: string }
/** The card's colours: plain solid ones (no blur, no glow), so a layer of thirty costs what one does. Idle cards sink into
 * the board, finished ones are lighter until you use them, working ones are teal, one that needs you amber. */
export function cardTone(state: string, lightPaper: boolean): Tone {
  const k = state.toLowerCase(), s: CardState = k.startsWith("needs") ? "needs" : k.startsWith("working") || k.startsWith("writing") || k.startsWith("thinking") || k.startsWith("using") ? "working" : k.startsWith("done") || k.startsWith("new") ? "done" : (k as CardState);
  if (lightPaper) {
    switch (s) {
      case "needs": return { fill: "#fff6e5", edge: "#c27c0e", edgeW: 2, text: "#1f2328", word: "#8a5100" };
      case "working": return { fill: "#ecf9f6", edge: "#0f9488", edgeW: 2, text: "#1f2328", word: "#0b6b62" };
      case "done": return { fill: "#ffffff", edge: "#aab1bc", edgeW: 1.5, text: "#1f2328", word: "#3d4450" };
      case "idle": return { fill: "#f3f4f6", edge: "#d6dae0", edgeW: 1, text: "#3d4450", word: "#5b6270" };
      default: return { fill: "#f3f4f6", edge: "#c9ced6", edgeW: 1, text: "#5b6270", word: "#5b6270" };
    }
  }
  switch (s) {
    case "needs": return { fill: "#2a2114", edge: "#e0a33a", edgeW: 2, text: "#f3ecdf", word: "#f0b45a" };
    case "working": return { fill: "#13262a", edge: "#2bb3a3", edgeW: 2, text: "#e7eaee", word: "#62d6c6" };
    case "done": return { fill: "#232830", edge: "#5a6474", edgeW: 1.5, text: "#eef0f3", word: "#c3c9d2" };
    case "idle": return { fill: "#1a1d23", edge: "#2c313a", edgeW: 1, text: "#aab1bc", word: "#8b93a0" };
    default: return { fill: "#1a1d23", edge: "#353b45", edgeW: 1, text: "#8b93a0", word: "#8b93a0" };
  }
}

/** What a card knows of its chat, from the store: enough to say its state in a word. */
export interface CardFacts {
  exists: boolean;
  locked: boolean;
  streaming: { phase?: string; runningTool?: string | null; pendingTools?: { name: string }[]; content?: string } | null;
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
    return { state: "working", word: tool ? `Using ${toolWord(tool)}` : st.content ? "Writing" : "Thinking" };
  }
  return f.unseen ? { state: "done", word: "Done · new" } : { state: "idle", word: "Idle" };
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
      if (b.s.length > left) { out.push({ ...b, s: "…" + b.s.slice(b.s.length - left) }); left = 0; }
      else { out.push(b); left -= b.s.length + 20; } // a block's own line costs room too
    }
  }
  return out.reverse();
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
  if (!items.some((it) => it.t === "chat")) return items;
  return items.map((it) => (it.t === "chat" && it.title === undefined ? { t: "chat", chat: "", x: it.x, y: it.y, w: it.w, h: it.h, ...(it.pg ? { pg: it.pg } : {}) } : it));
}
