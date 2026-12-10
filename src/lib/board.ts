import type { BoardItem, BoardStroke } from "./types.ts";

/**
 * The maths behind a board (Workings phase 1): where a screen point is on the
 * board, zooming about a point, and which strokes the eraser touches.
 * A view maps board units to screen pixels: screen = board × z + (x, y).
 */
export interface View { x: number; y: number; z: number }

export const MIN_ZOOM = 0.1;
export const MAX_ZOOM = 8;

export const toBoard = (v: View, sx: number, sy: number): [number, number] => [(sx - v.x) / v.z, (sy - v.y) / v.z];

/** Zoom by `factor`, keeping the board point under (sx, sy) where it is. */
export function zoomAt(v: View, sx: number, sy: number, factor: number): View {
  const z = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, v.z * factor));
  const [bx, by] = toBoard(v, sx, sy);
  return { x: sx - bx * z, y: sy - by * z, z };
}

/** A stroke's drawn width at a point's pressure (0–1). */
export const widthAt = (w: number, pressure: number) => w * (0.5 + pressure);

function distToSegment(px: number, py: number, ax: number, ay: number, bx: number, by: number): number {
  const dx = bx - ax, dy = by - ay;
  const len2 = dx * dx + dy * dy;
  const t = len2 ? Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / len2)) : 0;
  return Math.hypot(px - (ax + t * dx), py - (ay + t * dy));
}

/** Whether a circle of radius r at (x, y) touches the stroke's line or its width. */
export function touches(s: BoardStroke, x: number, y: number, r: number): boolean {
  const p = s.p;
  for (let i = 0; i + 2 < p.length; i += 3) {
    const j = i + 3 < p.length ? i + 3 : i; // a one-point stroke is a dot
    const reach = r + widthAt(s.w, p[i + 2]) / 2;
    if (distToSegment(x, y, p[i], p[i + 1], p[j], p[j + 1]) <= reach) return true;
  }
  return false;
}

export type Box = [number, number, number, number]; // x0, y0, x1, y1

/** shortcut: a text box is sized by 0.6 em a letter and 1.25 em a line, not measured; measure with the canvas if the selection box looks off. */
export const textSize = (s: string, size: number): [number, number] => {
  const lines = s.split("\n");
  return [Math.max(1, ...lines.map((l) => l.length)) * size * 0.6, lines.length * size * 1.25];
};

/** The box an item covers, width included. */
export function bounds(it: BoardItem): Box {
  switch (it.t) {
    case "stroke": {
      let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
      for (let i = 0; i + 2 < it.p.length; i += 3) {
        const h = widthAt(it.w, it.p[i + 2]) / 2;
        x0 = Math.min(x0, it.p[i] - h); y0 = Math.min(y0, it.p[i + 1] - h);
        x1 = Math.max(x1, it.p[i] + h); y1 = Math.max(y1, it.p[i + 1] + h);
      }
      return [x0, y0, x1, y1];
    }
    case "shape": {
      const h = it.w / 2;
      return [Math.min(it.x1, it.x2) - h, Math.min(it.y1, it.y2) - h, Math.max(it.x1, it.x2) + h, Math.max(it.y1, it.y2) + h];
    }
    case "text": {
      const [w, h] = textSize(it.s, it.size);
      return [it.x, it.y, it.x + w, it.y + h];
    }
    default:
      return [it.x, it.y, it.x + it.w, it.y + it.h];
  }
}

/** Whether a circle of radius r at (x, y) touches the item (a shape by its outline, a note or picture anywhere on it). */
export function hits(it: BoardItem, x: number, y: number, r: number): boolean {
  if (it.t === "stroke") return touches(it, x, y, r);
  if (it.t === "shape") {
    const reach = r + it.w / 2;
    const [x0, y0, x1, y1] = [Math.min(it.x1, it.x2), Math.min(it.y1, it.y2), Math.max(it.x1, it.x2), Math.max(it.y1, it.y2)];
    if (it.k === "line" || it.k === "arrow") return distToSegment(x, y, it.x1, it.y1, it.x2, it.y2) <= reach;
    if (it.k === "rect")
      return distToSegment(x, y, x0, y0, x1, y0) <= reach || distToSegment(x, y, x1, y0, x1, y1) <= reach ||
        distToSegment(x, y, x1, y1, x0, y1) <= reach || distToSegment(x, y, x0, y1, x0, y0) <= reach;
    const a = Math.max((x1 - x0) / 2, 0.01), b = Math.max((y1 - y0) / 2, 0.01);
    const d = Math.hypot((x - (x0 + x1) / 2) / a, (y - (y0 + y1) / 2) / b);
    return Math.abs(d - 1) * Math.min(a, b) <= reach; // shortcut: exact on a circle, close on a thin ellipse
  }
  const [x0, y0, x1, y1] = bounds(it);
  return x >= x0 - r && x <= x1 + r && y >= y0 - r && y <= y1 + r;
}

/** The items left after erasing at (x, y); the same array when none was touched, so nothing saves. */
export function eraseAt(items: BoardItem[], x: number, y: number, r: number): BoardItem[] {
  const left = items.filter((s) => !hits(s, x, y, r));
  return left.length === items.length ? items : left;
}

/** The item moved by (dx, dy). */
export function moveItem(it: BoardItem, dx: number, dy: number): BoardItem {
  switch (it.t) {
    case "stroke": return { ...it, p: it.p.map((n, i) => (i % 3 === 0 ? n + dx : i % 3 === 1 ? n + dy : n)) };
    case "shape": return { ...it, x1: it.x1 + dx, y1: it.y1 + dy, x2: it.x2 + dx, y2: it.y2 + dy };
    default: return { ...it, x: it.x + dx, y: it.y + dy };
  }
}

/** The item scaled by (sx, sy) about (ox, oy); a text box scales its font and a stroke its width by the mean. */
export function scaleItem(it: BoardItem, sx: number, sy: number, ox: number, oy: number): BoardItem {
  const X = (x: number) => ox + (x - ox) * sx, Y = (y: number) => oy + (y - oy) * sy, m = (Math.abs(sx) + Math.abs(sy)) / 2;
  switch (it.t) {
    case "stroke": return { ...it, w: it.w * m, p: it.p.map((n, i) => (i % 3 === 0 ? X(n) : i % 3 === 1 ? Y(n) : n)) };
    case "shape": return { ...it, w: it.w * m, x1: X(it.x1), y1: Y(it.y1), x2: X(it.x2), y2: Y(it.y2) };
    case "text": return { ...it, x: X(it.x), y: Y(it.y), size: it.size * m };
    default: {
      const [x0, x1] = [X(it.x), X(it.x + it.w)].sort((a, b) => a - b), [y0, y1] = [Y(it.y), Y(it.y + it.h)].sort((a, b) => a - b);
      return { ...it, x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
    }
  }
}

/** The union of the items' boxes, or null for none. */
export function unionBox(items: BoardItem[]): Box | null {
  if (!items.length) return null;
  return items.map((i) => bounds(i)).reduce((a, b): Box => [Math.min(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[2], b[2]), Math.max(a[3], b[3])]);
}

/** Points that stand for an item when a lasso decides whether it is inside. */
function samples(it: BoardItem): [number, number][] {
  if (it.t === "stroke") { const o: [number, number][] = []; for (let i = 0; i + 2 < it.p.length; i += 3) o.push([it.p[i], it.p[i + 1]]); return o; }
  const [x0, y0, x1, y1] = bounds(it);
  return [[x0, y0], [x1, y0], [x1, y1], [x0, y1], [(x0 + x1) / 2, (y0 + y1) / 2]];
}

const inPolygon = (poly: [number, number][], x: number, y: number) => {
  let inside = false;
  for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
    const [xi, yi] = poly[i], [xj, yj] = poly[j];
    if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
  }
  return inside;
};

/** The items a lasso (a closed polygon) encloses: those with a point inside it. */
export const inLasso = (items: BoardItem[], poly: [number, number][]) =>
  poly.length < 3 ? [] : items.filter((it) => samples(it).some(([x, y]) => inPolygon(poly, x, y)));

/** The items a rectangle touches. */
export const inBox = (items: BoardItem[], b: Box) =>
  items.filter((it) => { const q = bounds(it); return q[0] <= b[2] && q[2] >= b[0] && q[1] <= b[3] && q[3] >= b[1]; });

const num = (v: unknown) => typeof v === "number" && Number.isFinite(v);
const str = (v: unknown) => typeof v === "string";

/** What came over the API, keeping only items the canvas can draw. */
export function cleanItems(v: unknown): BoardItem[] {
  if (!Array.isArray(v)) return [];
  return v.filter((i): i is BoardItem => {
    if (!i || typeof i !== "object") return false;
    switch (i.t) {
      case "stroke": return str(i.c) && num(i.w) && Array.isArray(i.p) && i.p.length >= 3 && i.p.every(num);
      case "shape": return ["line", "arrow", "rect", "ellipse"].includes(i.k) && str(i.c) && [i.w, i.x1, i.y1, i.x2, i.y2].every(num);
      case "text": return [i.x, i.y, i.size].every(num) && str(i.s) && str(i.c);
      case "note": return [i.x, i.y, i.w, i.h].every(num) && str(i.s) && str(i.bg);
      case "image": return [i.x, i.y, i.w, i.h].every(num) && str(i.src);
      default: return false;
    }
  });
}

/** The corner of `b` within r of (x, y): 0 top-left, 1 top-right, 2 bottom-right, 3 bottom-left, or -1. */
export function cornerAt(b: Box, x: number, y: number, r: number): number {
  const c: [number, number][] = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]];
  return c.findIndex(([cx, cy]) => Math.abs(x - cx) <= r && Math.abs(y - cy) <= r);
}

/** Dragging corner `corner` of `b` to (x, y): the scale to apply about the opposite corner, which stays put. A box never flips or shrinks past 5%. */
export function resizeBy(b: Box, corner: number, x: number, y: number): { sx: number; sy: number; ox: number; oy: number } {
  const [ox, oy] = [corner === 0 || corner === 3 ? b[2] : b[0], corner < 2 ? b[3] : b[1]];
  const [cx, cy] = [corner === 0 || corner === 3 ? b[0] : b[2], corner < 2 ? b[1] : b[3]];
  const k = (to: number, from: number, o: number) => Math.max(0.05, (to - o) / (from - o || 1) || 0.05);
  return { sx: k(x, cx, ox), sy: k(y, cy, oy), ox, oy };
}

/** The view that fits `items` in a w × h screen with a margin; the origin at 100% when there is nothing. */
export function fitView(items: BoardItem[], w: number, h: number, margin = 40): View {
  const b = unionBox(items);
  if (!b || w <= margin * 2 || h <= margin * 2) return { x: 0, y: 0, z: 1 };
  const z = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, Math.min((w - margin * 2) / Math.max(1, b[2] - b[0]), (h - margin * 2) / Math.max(1, b[3] - b[1]), 1)));
  return { z, x: (w - (b[2] - b[0]) * z) / 2 - b[0] * z, y: (h - (b[3] - b[1]) * z) / 2 - b[1] * z };
}

const one = (s: string) => s.replace(/\n/g, " / ");

/** What the words and shapes on a board say, as lines: for a chat that gets the picture too. Strokes are only counted. */
export function itemsText(items: BoardItem[]): string {
  const r = (b: Box) => `${Math.round(b[0])},${Math.round(b[1])}`;
  const lines: string[] = [];
  let strokes = 0;
  items.forEach((it) => {
    if (it.t === "stroke") strokes++;
    else if (it.t === "note") lines.push(`- note at ${r(bounds(it))}: ${one(it.s)}`);
    else if (it.t === "text") lines.push(`- text at ${r(bounds(it))}: ${one(it.s)}`);
    else if (it.t === "shape") lines.push(it.k === "arrow" || it.k === "line" ? `- ${it.k} from ${Math.round(it.x1)},${Math.round(it.y1)} to ${Math.round(it.x2)},${Math.round(it.y2)}` : `- ${it.k} at ${r(bounds(it))}`);
    else lines.push(`- picture at ${r(bounds(it))}`);
  });
  if (strokes) lines.push(`- ${strokes} pen stroke${strokes === 1 ? "" : "s"}`);
  return lines.join("\n");
}

/** Whether pasted or dropped text is a Mermaid flowchart. */
export const isFlowchart = (s: string) => /^\s*(flowchart|graph)\s+(TD|TB|BT|LR|RL)\b/i.test(s);
