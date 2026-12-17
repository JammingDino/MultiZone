import { lineBy, bounds, isBoxShape, moveItem, scaleItem, strokeTo, unionBox, withPts, type Box } from "./board.ts";
import type { BoardItem } from "./types.ts";

// What the right-click menu does to a selection (the original's press menu, plus colour and size): pure functions over the item list.

/** Pen widths, thinnest to thickest: what the original's 1.5, 3, 5.5, 9 and 16 draw with a mouse. */
export const SIZES = [1.2, 2.2, 4.2, 6.9, 12.3];
/** The highlighter's widths, by pen size. */
export const HIGHLIGHT = [10, 22, 40, 56, 72];
/** A highlighter's opacity when it has none of its own, the original's. */
export const MARKER_O = 0.4;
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

/** Strokes and lines of `ix` set to the pen size `i` (0 thinnest to 4 thickest); a highlighter stroke to its own widths; text to 14, 18, 28, 46 or 64. */
export function sizeTo(items: BoardItem[], ix: number[], i: number): BoardItem[] {
  return some(items, ix, (it) => {
    if (it.t === "stroke") return { ...it, w: it.e ? HIGHLIGHT[i] : SIZES[i] };
    if (it.t === "shape" || it.t === "dim" || it.t === "angle") return { ...it, w: SIZES[i] + 0.8 };
    if (hasText(it)) return { ...it, size: [14, 18, 28, 46, 64][i] } as BoardItem;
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
export interface Look { c?: string; w?: number; size?: number; bg?: string; f?: string; dash?: number; o?: number; rr?: number; hatch?: boolean | "back" | "cross"; hz?: number }
/** The parts of a shape's or stroke's look beyond colour and weight: fill, line style, opacity, corners, hatching, head size. */
const EXTRA = ["f", "dash", "o", "rr", "hatch", "hz"] as const;
const extraOf = (it: BoardItem): Look => {
  const out: Look = {};
  if (it.t !== "shape" && it.t !== "stroke") return out;
  const r = it as unknown as Record<string, unknown>;
  for (const k of EXTRA) if (r[k] !== undefined) (out as Record<string, unknown>)[k] = r[k];
  return out;
};
export const lookOf = (it: BoardItem): Look => ({
  ...(hasInk(it) ? { c: (it as { c: string }).c } : {}), ...(hasWidth(it) ? { w: (it as { w: number }).w } : {}),
  ...(hasText(it) ? { size: (it as { size: number }).size } : {}), ...(it.t === "note" ? { bg: it.bg } : {}), ...extraOf(it),
});
/** The items in `ix` given the parts of `look` that mean something to them. */
export function paintLook(items: BoardItem[], ix: number[], look: Look): BoardItem[] {
  return some(items, ix, (it) => {
    const n = { ...it } as Record<string, unknown>;
    if (look.c !== undefined && hasInk(it)) n.c = look.c;
    if (look.w !== undefined && hasWidth(it)) n.w = look.w;
    if (look.size !== undefined && hasText(it)) n.size = look.size;
    if (look.bg !== undefined && it.t === "note") n.bg = look.bg;
    if (it.t === "shape" || it.t === "stroke") for (const k of EXTRA) delete n[k];
    return restyleOne(n as unknown as BoardItem, extraOf({ t: "shape", ...look } as BoardItem));
  });
}
/** Set a fill, line style, opacity, corner radius, hatching or head size where it means something: fill and hatching on closed shapes, corners on boxes, head size on lines, line style on shapes, opacity on shapes and strokes. A fill of "", a style of 0, hatching false or a head size of 1 takes it off; opacity 1 is none. */
function restyleOne(it: BoardItem, p: Look): BoardItem {
  if (it.t !== "shape" && it.t !== "stroke") return it;
  const n = { ...it } as Record<string, unknown>, closed = it.t === "shape" && it.k !== "line" && it.k !== "arrow";
  const put = (k: string, v: unknown, ok: boolean, none: unknown) => { if (v === undefined || !ok) return; if (v === none) delete n[k]; else n[k] = v; };
  put("f", p.f, closed, "");
  put("dash", p.dash, it.t === "shape", 0);
  put("o", p.o === undefined ? undefined : clamp(p.o, 0.1, 1), true, it.t === "stroke" && it.e ? MARKER_O : 1);
  put("rr", p.rr, it.t === "shape" && it.k === "rect", 0);
  put("hatch", p.hatch, closed, false);
  put("hz", p.hz, it.t === "shape" && !closed, 1);
  return n as unknown as BoardItem;
}
export const restyle = (items: BoardItem[], ix: number[], p: Look): BoardItem[] => some(items, ix, (it) => restyleOne(it, p));

/** The items in `ix` turned a quarter turn clockwise about the middle of their box. Symbols turn with it; words, pictures and graphs keep upright and move round; notes and frames swap width and height. */
export function turnItems(items: BoardItem[], ix: number[]): BoardItem[] {
  const b = unionBox(ix.map((i) => items[i]).filter(Boolean));
  if (!b) return items;
  const [cx, cy] = [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2], X = (x: number, y: number) => cx - (y - cy), Y = (x: number) => cy + (x - cx);
  return some(items, ix, (it) => {
    switch (it.t) {
      case "stroke": return lineBy(it, it.w, (p) => strokeTo(p, X, Y));
      case "shape": case "dim": case "ruler": return withPts({ ...it, x1: X(it.x1, it.y1), y1: Y(it.x1), x2: X(it.x2, it.y2), y2: Y(it.x2) }, (x, y) => [X(x, y), Y(x)]);
      case "angle": return { ...it, x: X(it.x, it.y), y: Y(it.x), x1: X(it.x1, it.y1), y1: Y(it.x1), x2: X(it.x2, it.y2), y2: Y(it.x2) };
      case "symbol": return rotateAbout(it, cx, cy, Math.PI / 2); // a part stands on end, as the original's
      default: {
        const [x0, y0, x1, y1] = it.t === "frame" ? [it.x, it.y, it.x + it.w, it.y + it.h] : bounds(it), [mx, my] = [(x0 + x1) / 2, (y0 + y1) / 2], [nx, ny] = [X(mx, my), Y(mx)];
        const turn = it.t === "note" || it.t === "frame", w = turn ? y1 - y0 : x1 - x0, h = turn ? x1 - x0 : y1 - y0;
        return { ...it, x: nx - w / 2, y: ny - h / 2, ...(turn ? { w, h } : {}) } as BoardItem;
      }
    }
  });
}

/** Copies of the items in `ix`, `n` more, each stepped by (dx, dy), or turned `deg` more about the middle when `deg` is given (a ring). New items go on the end. */
export function repeatItems(items: BoardItem[], ix: number[], n: number, step: { dx: number; dy: number } | { ringOf: number }, clone: (src: BoardItem[], all: BoardItem[]) => BoardItem[]): BoardItem[] {
  const src = ix.map((i) => items[i]).filter(Boolean), out = [...items];
  if ("ringOf" in step) {
    const b = unionBox(src)!, [cx, cy] = [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2], r = Math.max(b[2] - b[0], b[3] - b[1]);
    for (let k = 1; k < step.ringOf; k++) { // about a point one box-size above the middle, so a ring of the item
      const a = (2 * Math.PI * k) / step.ringOf, [ox, oy] = [cx, cy - r];
      out.push(...clone(src, out).map((it) => rotateAbout(it, ox, oy, a)));
    }
  } else for (let k = 1; k <= n; k++) out.push(...clone(src, out).map((it) => moveItem(it, step.dx * k, step.dy * k)));
  return out;
}

/** An item turned by `a` radians about (ox, oy): its points turn, a box shape turns with them (`rot`); words, notes, pictures and the like go round and stay upright. */
export function rotateAbout(it: BoardItem, ox: number, oy: number, a: number): BoardItem {
  const c = Math.cos(a), s = Math.sin(a), X = (x: number, y: number) => ox + (x - ox) * c - (y - oy) * s, Y = (x: number, y: number) => oy + (x - ox) * s + (y - oy) * c;
  if (it.t === "symbol") { // a part turns with the turn, as a box shape does
    const [mx, my] = [it.x + it.w / 2, it.y + it.h / 2], rot = ((it.rot ?? 0) + a) % (2 * Math.PI), { rot: _r, ...rest } = it, n = { ...rest, x: it.x + X(mx, my) - mx, y: it.y + Y(mx, my) - my };
    return Math.abs(rot) < 1e-9 ? n : { ...n, rot };
  }
  if (it.t === "shape" && isBoxShape(it)) {
    const [mx, my] = [(it.x1 + it.x2) / 2, (it.y1 + it.y2) / 2], [dx, dy] = [X(mx, my) - mx, Y(mx, my) - my], rot = ((it.rot ?? 0) + a) % (2 * Math.PI);
    const { rot: _r, ...rest } = it, n = { ...rest, x1: it.x1 + dx, y1: it.y1 + dy, x2: it.x2 + dx, y2: it.y2 + dy };
    return Math.abs(rot) < 1e-9 ? n : { ...n, rot };
  }
  switch (it.t) {
    case "stroke": return lineBy(it, it.w, (p) => strokeTo(p, X, Y));
    case "shape": case "dim": case "ruler": return withPts({ ...it, x1: X(it.x1, it.y1), y1: Y(it.x1, it.y1), x2: X(it.x2, it.y2), y2: Y(it.x2, it.y2) }, (x, y) => [X(x, y), Y(x, y)]);
    case "angle": return { ...it, x: X(it.x, it.y), y: Y(it.x, it.y), x1: X(it.x1, it.y1), y1: Y(it.x1, it.y1), x2: X(it.x2, it.y2), y2: Y(it.x2, it.y2) };
    default: { const [x0, y0, x1, y1] = bounds(it), [mx, my] = [(x0 + x1) / 2, (y0 + y1) / 2]; return moveItem(it, X(mx, my) - mx, Y(mx, my) - my); }
  }
}

/** The picture in `ix` trimmed `f` (of what is shown) off one side: 0 left, 1 top, 2 right, 3 bottom, as it looks (a mirrored picture is cut on the other side of its source). The box shrinks with it, so what is left stays where it was. */
export function cropImages(items: BoardItem[], ix: number[], side: 0 | 1 | 2 | 3, f: number): BoardItem[] {
  return some(items, ix, (it) => {
    if (it.t !== "image") return it;
    const [l, t, r, b] = it.cr ?? [0, 0, 1, 1], vw = r - l, vh = b - t, n = { ...it };
    const s = (it.fx && side % 2 === 0 ? 2 - side : it.fy && side % 2 === 1 ? 4 - side : side) as 0 | 1 | 2 | 3; // the side of the source
    const g = Math.min(0.95, Math.max(f, -(s === 0 ? l / vw : s === 1 ? t / vh : s === 2 ? (1 - r) / vw : (1 - b) / vh))); // trimmed off may be given back, never past the whole picture
    n.cr = [s === 0 ? l + g * vw : l, s === 1 ? t + g * vh : t, s === 2 ? r - g * vw : r, s === 3 ? b - g * vh : b];
    if (side === 0) n.x = it.x + g * it.w;
    if (side === 1) n.y = it.y + g * it.h;
    if (side % 2 === 0) n.w = it.w * (1 - g); else n.h = it.h * (1 - g);
    return n;
  });
}
/** The pictures in `ix` shown whole again. */
export function uncrop(items: BoardItem[], ix: number[]): BoardItem[] {
  return some(items, ix, (it) => {
    if (it.t !== "image" || !it.cr) return it;
    const [l, t, r, b] = it.cr, fw = it.w / (r - l), fh = it.h / (b - t), { cr: _c, ...rest } = it;
    return { ...rest, x: it.x - (it.fx ? 1 - r : l) * fw, y: it.y - (it.fy ? 1 - b : t) * fh, w: fw, h: fh } as BoardItem;
  });
}
