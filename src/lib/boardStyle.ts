import { moveItem, scaleItem, unionBox, type Box } from "./board.ts";
import type { BoardItem } from "./types.ts";

// What the right-click menu does to a selection (the original's press menu, plus colour and size): pure functions over the item list.

/** Pen widths: thin, medium, thick (what the original's 1.5, 3 and 5.5 draw with a mouse). */
export const SIZES = [1.2, 2.2, 4.2];
/** The highlighter's widths, by pen size. */
export const HIGHLIGHT = [10, 22, 40];
const W_MIN = 0.4, W_MAX = 120, TEXT_MIN = 6, TEXT_MAX = 400;
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** The items in `ix` mapped by `f`; the rest as they are. */
const some = (items: BoardItem[], ix: number[], f: (it: BoardItem) => BoardItem) => { const s = new Set(ix); return items.map((it, i) => (s.has(i) ? f(it) : it)); };

/** Whether an item has an ink colour (`c`) the menu can change. */
export const hasInk = (it: BoardItem) => it.t !== "image" && it.t !== "frame" && it.t !== "note";
/** Whether an item has a width the menu can change: lines, strokes, dimensions, protractors. */
export const hasWidth = (it: BoardItem) => it.t === "stroke" || it.t === "shape" || it.t === "dim" || it.t === "angle";
/** Whether an item has letters whose size the menu can change. */
export const hasText = (it: BoardItem) => it.t === "text" || it.t === "math";

/** The items in `ix` drawn in colour `c` (a note's paper changes instead, when `paper`). */
export function recolour(items: BoardItem[], ix: number[], c: string, paper = false): BoardItem[] {
  return some(items, ix, (it) => (paper ? (it.t === "note" ? { ...it, bg: c } : it) : hasInk(it) ? ({ ...it, c } as BoardItem) : it));
}

/** The first item's colour among `ix`, or undefined when they differ or have none. */
export function sharedInk(items: BoardItem[], ix: number[], paper = false): string | undefined {
  const cs = new Set(ix.map((i) => items[i]).flatMap((it) => (paper ? (it?.t === "note" ? [it.bg] : []) : it && hasInk(it) ? [(it as { c: string }).c] : [])));
  return cs.size === 1 ? [...cs][0] : undefined;
}

/** Widths and letter sizes of `ix` times `k`. */
export function thicken(items: BoardItem[], ix: number[], k: number): BoardItem[] {
  return some(items, ix, (it) => {
    if (hasWidth(it)) return { ...it, w: clamp((it as { w: number }).w * k, W_MIN, W_MAX) } as BoardItem;
    if (hasText(it)) return { ...it, size: clamp((it as { size: number }).size * k, TEXT_MIN, TEXT_MAX) } as BoardItem;
    return it;
  });
}

/** Strokes and lines of `ix` set to the pen size `i` (0 thin, 1 medium, 2 thick); a highlighter stroke to its own widths; text to 14, 18 or 28. */
export function sizeTo(items: BoardItem[], ix: number[], i: number): BoardItem[] {
  return some(items, ix, (it) => {
    if (it.t === "stroke") return { ...it, w: it.e ? HIGHLIGHT[i] : SIZES[i] };
    if (it.t === "shape" || it.t === "dim" || it.t === "angle") return { ...it, w: SIZES[i] + 0.8 };
    if (hasText(it)) return { ...it, size: [14, 18, 28][i] } as BoardItem;
    return it;
  });
}

/** The items in `ix` scaled by `k` about the middle of their box. */
export function scaleBy(items: BoardItem[], ix: number[], k: number): BoardItem[] {
  const b = unionBox(ix.map((i) => items[i]).filter(Boolean));
  if (!b) return items;
  const [ox, oy] = [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2];
  return some(items, ix, (it) => scaleItem(it, k, k, ox, oy));
}

/** The items in `ix` locked in place, or let go. */
export function lockItems(items: BoardItem[], ix: number[], on: boolean): BoardItem[] {
  return some(items, ix, (it) => { if (on) return { ...it, lk: true }; const { lk: _l, ...rest } = it; return rest as BoardItem; });
}

export type Align = "left" | "hcentre" | "right" | "top" | "vcentre" | "bottom" | "hspace" | "vspace";

/** What moves as one: each group, and each loose item. */
export function unitsOf(items: BoardItem[], ix: number[]): { ix: number[]; box: Box }[] {
  const by = new Map<string, number[]>(), out: number[][] = [];
  for (const i of ix) { const g = items[i]?.g; if (g) { const l = by.get(g); if (l) l.push(i); else { const n = [i]; by.set(g, n); out.push(n); } } else out.push([i]); }
  return out.map((u) => ({ ix: u, box: unionBox(u.map((i) => items[i]))! }));
}

/** The items in `ix` lined up on an edge or middle of their units' common box, or spread with equal gaps (three or more units). */
export function alignItems(items: BoardItem[], ix: number[], how: Align): BoardItem[] {
  const us = unitsOf(items, ix);
  if (us.length < 2 || ((how === "hspace" || how === "vspace") && us.length < 3)) return items;
  const X0 = Math.min(...us.map((u) => u.box[0])), X1 = Math.max(...us.map((u) => u.box[2])), Y0 = Math.min(...us.map((u) => u.box[1])), Y1 = Math.max(...us.map((u) => u.box[3]));
  const moves = new Map<number, [number, number]>();
  const put = (u: { ix: number[] }, dx: number, dy: number) => { if (dx || dy) for (const i of u.ix) moves.set(i, [dx, dy]); };
  if (how === "hspace" || how === "vspace") {
    const a = how === "hspace" ? 0 : 1, s = [...us].sort((p, q) => p.box[a] - q.box[a]);
    const total = s.reduce((n, u) => n + (u.box[a + 2] - u.box[a]), 0), gap = ((a ? Y1 - Y0 : X1 - X0) - total) / (s.length - 1);
    let at = a ? Y0 : X0;
    for (const u of s) { const d = at - u.box[a]; put(u, a ? 0 : d, a ? d : 0); at += u.box[a + 2] - u.box[a] + gap; }
  } else for (const u of us) {
    const [x0, y0, x1, y1] = u.box;
    if (how === "left") put(u, X0 - x0, 0);
    else if (how === "right") put(u, X1 - x1, 0);
    else if (how === "hcentre") put(u, (X0 + X1) / 2 - (x0 + x1) / 2, 0);
    else if (how === "top") put(u, 0, Y0 - y0);
    else if (how === "bottom") put(u, 0, Y1 - y1);
    else put(u, 0, (Y0 + Y1) / 2 - (y0 + y1) / 2);
  }
  return items.map((it, i) => { const m = moves.get(i); return m ? moveItem(it, m[0], m[1]) : it; });
}

/** A look to copy from one item to others: colour, width, font size, a note's paper. */
export interface Look { c?: string; w?: number; size?: number; bg?: string }
export const lookOf = (it: BoardItem): Look => ({
  ...(hasInk(it) ? { c: (it as { c: string }).c } : {}), ...(hasWidth(it) ? { w: (it as { w: number }).w } : {}),
  ...(hasText(it) ? { size: (it as { size: number }).size } : {}), ...(it.t === "note" ? { bg: it.bg } : {}),
});
/** The items in `ix` given the parts of `look` that mean something to them. */
export function paintLook(items: BoardItem[], ix: number[], look: Look): BoardItem[] {
  return some(items, ix, (it) => {
    const n = { ...it } as Record<string, unknown>;
    if (look.c !== undefined && hasInk(it)) n.c = look.c;
    if (look.w !== undefined && hasWidth(it)) n.w = look.w;
    if (look.size !== undefined && hasText(it)) n.size = look.size;
    if (look.bg !== undefined && it.t === "note") n.bg = look.bg;
    return n as unknown as BoardItem;
  });
}
