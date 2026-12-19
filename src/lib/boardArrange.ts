import { bounds, connectorPath, edgePoint, ensureId, relink, strokeTo, turnOf, unionBox, withPts, type Box } from "./board.ts";
import { pinsOf } from "./symbols.ts";
import type { BoardItem, BoardShape } from "./types.ts";

// Arranging a selection (ported from the original's guides, flip, front/back and group): pure functions over the item list.

/** Board units between grid points when snapping to a grid or dots paper: the paper's own step. */
export { PAPER_STEP as GRID_STEP } from "./ink.ts";

export type Axis = "x" | "y";
export interface Guide { axis: Axis; v: number; lo: number; hi: number }

const MAX_TARGETS = 600;
const lo = (a: Axis) => (a === "x" ? 0 : 1);
const marks = (b: Box, a: Axis): number[] => [b[lo(a)], (b[lo(a)] + b[lo(a) + 2]) / 2, b[lo(a) + 2]];
const shift = (b: Box, dx: number, dy: number): Box => [b[0] + dx, b[1] + dy, b[2] + dx, b[3] + dy];

/** The boxes a drag can line up with: what is near `room`, not moving; a group as one piece. Loose ink is left out (thousands of strokes, none an edge worth having). */
export function guideTargets(items: BoardItem[], moving: Set<number>, room: Box): Box[] {
  const groups = new Map<string, Box>(), out: Box[] = [];
  for (let i = 0; i < items.length && out.length < MAX_TARGETS; i++) {
    const it = items[i];
    if (moving.has(i) || (it.t === "stroke" && !it.g) || it.t === "frame") continue;
    const b = bounds(it);
    if (!b.every(Number.isFinite) || b[2] < room[0] || b[0] > room[2] || b[3] < room[1] || b[1] > room[3]) continue;
    if (it.g) { const u = groups.get(it.g); if (u) { u[0] = Math.min(u[0], b[0]); u[1] = Math.min(u[1], b[1]); u[2] = Math.max(u[2], b[2]); u[3] = Math.max(u[3], b[3]); continue; } const c: Box = [...b]; groups.set(it.g, c); out.push(c); }
    else out.push(b);
  }
  return out;
}

/** How far along `a` the box must move to put an edge or the middle on one of the targets', within `tol`, or null. */
function nearest(M: Box, boxes: Box[], a: Axis, tol: number): number | null {
  let best: number | null = null;
  const mine = marks(M, a);
  for (const T of boxes) for (const t of marks(T, a)) for (const m of mine) { const d = t - m; if (Math.abs(d) <= tol && (best === null || Math.abs(d) < Math.abs(best))) best = d; }
  return best;
}

/** The lines the box M shares with the targets as it stands (within `eps`), each spanning M and what it lines up with. */
export function guidesOf(M: Box, boxes: Box[], eps: number): Guide[] {
  const out = new Map<string, Guide>();
  for (const a of ["x", "y"] as Axis[]) {
    const o = a === "x" ? 1 : 0;
    for (const T of boxes) for (const m of marks(M, a)) for (const t of marks(T, a)) {
      if (Math.abs(t - m) > eps) continue;
      const k = `${a}${Math.round(m / eps)}`, g = out.get(k) ?? { axis: a, v: m, lo: M[o], hi: M[o + 2] };
      g.lo = Math.min(g.lo, T[o]); g.hi = Math.max(g.hi, T[o + 2]);
      out.set(k, g);
    }
  }
  return [...out.values()];
}

/** An equal gap shown while dragging: a run along `axis` from a to b, at `at` on the other axis. */
export interface GapMark { axis: Axis; a: number; b: number; at: number }

/**
 * Equal gaps (the original's size-labelled guides): the box M put so the space between it and its neighbour on each side
 * is the same, or the same as the space between that neighbour and the next one. Returns how far to move along `axis`
 * (null when nothing is within `tol`) and the gaps to mark.
 */
export function equalGaps(M: Box, boxes: Box[], axis: Axis, tol: number): { d: number; marks: GapMark[] } | null {
  const [a0, a1, c0, c1] = axis === "x" ? [0, 2, 1, 3] : [1, 3, 0, 2];
  const alongs = boxes.filter((T) => T[c0] < M[c1] && T[c1] > M[c0]); // those that M could be level with
  const before = alongs.filter((T) => T[a1] <= M[a0]).sort((p, q) => q[a1] - p[a1]), after = alongs.filter((T) => T[a0] >= M[a1]).sort((p, q) => p[a0] - q[a0]);
  const L = before[0], R = after[0], mid = (M[c0] + M[c1]) / 2;
  const mark = (x0: number, x1: number): GapMark => ({ axis, a: x0, b: x1, at: mid });
  const tries: { d: number; marks: GapMark[] }[] = [];
  if (L && R) { const gl = M[a0] - L[a1], gr = R[a0] - M[a1], d = (gr - gl) / 2; tries.push({ d, marks: [mark(L[a1], M[a0] + d), mark(M[a1] + d, R[a0])] }); }
  if (L && before[1]) { const g = L[a0] - before[1][a1], d = L[a1] + g - M[a0]; tries.push({ d, marks: [mark(before[1][a1], L[a0]), mark(L[a1], L[a1] + g)] }); }
  if (R && after[1]) { const g = after[1][a0] - R[a1], d = R[a0] - g - M[a1]; tries.push({ d, marks: [mark(R[a1], after[1][a0]), mark(R[a0] - g, R[a0])] }); }
  const ok = tries.filter((t) => Math.abs(t.d) <= tol && t.marks.every((m) => m.b - m.a > 0.5)).sort((p, q) => Math.abs(p.d) - Math.abs(q.d))[0];
  return ok ?? null;
}

/** The box B dragged by (dx, dy), drawn onto the nearest edges and middles of `boxes` within `tol`: the offset to use and the lines to show. */
export function snapMove(B: Box, boxes: Box[], dx: number, dy: number, tol: number): { dx: number; dy: number; guides: Guide[]; gaps: GapMark[] } {
  const nx = nearest(shift(B, dx, dy), boxes, "x", tol);
  if (nx !== null) dx += nx;
  const ny = nearest(shift(B, dx, dy), boxes, "y", tol);
  if (ny !== null) dy += ny;
  const gaps: GapMark[] = []; // an edge line wins over an equal gap on the same axis
  if (nx === null) { const g = equalGaps(shift(B, dx, dy), boxes, "x", tol); if (g) { dx += g.d; gaps.push(...g.marks); } }
  if (ny === null) { const g = equalGaps(shift(B, dx, dy), boxes, "y", tol); if (g) { dy += g.d; gaps.push(...g.marks); } }
  return { dx, dy, guides: guidesOf(shift(B, dx, dy), boxes, Math.max(1e-6, tol * 0.04)), gaps };
}

/** The box B dragged by (dx, dy) with its top-left corner on the nearest grid point. */
export const snapGrid = (B: Box, dx: number, dy: number, step: number) => ({
  dx: Math.round((B[0] + dx) / step) * step - B[0],
  dy: Math.round((B[1] + dy) / step) * step - B[1],
});

/** The items mirrored in the middle of `box`: `x` swaps left and right, `y` top and bottom. Words, boxes and symbols are carried across, not mirrored; a picture is mirrored. */
export function flipItems(items: BoardItem[], axis: Axis, box: Box): BoardItem[] {
  const c = axis === "x" ? box[0] + box[2] : box[1] + box[3], X = (v: number) => (axis === "x" ? c - v : v), Y = (v: number) => (axis === "y" ? c - v : v);
  return items.map((it) => {
    switch (it.t) {
      case "stroke": return { ...it, p: strokeTo(it.p, X, (_, y) => Y(y)) };
      case "shape": return withPts({ ...it, x1: X(it.x1), y1: Y(it.y1), x2: X(it.x2), y2: Y(it.y2), ...(it.rot ? { rot: -it.rot } : {}) }, (x, y) => [X(x), Y(y)]);
      case "dim": return { ...it, x1: X(it.x1), y1: Y(it.y1), x2: X(it.x2), y2: Y(it.y2), off: -it.off };
      case "ruler": return { ...it, x1: X(it.x2), y1: Y(it.y2), x2: X(it.x1), y2: Y(it.y1) }; // the strip stays on the left of its direction, so the ends swap
      case "angle": return { ...it, x: X(it.x), y: Y(it.y), x1: X(it.x1), y1: Y(it.y1), x2: X(it.x2), y2: Y(it.y2) };
      case "text": case "math": { const b = bounds(it); return axis === "x" ? { ...it, x: c - b[2] } : { ...it, y: c - b[3] }; }
      case "image": { const k = axis === "x" ? "fx" : "fy"; return { ...it, ...(axis === "x" ? { x: c - it.x - it.w } : { y: c - it.y - it.h }), [k]: it[k] ? undefined : true }; }
      default: return { ...it, ...(axis === "x" ? { x: c - it.x - it.w } : { y: c - it.y - it.h }), ...(it.t === "symbol" && it.rot ? { rot: -it.rot } : {}) };
    }
  });
}

/** `items` with the chosen indices moved to the front (end of the list) or the back, keeping their order; and where they are now. */
export function reorder(items: BoardItem[], chosen: number[], to: "front" | "back"): { items: BoardItem[]; sel: number[] } {
  const set = new Set(chosen), picked = items.filter((_, i) => set.has(i)), rest = items.filter((_, i) => !set.has(i));
  const out = to === "front" ? [...rest, ...picked] : [...picked, ...rest];
  const first = to === "front" ? rest.length : 0;
  return { items: out, sel: picked.map((_, i) => first + i) };
}

/** The chosen indices and everything grouped with them. */
export function withGroups(items: BoardItem[], chosen: number[]): number[] {
  const gs = new Set(chosen.flatMap((i) => (items[i]?.g ? [items[i].g!] : [])));
  if (!gs.size) return chosen;
  const out = new Set(chosen);
  items.forEach((it, i) => { if (it.g && gs.has(it.g)) out.add(i); });
  return [...out].sort((a, b) => a - b);
}

/** Whether the chosen items are exactly one group (then the menu says Ungroup); a group with something else, or two groups, is grouped afresh as one. */
export const isOneGroup = (items: BoardItem[], chosen: number[]) => chosen.length > 0 && !!items[chosen[0]]?.g && chosen.every((i) => items[i]?.g === items[chosen[0]].g);

/** The chosen items grouped (a mix of free items and groups becomes one group), or, if they are one group already, let go of it. */
export function toggleGroup(items: BoardItem[], chosen: number[], id: string): BoardItem[] {
  const set = new Set(chosen), on = isOneGroup(items, chosen);
  return items.map((it, i) => {
    if (!set.has(i)) return it;
    if (on) { const { g: _gone, ...rest } = it; return rest as BoardItem; }
    return { ...it, g: id };
  });
}

/** A frame (a named rectangle) around the items, with room to spare. */
export const frameAround = (items: BoardItem[], pad = 24) => { const b = unionBox(items); return b && ({ t: "frame", x: b[0] - pad, y: b[1] - pad, w: b[2] - b[0] + 2 * pad, h: b[3] - b[1] + 2 * pad } as const); };

/** The frames of a page in reading order: down the board, left to right along a row. */
export function framesOf(items: BoardItem[]): Extract<BoardItem, { t: "frame" }>[] {
  const f = items.filter((i): i is Extract<BoardItem, { t: "frame" }> => i.t === "frame");
  return f.sort((a, b) => (Math.abs(a.y - b.y) < Math.min(a.h, b.h) / 2 ? a.x - b.x : a.y - b.y));
}

/** The indices of what lies inside the frames at `fi` (by its middle), not counting frames themselves. */
export function insideFrames(items: BoardItem[], fi: number[]): number[] {
  const fs = fi.map((i) => items[i]).filter((f) => f?.t === "frame" || f?.t === "goal") as { x: number; y: number; w: number; h: number }[]; // a goal frame carries what is drawn on it too
  if (!fs.length) return [];
  const own = new Set(fi);
  return items.flatMap((it, i) => {
    if (own.has(i) || it.t === "frame" || it.t === "goal") return [];
    const b = bounds(it), cx = (b[0] + b[2]) / 2, cy = (b[1] + b[3]) / 2;
    return fs.some((f) => cx >= f.x && cx <= f.x + f.w && cy >= f.y && cy <= f.y + f.h) ? [i] : [];
  });
}

/** The points of an item a drawing can be snapped to: ends and middles of lines; corners, side middles and the centre of a box. */
export type SnapKind = "end" | "mid" | "centre" | "quad" | "int" | "on";
/** The word beside a snap marker, as the original's, so what it caught is never a guess. */
export const SNAP_WORD: Record<SnapKind, string> = { end: "end", mid: "midpoint", centre: "centre", quad: "quadrant", int: "intersection", on: "on" };
type Key = [number, number, SnapKind];
function keyPoints(it: BoardItem): Key[] {
  if (it.t === "stroke" || it.t === "frame") return [];
  if (it.t === "shape" && (it.k === "line" || it.k === "arrow")) return [[it.x1, it.y1, "end"], [it.x2, it.y2, "end"], [(it.x1 + it.x2) / 2, (it.y1 + it.y2) / 2, "mid"]];
  if (it.t === "dim" || it.t === "ruler") return [[it.x1, it.y1, "end"], [it.x2, it.y2, "end"]];
  if (it.t === "angle") return [[it.x, it.y, "centre"], [it.x1, it.y1, "end"], [it.x2, it.y2, "end"]];
  if (it.t === "symbol") return [...pinsOf(it).map((q): Key => [q.x, q.y, "end"]), [it.x + it.w / 2, it.y + it.h / 2, "centre"]]; // its terminals, as the original's
  const b = it.t === "shape" ? ([Math.min(it.x1, it.x2), Math.min(it.y1, it.y2), Math.max(it.x1, it.x2), Math.max(it.y1, it.y2)] as Box) : bounds(it), [mx, my] = [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2];
  const sides: Key[] = [[mx, b[1], "mid"], [b[2], my, "mid"], [mx, b[3], "mid"], [b[0], my, "mid"]];
  if (it.t === "shape" && (it.k === "ellipse" || it.k === "diamond")) return [...sides.map(([x, y]): Key => [x, y, it.k === "ellipse" ? "quad" : "end"]), [mx, my, "centre"]]; // nothing at an ellipse's box corners
  return [[b[0], b[1], "end"], [b[2], b[1], "end"], [b[2], b[3], "end"], [b[0], b[3], "end"], ...sides, [mx, my, "centre"]];
}
/** A straight line's or a box's edges, for where two things cross. */
function edges(it: BoardItem): [number, number, number, number][] {
  if (it.t !== "shape" || it.r) return [];
  if (it.k === "line" || it.k === "arrow") return [[it.x1, it.y1, it.x2, it.y2]];
  if (it.k !== "rect") return [];
  const [x0, y0, x1, y1] = [Math.min(it.x1, it.x2), Math.min(it.y1, it.y2), Math.max(it.x1, it.x2), Math.max(it.y1, it.y2)];
  return [[x0, y0, x1, y0], [x1, y0, x1, y1], [x1, y1, x0, y1], [x0, y1, x0, y0]];
}
const cross = (a: number[], b: number[]): [number, number] | null => {
  const [x1, y1, x2, y2] = a as [number, number, number, number], [x3, y3, x4, y4] = b as [number, number, number, number];
  const d = (x2 - x1) * (y4 - y3) - (y2 - y1) * (x4 - x3);
  if (Math.abs(d) < 1e-9) return null;
  const t = ((x3 - x1) * (y4 - y3) - (y3 - y1) * (x4 - x3)) / d, u = ((x3 - x1) * (y2 - y1) - (y3 - y1) * (x2 - x1)) / d;
  return t < -1e-9 || t > 1 + 1e-9 || u < -1e-9 || u > 1 + 1e-9 ? null : [x1 + t * (x2 - x1), y1 + t * (y2 - y1)];
};
/** The nearest point to (x, y) along a shape's outline (a line's route; a box, ellipse or diamond's edge, turned with it), or null. */
function along(it: BoardItem, x: number, y: number): [number, number] | null {
  if (it.t !== "shape" || it.k === "poly") return null;
  if (it.k === "ellipse") return edgePoint(it, x, y);
  let p = connectorPath(it);
  if (it.k === "rect" || it.k === "diamond") { // round its outline, turned with it
    const [x0, y0, x1, y1] = [Math.min(it.x1, it.x2), Math.min(it.y1, it.y2), Math.max(it.x1, it.x2), Math.max(it.y1, it.y2)], [cx, cy] = [(x0 + x1) / 2, (y0 + y1) / 2];
    const c = it.k === "rect" ? [x0, y0, x1, y0, x1, y1, x0, y1, x0, y0] : [cx, y0, x1, cy, cx, y1, x0, cy, cx, y0], r = turnOf(it), [cs, sn] = [Math.cos(r), Math.sin(r)];
    p = c.map((v, i) => (i % 2 ? cy + (c[i - 1]! - cx) * sn + (v - cy) * cs : cx + (v - cx) * cs - (c[i + 1]! - cy) * sn));
  }
  let best: [number, number] | null = null, d = Infinity;
  for (let i = 0; i + 3 < p.length; i += 2) {
    const [ax, ay, bx, by] = [p[i]!, p[i + 1]!, p[i + 2]!, p[i + 3]!], l2 = (bx - ax) ** 2 + (by - ay) ** 2;
    const t = l2 ? Math.max(0, Math.min(1, ((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / l2)) : 0, q: [number, number] = [ax + t * (bx - ax), ay + t * (by - ay)];
    const k = Math.hypot(q[0] - x, q[1] - y);
    if (k < d) { d = k; best = q; }
  }
  return best;
}
/** What a point at (x, y) snaps to within `tol`: the nearest key point of any item, else where two edges cross, else anywhere along an edge (the weakest, nearer still); null for none. */
export function snapAt(items: BoardItem[], x: number, y: number, tol: number): { x: number; y: number; t: SnapKind } | null {
  let best: { x: number; y: number; t: SnapKind } | null = null, d = tol;
  for (const it of items) for (const [px, py, t] of keyPoints(it)) { const k = Math.hypot(px - x, py - y); if (k <= d) { d = k; best = { x: px, y: py, t }; } }
  if (best) return best;
  const near = items.map((it, i) => edges(it).map((e) => [i, ...e])).flat().filter(([, ax, ay, bx, by]) => Math.min(ax!, bx!) - tol <= x && x <= Math.max(ax!, bx!) + tol && Math.min(ay!, by!) - tol <= y && y <= Math.max(ay!, by!) + tol).slice(0, 48);
  for (let i = 0; i < near.length; i++) for (let j = i + 1; j < near.length; j++) {
    if (near[i]![0] === near[j]![0]) continue;
    const q = cross(near[i]!.slice(1), near[j]!.slice(1)), k = q ? Math.hypot(q[0] - x, q[1] - y) : Infinity;
    if (q && k <= d) { d = k; best = { x: q[0], y: q[1], t: "int" }; }
  }
  if (best) return best;
  d = tol * 0.7; // as the original's: along an edge only when nearer than a point would need
  for (const it of items) { const q = along(it, x, y), k = q ? Math.hypot(q[0] - x, q[1] - y) : Infinity; if (q && k <= d) { d = k; best = { x: q[0], y: q[1], t: "on" }; } }
  return best;
}
/** (x, y) moved onto what it snaps to within `tol`, else as it was. */
export function snapPoint(items: BoardItem[], x: number, y: number, tol: number): [number, number] {
  const s = snapAt(items, x, y, tol);
  return s ? [s.x, s.y] : [x, y];
}

/**
 * Tab and Enter on a selected box, as the original's decision trees: a child goes below it (right of its other
 * children), a sibling beside it under the same parent, each the same kind and size, joined by an elbow connector
 * and moved right until it lands in free space. Answers the new items and the new box's index.
 */
export function growTree(items: BoardItem[], i: number, kind: "child" | "sibling"): { items: BoardItem[]; index: number } {
  const node = items[i];
  if (!node || node.t !== "shape") return { items, index: -1 };
  let out = items, nodeId: string;
  [out, nodeId] = ensureId(out, i);
  const links = out.filter((it): it is BoardShape => it.t === "shape" && (it.k === "arrow" || it.k === "line"));
  const parentId = kind === "child" ? nodeId : links.find((l) => l.b === nodeId)?.a;
  const parentIx = parentId ? out.findIndex((it) => (it as { id?: string }).id === parentId) : -1;
  const [x0, y0, x1, y1] = [Math.min(node.x1, node.x2), Math.min(node.y1, node.y2), Math.max(node.x1, node.x2), Math.max(node.y1, node.y2)], w = x1 - x0, h = y1 - y0, gap = Math.max(40, w * 0.25);
  let x: number, y: number;
  if (parentIx >= 0) {
    const pb = bounds(out[parentIx]);
    const kids = links.filter((l) => l.a === parentId).map((l) => out.find((it) => (it as { id?: string }).id === l.b)).filter((it): it is BoardItem => !!it);
    y = pb[3] + Math.max(60, h * 0.8);
    x = kids.length ? Math.max(...kids.map((k) => bounds(k)[2])) + gap : (pb[0] + pb[2]) / 2 - w / 2;
  } else { x = x1 + gap; y = y0; }
  const boxes = out.filter((it) => it.t !== "stroke" && !(it.t === "shape" && (it.k === "line" || it.k === "arrow"))).map(bounds);
  for (let n = 0; n < 200 && boxes.some((b) => b[0] < x + w && b[2] > x && b[1] < y + h && b[3] > y); n++) x += gap / 2;
  const { id: _old, s: _label, a: _a, b: _b, ...look } = node;
  out = [...out, { ...look, x1: x, y1: y, x2: x + w, y2: y + h } as BoardShape];
  const index = out.length - 1;
  if (parentIx >= 0) {
    let childId: string;
    [out, childId] = ensureId(out, index);
    out = relink([...out, { t: "shape", k: "arrow", r: "elbow", c: node.c, w: 2, x1: 0, y1: 0, x2: 0, y2: 0, a: parentId, b: childId } as BoardShape]);
  }
  return { items: out, index };
}
