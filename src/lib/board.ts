import type { BoardItem, BoardMath, BoardShape, BoardStroke, BoardUnit } from "./types.ts";
import { SYMBOL_KINDS, labelAt, pinsOf } from "./symbols.ts";

import { breakable, cut } from "./scripts.ts";
/** How far an item is turned about its middle: a box shape or a symbol (radians clockwise); 0 for anything else. */
export const turnOf = (it: BoardItem): number => (it.t === "shape" || it.t === "symbol") && it.rot ? it.rot : 0;

/**
 * The maths behind a board (Workings phase 1): where a screen point is on the
 * board, zooming about a point, and which strokes the eraser touches.
 * A view maps board units to screen pixels: screen = board × z + (x, y).
 */
export interface View { x: number; y: number; z: number }

export const MIN_ZOOM = 0.05;
export const MAX_ZOOM = 24;

export const toBoard = (v: View, sx: number, sy: number): [number, number] => [(sx - v.x) / v.z, (sy - v.y) / v.z];

/** Zoom by `factor`, keeping the board point under (sx, sy) where it is. */
export function zoomAt(v: View, sx: number, sy: number, factor: number): View {
  const z = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, v.z * factor));
  const [bx, by] = toBoard(v, sx, sy);
  return { x: sx - bx * z, y: sy - by * z, z };
}

/**
 * A stroke's drawn width at a point's pressure (0 to 1): the original app's curve (a smoothstep, thinning 0.6), scaled so the
 * middle pressure (a mouse, or a pen at rest) draws exactly `w`; the ends are 0.57 w and 1.43 w. A pen set to answer pressure
 * more than that keeps samples a little past 0 and 1 (`withAmount`), where the width runs on in a straight line.
 */
export const widthAt = (w: number, pressure: number) => {
  const p = Math.min(1.6, Math.max(-0.6, pressure));
  return (w * (0.4 + 0.6 * (p < 0 ? p : p > 1 ? p : p * p * (3 - 2 * p)))) / 0.7;
};
/** The amount today's lines are drawn with. */
export const PRESSURE_AMOUNT = 0.6;
/**
 * The pressure to keep for a press of `p` when the Pressure setting is `t`, the original's thinning: a line of width
 * `1 - t + t * ease(p)`, set so the middle press draws the pen's own width. The amount is settled as the line is written,
 * in the pressure itself, so a line already on a board never changes; 0.6, what `widthAt` draws, keeps it as it came.
 */
export function withAmount(p: number, t: number): number {
  if (t === PRESSURE_AMOUNT) return p;
  const q = Math.min(1, Math.max(0, p)), e = ((0.7 * (1 - t + t * q * q * (3 - 2 * q))) / (1 - t / 2) - 0.4) / 0.6;
  return Math.round((e <= 0 || e >= 1 ? e : 0.5 - Math.sin(Math.asin(1 - 2 * e) / 3)) * 1e4) / 1e4; // the ease the other way
}

/** The ends of a stroke run narrower, as the original's nib does: from 0.6 of the width at the tip to full over `2.5 w` of line. */
export const taperAt = (along: number, total: number, w: number) => {
  const k = (d: number) => Math.min(1, Math.sqrt(Math.min(1, Math.max(0, d / (w * 2.5)))) * 0.4 + 0.6);
  return k(along) * k(total - along);
};

function distToSegment(px: number, py: number, ax: number, ay: number, bx: number, by: number): number {
  const dx = bx - ax, dy = by - ay;
  const len2 = dx * dx + dy * dy;
  const t = len2 ? Math.max(0, Math.min(1, ((px - ax) * dx + (py - ay) * dy) / len2)) : 0;
  return Math.hypot(px - (ax + t * dx), py - (ay + t * dy));
}

const strokeBoxes = new WeakMap<BoardStroke, Box>(); // a stroke on a board never changes: an edit is a new one
/** A stroke's box, worked out once; one that was only moved has the box it had, moved. Not to be changed: it is kept. */
export function strokeBox(s: BoardStroke): Box {
  const had = strokeBoxes.get(s);
  if (had) return had;
  const from = shiftOf(s);
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  if (from) { const o = strokeBox(from.of as BoardStroke); [x0, y0, x1, y1] = [o[0] + from.dx, o[1] + from.dy, o[2] + from.dx, o[3] + from.dy]; }
  else for (let i = 0; i + 2 < s.p.length; i += 3) {
    const x = s.p[i], y = s.p[i + 1], h = widthAt(s.w, s.p[i + 2]) / 2;
    if (x - h < x0) x0 = x - h; if (x + h > x1) x1 = x + h;
    if (y - h < y0) y0 = y - h; if (y + h > y1) y1 = y + h;
  }
  const b: Box = [x0, y0, x1, y1];
  strokeBoxes.set(s, b);
  return b;
}
/** Whether a circle of radius r at (x, y) touches the stroke's line or its width. */
export function touches(s: BoardStroke, x: number, y: number, r: number): boolean {
  const b = strokeBox(s);
  if (x < b[0] - r || x > b[2] + r || y < b[1] - r || y > b[3] + r) return false;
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
/** The lines of `s` wrapped to `width`, words kept whole, measured by `measure`. */
export function wrapText(s: string, width: number, measure: (t: string) => number): string[] {
  const out: string[] = [];
  for (const para of s.split("\n")) {
    let line = "";
    for (const word of breakable(para)) {
      if (line && measure(line + word) > width) { out.push(line.trimEnd()); line = word; } else line += word;
    }
    out.push(line.trimEnd());
  }
  return out;
}

/** The words of `s`, a list for each line typed, each with its width: measured once, then set at any size by adding up. */
export type Measured = { s: string; w: number }[][];
export const measured = (s: string, measure: (t: string) => number): Measured => s.split("\n").map((l) => breakable(l).map((t) => ({ s: t, w: measure(t) })));

/**
 * How a note's words are set when it is seen from far out: at `far`, the size (in board units) that is easy to read from here, or
 * the largest under it that all of them fit the paper at. When all of them would be too small to read, as many as fit at three
 * quarters of `far`, with "…", if that is two lines or more. Null: at `size`, their own, which `words` are measured at.
 */
export function noteWords(words: Measured, w: number, h: number, far: number, size: number): { size: number; lines: string[] } | null {
  const at = (f: number) => {
    const out: string[] = [], room = (w * size) / f;
    for (const para of words) {
      let line = "", x = 0;
      for (const t of para) if (line && x + t.w > room) { out.push(line.trimEnd()); line = t.s; x = t.w; } else { line += t.s; x += t.w; }
      out.push(line.trimEnd());
    }
    return out;
  };
  const longest = Math.max(...words.flatMap((p) => p.map((t) => t.w))), least = far * 0.75, n = Math.floor(h / (least * 1.25));
  for (let f = far; f > size; f *= 0.92) {
    if (f < least && n >= 2 && (longest * least) / size <= w) {
      const lines = at(least), last = lines[n - 1] ?? "";
      return { size: least, lines: lines.length <= n ? lines : [...lines.slice(0, n - 1), `${last.includes(" ") ? last.replace(/\s+\S*$/, "") : last}…`] };
    }
    if ((longest * f) / size > w) continue; // a word is not broken to be bigger
    const lines = at(f);
    if (lines.length * f * 1.25 <= h) return { size: f, lines };
  }
  return null;
}

/** How many rows `s` takes in a box `width` wide that breaks a word only when a row can't hold it (`overflow-wrap: anywhere`); never too few. */
export function rowsOf(s: string, width: number, measure: (t: string) => number): number {
  let rows = 1, at = 0;
  for (const word of s.split(/(?<= )/)) {
    const w = measure(word.trimEnd());
    if (at && at + w > width) { rows++; at = 0; }
    if (w > width) {
      // Each broken row may end up to a letter short.
      rows += Math.ceil(w / Math.max(1, width - measure("W"))) - 1;
      at = width;
    } else at += measure(word);
  }
  return rows;
}

export const textSize = (s: string, size: number): [number, number] => {
  const lines = s.split("\n");
  return [Math.max(1, ...lines.map((l) => l.length)) * size * 0.6, lines.length * size * 1.25];
};

/** What typeset maths measured at when the page drew it (the page fills this in); an estimate until then. */
export const mathSizes = new Map<string, [number, number]>();
export const mathKey = (it: { s: string; size: number }) => `${it.size}\n${it.s}`;

const texed = new WeakMap<BoardItem, BoardMath | null>();
/**
 * A text box with `$…$` in it, as the maths item that typesets it: the words in KaTeX's sans (\textsf), the maths between
 * dollars as TeX, a line of the box a row. Null for plain text (and a calc block). Kept per item, so it is worked out once.
 */
export function inlineTex(it: BoardItem): BoardMath | null {
  if ((it.t !== "text" && it.t !== "note") || (it.t === "text" && it.calc) || !it.s.includes("$")) return null;
  let m = texed.get(it);
  if (m !== undefined) return m;
  const esc = (t: string) => t.replace(/[\\{}#$%&_^~]/g, (c) => (c === "\\" ? "\\textbackslash{}" : c === "^" ? "\\^{}" : c === "~" ? "\\~{}" : `\\${c}`));
  // The original's (Pandoc's) rule: the opening $ not before a space, the closing one not after a space nor before a digit,
  // so "$5 and $10" stays money; \$ is a dollar always; $$…$$ is display style.
  const re = /\\\$|\$\$([^$]+)\$\$|\$(?!\s)([^$]*?[^\s$\\]|[^\s$])\$(?!\d)/g;
  let ok = false;
  const rows = it.s.split("\n").map((l) => {
    let out = "", plain = "", last = 0;
    for (const m of l.matchAll(re)) {
      plain += l.slice(last, m.index); last = m.index! + m[0].length;
      if (m[0] === "\\$") { plain += "$"; continue; }
      if (plain) out += `\\textsf{${esc(plain)}}`;
      plain = ""; ok = true;
      out += m[1] !== undefined ? `\\displaystyle ${m[1]}` : m[2];
    }
    plain += l.slice(last);
    return out + (plain ? `\\textsf{${esc(plain)}}` : "");
  });
  // a note's words sit inside its paper, as paint.ts sets them (NOTE_PAD 8, NOTE_FONT 16, NOTE_INK); shortcut: a note's maths rows do not wrap, only its own line breaks start a row
  const [x, y, size, c, al] = it.t === "note" ? [it.x + 8, it.y + 8, 16, "#1f2937", undefined] : [it.x, it.y, it.size, it.c, it.al];
  m = ok ? { t: "math", c, x, y, size, s: rows.length > 1 ? `\\begin{array}{${al === "c" ? "c" : al === "r" ? "r" : "l"}}${rows.join("\\\\")}\\end{array}` : rows[0]! } : null;
  texed.set(it, m);
  return m;
}

/** The box an item covers, width included. */
export function bounds(it: BoardItem): Box {
  switch (it.t) {
    case "stroke": return [...strokeBox(it)];
    case "shape": {
      const h = it.w / 2;
      if (it.rot) { // the turned box's corners
        const [cx, cy, c, s] = [(it.x1 + it.x2) / 2, (it.y1 + it.y2) / 2, Math.cos(it.rot), Math.sin(it.rot)], ex = Math.abs(it.x2 - it.x1) / 2, ey = Math.abs(it.y2 - it.y1) / 2;
        const hx = Math.abs(ex * c) + Math.abs(ey * s) + h, hy = Math.abs(ex * s) + Math.abs(ey * c) + h;
        return [cx - hx, cy - hy, cx + hx, cy + hy];
      }
      const pp = it.pts ?? (it.cv ? connectorPath(it) : null);
      if (pp) { const xs = pp.filter((_, i) => i % 2 === 0), ys = pp.filter((_, i) => i % 2 === 1); return [Math.min(...xs) - h, Math.min(...ys) - h, Math.max(...xs) + h, Math.max(...ys) + h]; }
      return [Math.min(it.x1, it.x2) - h, Math.min(it.y1, it.y2) - h, Math.max(it.x1, it.x2) + h, Math.max(it.y1, it.y2) + h];
    }
    case "text": {
      const tex = inlineTex(it);
      if (tex) { const [w, h] = mathSizes.get(mathKey(tex)) ?? textSize(it.s.replace(/\$/g, ""), it.size); return [it.x, it.y, it.x + w, it.y + h]; }
      if (it.w && !it.calc) return [it.x, it.y, it.x + it.w, it.y + wrapText(it.s, it.w, (t) => t.length * it.size * 0.6).length * it.size * 1.25]; // a set width: the words wrap to it (shortcut: an estimate of the letters' width, as textSize)
      const [w, h] = textSize(it.s, it.size);
      return [it.x, it.y, it.x + w + (it.calc ? it.size * 9 : 0), it.y + h]; // room for the answers
    }
    case "math": {
      const [w, h] = mathSizes.get(mathKey(it)) ?? textSize(it.s, it.size);
      return [it.x, it.y, it.x + w, it.y + h];
    }
    case "dim": {
      const q = dimGeometry(it), m = 12;
      if (it.k) { // the leader and its words, beside the circle
        const l = dimLeader(it), tw = textSize(it.s || "R 000.0 mm", l.size)[0], e = l.s[0] + l.side * (tw + 3);
        return [Math.min(q.p[0], q.q[0], l.t[0], e) - 4, Math.min(q.p[1], q.q[1], l.t[1] - l.size) - 4, Math.max(q.p[0], q.q[0], l.t[0], e) + 4, Math.max(q.p[1], q.q[1], l.t[1] + l.size * 0.4) + 4];
      }
      return [Math.min(q.a[0], q.b[0], q.p[0], q.q[0]) - m, Math.min(q.a[1], q.b[1], q.p[1], q.q[1]) - m, Math.max(q.a[0], q.b[0], q.p[0], q.q[0]) + m, Math.max(q.a[1], q.b[1], q.p[1], q.q[1]) + m];
    }
    case "ruler": {
      const q = rulerGeometry(it);
      return [Math.min(it.x1, it.x2, q.c[0], q.d[0]), Math.min(it.y1, it.y2, q.c[1], q.d[1]), Math.max(it.x1, it.x2, q.c[0], q.d[0]), Math.max(it.y1, it.y2, q.c[1], q.d[1])];
    }
    case "angle": {
      const r = Math.max(Math.hypot(it.x1 - it.x, it.y1 - it.y), Math.hypot(it.x2 - it.x, it.y2 - it.y));
      return [Math.min(it.x, it.x1, it.x2), Math.min(it.y, it.y1, it.y2), Math.max(it.x, it.x1, it.x2), Math.max(it.y, it.y1, it.y2)].map((v, i) => v + (i < 2 ? -1 : 1) * Math.min(r, 14)) as Box;
    }
    case "frame": return [it.x, it.y - FRAME_LABEL, it.x + it.w, it.y + it.h]; // with its name
    case "symbol": {
      const [cx, cy] = [it.x + it.w / 2, it.y + it.h / 2];
      let [ex, ey] = [it.w / 2, it.h / 2];
      if (it.s) { // grown evenly about its middle to take the label in, as the original's (so a turn keeps the part on its terminals)
        const ly = labelAt(it, 14)[1];
        [ex, ey] = [Math.max(ex, (Math.max(28, it.s.length * 8.4)) / 2), Math.max(ey, Math.abs(ly - cy) + 10)];
      }
      const [c, s] = [Math.cos(it.rot ?? 0), Math.sin(it.rot ?? 0)], hx = Math.abs(ex * c) + Math.abs(ey * s), hy = Math.abs(ex * s) + Math.abs(ey * c);
      return [cx - hx, cy - hy, cx + hx, cy + hy];
    }
    default:
      return [it.x, it.y, it.x + it.w, it.y + it.h];
  }
}

// ---------------------------------------------------------------- measuring

/** What a board measures in: its unit and how many of it one board unit is. */
export interface Units { unit: BoardUnit; scale: number }
export const PX: Units = { unit: "px", scale: 1 };
const PREC: Record<BoardUnit, number> = { px: 0, mm: 1, cm: 2, in: 3 };

/** A length in board units as text in the board's unit: "42.5 mm". */
/** The original's Calibrate: the scale that makes a line `len` board units long read as `real` ("2.5", "40 cm", "1.2 m").
 *  A bare number is in the board's unit (mm when the board has none yet); metres are kept as mm. Null for no length. */
export function calibrate(len: number, real: string, u: Units): Units | null {
  const m = /^\s*(\d+(?:\.\d*)?|\.\d+)\s*(mm|cm|in|m)?\s*$/i.exec(real.replace(",", "."));
  if (!m || !(len > 0)) return null;
  let v = +m[1]!, unit = (m[2]?.toLowerCase() ?? (u.unit === "px" ? "mm" : u.unit)) as BoardUnit | "m";
  if (unit === "m") { v *= 1000; unit = "mm"; }
  return v > 0 ? { unit, scale: +(v / len).toPrecision(6) } : null;
}
export const fmtLen = (len: number, u: Units) => `${(len * u.scale).toFixed(PREC[u.unit])} ${u.unit}`;

/** The angle at `v` between the arms to `a` and `b`, in degrees 0–180. */
export function angleDeg(v: [number, number], a: [number, number], b: [number, number]): number {
  const [ux, uy, wx, wy] = [a[0] - v[0], a[1] - v[1], b[0] - v[0], b[1] - v[1]];
  const d = Math.hypot(ux, uy) * Math.hypot(wx, wy);
  return d ? (Math.acos(Math.max(-1, Math.min(1, (ux * wx + uy * wy) / d))) * 180) / Math.PI : 0;
}

/** A dimension's measured ends, its line (p to q: the ends moved `off` to the side) and the length. */
export function dimGeometry(d: { x1: number; y1: number; x2: number; y2: number; off: number }) {
  const len = Math.hypot(d.x2 - d.x1, d.y2 - d.y1), ux = len ? (d.x2 - d.x1) / len : 1, uy = len ? (d.y2 - d.y1) / len : 0;
  const [nx, ny] = [-uy, ux];
  return { len, u: [ux, uy] as [number, number], n: [nx, ny] as [number, number], a: [d.x1, d.y1] as [number, number], b: [d.x2, d.y2] as [number, number],
    p: [d.x1 + nx * d.off, d.y1 + ny * d.off] as [number, number], q: [d.x2 + nx * d.off, d.y2 + ny * d.off] as [number, number] };
}
/** A radius's or diameter's leader, as the original's: on past the circle by 1.6 head lengths (`t`), then a short level
 *  shoulder (`s`) toward the side it leans, where the text starts; `side` is 1 to the right, -1 to the left. */
export function dimLeader(d: { x1: number; y1: number; x2: number; y2: number; off: number; w: number }) {
  const g = dimGeometry(d), run = (9 + d.w) * 1.6, size = Math.max(10, 12 + d.w), side = g.u[0] >= 0 ? 1 : -1;
  const t: [number, number] = [g.q[0] + g.u[0] * run, g.q[1] + g.u[1] * run];
  return { t, s: [t[0] + side * size * 0.6, t[1]] as [number, number], side, size };
}
export const RULER_W = 36;
/** A ruler's far corners: the strip lies along the line, RULER_W to its left-hand side. */
export function rulerGeometry(r: { x1: number; y1: number; x2: number; y2: number }) {
  const len = Math.hypot(r.x2 - r.x1, r.y2 - r.y1), ux = len ? (r.x2 - r.x1) / len : 1, uy = len ? (r.y2 - r.y1) / len : 0;
  const [nx, ny] = [-uy * RULER_W, ux * RULER_W];
  return { len, u: [ux, uy] as [number, number], n: [nx, ny] as [number, number], c: [r.x2 + nx, r.y2 + ny] as [number, number], d: [r.x1 + nx, r.y1 + ny] as [number, number] };
}
/** The step between ruler ticks, in the board's unit: 1, 2 or 5 times a power of ten that keeps them at least `minGap` board units apart. */
export function tickStep(u: Units, minGap = 8): number {
  const raw = minGap * u.scale; // the least step, in the unit
  const p = 10 ** Math.floor(Math.log10(raw));
  return [1, 2, 5, 10].map((m) => m * p).find((s) => s >= raw - 1e-12)!;
}

/** The height of a frame's name, above its top-left corner, in board units. */
export const FRAME_LABEL = 22;

/** Whether a circle of radius r at (x, y) touches the item (a shape by its outline, a note or picture anywhere on it). */
export function hits(it: BoardItem, x: number, y: number, r: number): boolean {
  if (it.t === "stroke") return touches(it, x, y, r);
  if (it.t === "shape") {
    if (it.rot && isBoxShape(it)) { // test the point turned back into the shape's own box
      const [cx, cy, c, s] = [(it.x1 + it.x2) / 2, (it.y1 + it.y2) / 2, Math.cos(it.rot), Math.sin(it.rot)];
      [x, y] = [cx + (x - cx) * c + (y - cy) * s, cy - (x - cx) * s + (y - cy) * c];
    }
    const reach = r + it.w / 2;
    const [x0, y0, x1, y1] = [Math.min(it.x1, it.x2), Math.min(it.y1, it.y2), Math.max(it.x1, it.x2), Math.max(it.y1, it.y2)];
    if (it.k === "line" || it.k === "arrow") {
      const p = connectorPath(it);
      for (let i = 0; i + 3 < p.length; i += 2) if (distToSegment(x, y, p[i], p[i + 1], p[i + 2], p[i + 3]) <= reach) return true;
      return false;
    }
    if (it.k === "diamond") {
      const [cx, cy] = [(x0 + x1) / 2, (y0 + y1) / 2];
      const c: [number, number][] = [[cx, y0], [x1, cy], [cx, y1], [x0, cy]];
      return c.some(([ax, ay], i) => distToSegment(x, y, ax, ay, c[(i + 1) % 4][0], c[(i + 1) % 4][1]) <= reach);
    }
    if (it.k === "rect")
      return distToSegment(x, y, x0, y0, x1, y0) <= reach || distToSegment(x, y, x1, y0, x1, y1) <= reach ||
        distToSegment(x, y, x1, y1, x0, y1) <= reach || distToSegment(x, y, x0, y1, x0, y0) <= reach;
    const a = Math.max((x1 - x0) / 2, 0.01), b = Math.max((y1 - y0) / 2, 0.01);
    const d = Math.hypot((x - (x0 + x1) / 2) / a, (y - (y0 + y1) / 2) / b);
    return Math.abs(d - 1) * Math.min(a, b) <= reach; // shortcut: exact on a circle, close on a thin ellipse
  }
  if (it.t === "symbol" && it.rot) { // the point turned back into the part's own box
    const [cx, cy, c, s] = [it.x + it.w / 2, it.y + it.h / 2, Math.cos(it.rot), Math.sin(it.rot)];
    [x, y] = [cx + (x - cx) * c + (y - cy) * s, cy - (x - cx) * s + (y - cy) * c];
    return x >= it.x - r && x <= it.x + it.w + r && y >= it.y - r && y <= it.y + it.h + r;
  }
  if (it.t === "frame") { // only by its edge: inside, the pen and the box are for what is written there
    if (y < it.y && y >= it.y - FRAME_LABEL && x >= it.x && x <= it.x + Math.max(it.w * 0.5, 120)) return true; // its name
    const inside = x >= it.x && x <= it.x + it.w && y >= it.y && y <= it.y + it.h;
    return within(it, x, y, r) && (!inside || Math.min(x - it.x, it.x + it.w - x, y - it.y, it.y + it.h - y) <= r + 2);
  }
  return within(it, x, y, r);
}

/** A shape that is a box (turns as a whole), not a line or arrow (whose ends turn). shortcut: connectors and snap points use a turned box's upright edges; turn them too if a user ties arrows to turned boxes. */
export const isBoxShape = (s: BoardShape) => s.k !== "line" && s.k !== "arrow";

/** Whether (x, y) is within r of the item's box: where a connector's end counts as landing on it. */
export function within(it: BoardItem, x: number, y: number, r: number): boolean {
  const [x0, y0, x1, y1] = bounds(it);
  return x >= x0 - r && x <= x1 + r && y >= y0 - r && y <= y1 + r;
}

const milli = (n: number) => Math.round(n * 1000) / 1000;
/** A stroke's points put elsewhere by `X` and `Y` (its pressures kept), to a thousandth of a unit as they were drawn: a moved line must not take three times the room in the save. */
export function strokeTo(p: number[], X: (x: number, y: number) => number, Y: (x: number, y: number) => number): number[] {
  const to = new Array<number>(p.length); // a plain loop: every point of every chosen line goes through here each time the hand moves
  for (let i = 0; i < p.length; i += 3) { to[i] = milli(X(p[i], p[i + 1])); to[i + 1] = milli(Y(p[i], p[i + 1])); to[i + 2] = p[i + 2]; }
  return to;
}

/** The items left after rubbing out the part of each stroke within r of (x, y) (other items go whole); the same array when nothing was touched. */
export function erasePart(items: BoardItem[], x: number, y: number, r: number): BoardItem[] {
  let changed = false;
  const out: BoardItem[] = [];
  for (const s of items) {
    if (s.lk || s.t === "chat" || s.t === "goal" || s.t === "widget" || s.t === "window" || s.t === "auto" || s.t === "notebook" || !hits(s, x, y, r)) { out.push(s); continue; } // what is locked is not rubbed out, nor a chat card (Delete takes one off)
    changed = true;
    if (s.t !== "stroke" || s.p.length < 6) continue;
    const gap = Math.max(0.2, r * 0.4), reach = r + s.w / 2;
    let run: number[] = [];
    const flush = () => { if (run.length >= 6) { const { id: _id, ...rest } = s as typeof s & { id?: string }; out.push({ ...rest, p: run }); } run = []; };
    const keep = (px: number, py: number, pp: number) => {
      if (Math.hypot(px - x, py - y) > reach) run.push(milli(px), milli(py), milli(pp)); else flush();
    };
    for (let i = 0; i + 2 < s.p.length; i += 3) {
      if (i + 5 < s.p.length) { // points along a long segment too, so a cut can land anywhere on it
        const [ax, ay, ap, bx, by, bp] = [s.p[i], s.p[i + 1], s.p[i + 2], s.p[i + 3], s.p[i + 4], s.p[i + 5]];
        const n = Math.floor(Math.hypot(bx - ax, by - ay) / gap);
        for (let k = 0; k < Math.max(1, n); k++) keep(ax + ((bx - ax) * k) / Math.max(1, n), ay + ((by - ay) * k) / Math.max(1, n), ap + ((bp - ap) * k) / Math.max(1, n));
      } else keep(s.p[i], s.p[i + 1], s.p[i + 2]);
    }
    flush();
  }
  return changed ? out : items;
}

/** The items left after erasing at (x, y); the same array when none was touched, so nothing saves. */
export function eraseAt(items: BoardItem[], x: number, y: number, r: number): BoardItem[] {
  const left = items.filter((s) => s.lk || s.t === "chat" || s.t === "goal" || s.t === "widget" || s.t === "window" || s.t === "auto" || s.t === "notebook" || !hits(s, x, y, r));
  return left.length === items.length ? items : left;
}

/** The items left after rubbing along `way`: only what the rubber came near is looked at point by point. The same array when nothing was touched. */
export function rubAlong(items: BoardItem[], way: [number, number][], r: number, part: boolean): BoardItem[] {
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  for (const [x, y] of way) { x0 = Math.min(x0, x - r); y0 = Math.min(y0, y - r); x1 = Math.max(x1, x + r); y1 = Math.max(y1, y + r); }
  let out: BoardItem[] | null = null, kept = 0; // `kept`: how many are in `out`'s stead so far
  items.forEach((it) => {
    const b = it.t === "stroke" ? strokeBox(it) : null; // anything else is quick to ask, and a turned box reaches further than it says
    let left = [it];
    if (!b || (b[0] <= x1 && b[2] >= x0 && b[1] <= y1 && b[3] >= y0)) for (const [x, y] of way) left = part ? erasePart(left, x, y, r) : eraseAt(left, x, y, r);
    if (!out && left.length === 1 && left[0] === it) return void kept++;
    out ??= items.slice(0, kept);
    out.push(...left);
  });
  return out ?? items;
}

/** Strokes that are another one moved, and how far: what was worked out for the first (its outline) still fits. */
const shifts = new WeakMap<BoardItem, { of: BoardItem; dx: number; dy: number }>();
export const shiftOf = (it: BoardItem | BoardStroke) => shifts.get(it as BoardItem);
/** A line of `w` with the points `to` makes of its own, worked out when first asked for (a save, the rubber, its box): thousands let go of at once would hold a frame up. */
export function lineBy(it: Extract<BoardItem, { t: "stroke" }>, w: number, to: (p: number[]) => number[]): BoardItem {
  const { p: from, ...rest } = it, o = { ...rest, w };
  late.set(o, { from, to });
  return Object.defineProperty(o, "p", LATE) as BoardItem;
}
// One getter for all, and what it needs kept aside: a getter of each line's own would cost undo 340 bytes a line for every step it holds.
const late = new WeakMap<object, number[] | { from: number[]; to: (p: number[]) => number[] }>();
const LATE: PropertyDescriptor = { enumerable: true, configurable: true, get(this: object) { let v = late.get(this)!; if (!Array.isArray(v)) late.set(this, (v = v.to(v.from))); return v; } };
/** The item moved by (dx, dy). */
export function moveItem(it: BoardItem, dx: number, dy: number): BoardItem {
  switch (it.t) {
    case "stroke": {
      const was = shifts.get(it), of = was?.of ?? it, mx = dx + (was?.dx ?? 0), my = dy + (was?.dy ?? 0); // from where it was drawn, so many small moves don't drift
      let p: number[] | undefined;
      const { p: _had, ...rest } = it, to: BoardItem = { ...rest, get p() { return (p ??= strokeTo((of as BoardStroke).p, (x) => x + mx, (_, y) => y + my)); } }; // worked out when first asked for (a save, the rubber): a drag makes one of every line each time the hand moves
      shifts.set(to, { of, dx: mx, dy: my });
      return to;
    }
    case "shape": case "dim": case "ruler": return withPts({ ...it, x1: it.x1 + dx, y1: it.y1 + dy, x2: it.x2 + dx, y2: it.y2 + dy }, (x, y) => [x + dx, y + dy]);
    case "angle": return { ...it, x: it.x + dx, y: it.y + dy, x1: it.x1 + dx, y1: it.y1 + dy, x2: it.x2 + dx, y2: it.y2 + dy };
    default: return { ...it, x: it.x + dx, y: it.y + dy };
  }
}

/** A polyline's or moment's points (`pts`) carried by the same move as its ends; any other item as it is. */
export const withPts = <T extends BoardItem>(it: T, f: (x: number, y: number) => [number, number]): T =>
  it.t === "shape" && it.pts ? { ...it, pts: it.pts.flatMap((v, i, a) => (i % 2 ? [] : f(v, a[i + 1]))) } : it;

/** The item scaled by (sx, sy) about (ox, oy); a text box scales its font and a stroke its width by the mean. */
export function scaleItem(it: BoardItem, sx: number, sy: number, ox: number, oy: number): BoardItem {
  const X = (x: number) => ox + (x - ox) * sx, Y = (y: number) => oy + (y - oy) * sy, m = (Math.abs(sx) + Math.abs(sy)) / 2;
  switch (it.t) {
    case "stroke": return lineBy(it, it.w * m, (p) => strokeTo(p, X, (_, y) => Y(y)));
    case "shape": {
      // a shape keeps its line weight, as the original's (only ink, drawn by hand, grows thicker with it)
      if (!it.rot) return withPts({ ...it, x1: X(it.x1), y1: Y(it.y1), x2: X(it.x2), y2: Y(it.y2), ...(it.cv && sx * sy < 0 ? { cv: [it.cv[0], -it.cv[1]] as [number, number] } : {}) }, (x, y) => [X(x), Y(y)]); // a mirror turns a bend the other way
      // a turned box: its middle moves with the scale; each of its own sides stretches by how much the scale stretches that direction (exact at quarter turns)
      const [c, s] = [Math.cos(it.rot), Math.sin(it.rot)], fx = Math.hypot(sx * c, sy * s), fy = Math.hypot(sx * s, sy * c);
      const [cx, cy, ex, ey] = [X((it.x1 + it.x2) / 2), Y((it.y1 + it.y2) / 2), ((it.x2 - it.x1) / 2) * fx, ((it.y2 - it.y1) / 2) * fy];
      return { ...it, x1: cx - ex, y1: cy - ey, x2: cx + ex, y2: cy + ey };
    }
    case "text": return { ...it, x: X(it.x), y: Y(it.y), size: it.size * m, ...(it.w ? { w: it.w * Math.abs(sx) } : {}) };
    case "math": return { ...it, x: X(it.x), y: Y(it.y), size: it.size * m };
    case "dim": return { ...it, off: it.off * m, x1: X(it.x1), y1: Y(it.y1), x2: X(it.x2), y2: Y(it.y2) };
    case "ruler": return { ...it, x1: X(it.x1), y1: Y(it.y1), x2: X(it.x2), y2: Y(it.y2) };
    case "angle": return { ...it, x: X(it.x), y: Y(it.y), x1: X(it.x1), y1: Y(it.y1), x2: X(it.x2), y2: Y(it.y2) };
    default: {
      if (it.t === "symbol" && it.rot) { // as a turned box shape: the middle moves, each own side stretches as the scale does that way
        const [c, s] = [Math.cos(it.rot), Math.sin(it.rot)], w = it.w * Math.hypot(sx * c, sy * s), h = it.h * Math.hypot(sx * s, sy * c), [cx, cy] = [X(it.x + it.w / 2), Y(it.y + it.h / 2)];
        return { ...it, x: cx - w / 2, y: cy - h / 2, w, h };
      }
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
export const inLasso = (items: BoardItem[], poly: [number, number][]) => {
  if (poly.length < 3) return [];
  const [x0, y0, x1, y1] = poly.reduce((b, [x, y]) => [Math.min(b[0], x), Math.min(b[1], y), Math.max(b[2], x), Math.max(b[3], y)], [Infinity, Infinity, -Infinity, -Infinity]);
  const near = (b: Box) => b[0] <= x1 && b[2] >= x0 && b[1] <= y1 && b[3] >= y0;
  return items.filter((it) => (it.t !== "stroke" || near(strokeBox(it))) && (it.t === "frame" ? samples(it).slice(0, 4).every(([x, y]) => inPolygon(poly, x, y)) : samples(it).some(([x, y]) => inPolygon(poly, x, y))));
};

/** The items a rectangle touches. */
export const inBox = (items: BoardItem[], b: Box) =>
  items.filter((it) => { const q = bounds(it); if (it.t === "frame" || it.t === "image") return q[0] >= b[0] && q[2] <= b[2] && q[1] >= b[1] && q[3] <= b[3]; /* a frame, picture or PDF page only when boxed whole, so a box drawn over one picks what is written on it */ return q[0] <= b[2] && q[2] >= b[0] && q[1] <= b[3] && q[3] >= b[1]; });

const num = (v: unknown) => typeof v === "number" && Number.isFinite(v);
const str = (v: unknown) => typeof v === "string";

/** A widget as it may be stored: a kind and a box. Kept whatever its kind and filter say, so a widget from a newer app (a
 * kind or a filter this one doesn't know) survives this app's saves; it shows "needs a newer app" (chatCards.ts). */
const validWidget = (i: { kind?: unknown; filter?: unknown; x?: unknown; y?: unknown; w?: unknown; h?: unknown }) =>
  str(i.kind) && [i.x, i.y, i.w, i.h].every(num) && (i.w as number) > 0 && (i.h as number) > 0 && (i.filter === undefined || (!!i.filter && typeof i.filter === "object" && !Array.isArray(i.filter)));

/** Whether the canvas can draw what came over the API. */
function drawable(i: any): i is BoardItem {
  if (!i || typeof i !== "object") return false;
  switch (i.t) {
    case "stroke": return str(i.c) && num(i.w) && Array.isArray(i.p) && i.p.length >= 3 && i.p.every(num);
    case "shape": return ["line", "arrow", "rect", "ellipse", "diamond", "poly"].includes(i.k) && str(i.c) && [i.w, i.x1, i.y1, i.x2, i.y2].every(num) && (i.pts === undefined || (Array.isArray(i.pts) && i.pts.length % 2 === 0 && i.pts.every(num))) && (i.cv === undefined || (Array.isArray(i.cv) && i.cv.length === 2 && i.cv.every(num)));
    case "text": return [i.x, i.y, i.size].every(num) && str(i.s) && str(i.c) && (i.w === undefined || (num(i.w) && i.w > 0));
    case "note": return [i.x, i.y, i.w, i.h].every(num) && str(i.s) && str(i.bg);
    case "image": return [i.x, i.y, i.w, i.h].every(num) && str(i.src);
    case "dim": return str(i.c) && [i.w, i.x1, i.y1, i.x2, i.y2, i.off].every(num);
    case "ruler": return str(i.c) && [i.x1, i.y1, i.x2, i.y2].every(num);
    case "angle": return str(i.c) && [i.w, i.x, i.y, i.x1, i.y1, i.x2, i.y2].every(num);
    case "graph": return str(i.c) && [i.x, i.y, i.w, i.h, i.x0, i.x1].every(num) && Array.isArray(i.fns) && i.fns.length > 0 && i.fns.length <= 6 && i.fns.every((f: unknown) => typeof f === "string" && f.length <= 200) && (i.y0 === undefined || num(i.y0)) && (i.y1 === undefined || num(i.y1)) && (i.dim === undefined || i.dim === 3);
    case "math": return str(i.c) && str(i.s) && [i.x, i.y, i.size].every(num);
    case "frame": return [i.x, i.y, i.w, i.h].every(num) && i.w > 0 && i.h > 0 && (i.s === undefined || str(i.s));
    case "symbol": return str(i.c) && SYMBOL_KINDS.includes(i.kind) && [i.x, i.y, i.w, i.h].every(num);
    case "chat": return str(i.chat) && [i.x, i.y, i.w, i.h].every(num) && i.w > 0 && i.h > 0;
    case "goal": return str(i.goal) && [i.x, i.y, i.w, i.h].every(num) && i.w > 0 && i.h > 0;
    case "auto": return str(i.trigger) && [i.x, i.y, i.w, i.h].every(num) && i.w > 0 && i.h > 0 && (i.np === undefined || (!!i.np && typeof i.np === "object" && !Array.isArray(i.np)));
    case "widget": return validWidget(i);
    case "notebook": return str(i.notebook) && [i.x, i.y, i.w, i.h].every(num) && i.w > 0 && i.h > 0;
    case "window": return str(i.tab) && (i.chat === undefined || str(i.chat)) && [i.x, i.y, i.w, i.h].every(num) && i.w > 0 && i.h > 0; // a tab this app can't show says so (chatCards.ts)
    default: return false;
  }
}
/** What came over the API, keeping only items the canvas can draw. */
export const cleanItems = (v: unknown): BoardItem[] => (Array.isArray(v) ? relink(v.filter(drawable)) : []);
/** The rest of it (a newer app's kind of item, or one that makes no sense): kept as it is and sent back with every save, never dropped. */
export const undrawn = (v: unknown): BoardItem[] => (Array.isArray(v) ? v.filter((i) => !drawable(i)) : []);

/** Where the turn handle of a selection box `b` sits at zoom `z`: on a stalk above the middle of its top, as the original's ring. */
/** Where the turn handle sits over selection box `b`: on a stalk, further up after a pen or finger (the original's 28 / 38 px). */
export const turnHandleAt = (b: Box, z: number, coarse = false): [number, number] => [(b[0] + b[2]) / 2, b[1] - (coarse ? 40 : 30) / z];

/** The handle of `b` within r of (x, y): corners 0 top-left, 1 top-right, 2 bottom-right, 3 bottom-left; the middles of the sides 4 top, 5 right, 6 bottom, 7 left (as the original's eight handles); or -1. */
export function cornerAt(b: Box, x: number, y: number, r: number): number {
  const [mx, my] = [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2];
  const c: [number, number][] = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]], [mx, b[1]], [b[2], my], [mx, b[3]], [b[0], my]];
  return c.findIndex(([cx, cy]) => Math.abs(x - cx) <= r && Math.abs(y - cy) <= r);
}

/** Dragging handle `corner` of `b` to (x, y): the scale to apply about the opposite corner (or side), which stays put; a side handle scales one way only. A box never flips or shrinks past 5%. */
export function resizeBy(b: Box, corner: number, x: number, y: number): { sx: number; sy: number; ox: number; oy: number } {
  const k = (to: number, from: number, o: number) => Math.max(0.05, (to - o) / (from - o || 1) || 0.05);
  if (corner >= 4) {
    const across = corner === 5 || corner === 7, ox = corner === 7 ? b[2] : b[0], oy = corner === 4 ? b[3] : b[1];
    return across ? { sx: k(x, corner === 7 ? b[0] : b[2], ox), sy: 1, ox, oy } : { sx: 1, sy: k(y, corner === 4 ? b[1] : b[3], oy), ox, oy };
  }
  const [ox, oy] = [corner === 0 || corner === 3 ? b[2] : b[0], corner < 2 ? b[3] : b[1]];
  const [cx, cy] = [corner === 0 || corner === 3 ? b[0] : b[2], corner < 2 ? b[1] : b[3]];
  return { sx: k(x, cx, ox), sy: k(y, cy, oy), ox, oy };
}

/** The view that fits `items` in a w × h screen with a margin; the origin at 100% when there is nothing. */
export function fitView(items: BoardItem[], w: number, h: number, margin = 40, cap = 1): View {
  const b = unionBox(items);
  if (!b || w <= margin * 2 || h <= margin * 2) return { x: 0, y: 0, z: 1 };
  const z = Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, Math.min((w - margin * 2) / Math.max(1, b[2] - b[0]), (h - margin * 2) / Math.max(1, b[3] - b[1]), cap)));
  return { z, x: (w - (b[2] - b[0]) * z) / 2 - b[0] * z, y: (h - (b[3] - b[1]) * z) / 2 - b[1] * z };
}

/** How far the bars and panels over a board reach in from its edges, in px. */
export interface Clear { l: number; t: number; r: number; b: number }
/** The view that shows all of `items` in what the bars leave free of a `w` by `h` board. */
export function fitClear(items: BoardItem[], w: number, h: number, c: Clear, margin = 24, cap = 1): View {
  if (w - c.l - c.r <= margin * 2 + 60 || h - c.t - c.b <= margin * 2 + 60) return fitView(items, w, h, Math.min(margin, 24), cap); // nothing left between them
  const v = fitView(items, w - c.l - c.r, h - c.t - c.b, margin, cap);
  return { ...v, x: v.x + c.l, y: v.y + c.t };
}

const one = (s: string) => s.replace(/\n/g, " / ");

/** What the words and shapes on a board say, as lines: for a chat that gets the picture too. Strokes are only counted. */
export function itemsText(items: BoardItem[], units: Units = PX): string {
  const r = (b: Box) => `${Math.round(b[0])},${Math.round(b[1])}`;
  const lines: string[] = [];
  let strokes = 0;
  items.forEach((it) => {
    if (it.t === "stroke") strokes++;
    else if (it.t === "note") lines.push(`- note at ${r(bounds(it))}: ${one(it.s)}`);
    else if (it.t === "text") lines.push(`- text at ${r(bounds(it))}: ${one(it.s)}`);
    else if (it.t === "shape") lines.push(it.k === "arrow" || it.k === "line" ? `- ${it.k} from ${Math.round(it.x1)},${Math.round(it.y1)} to ${Math.round(it.x2)},${Math.round(it.y2)}` : `- ${it.k} at ${r(bounds(it))}`);
    else if (it.t === "dim") lines.push(`- dimension ${it.s || fmtLen(Math.hypot(it.x2 - it.x1, it.y2 - it.y1), units)} from ${Math.round(it.x1)},${Math.round(it.y1)} to ${Math.round(it.x2)},${Math.round(it.y2)}`);
    else if (it.t === "ruler") lines.push(`- ruler ${fmtLen(Math.hypot(it.x2 - it.x1, it.y2 - it.y1), units)} at ${r(bounds(it))}`);
    else if (it.t === "angle") lines.push(`- angle ${angleDeg([it.x, it.y], [it.x1, it.y1], [it.x2, it.y2]).toFixed(1)}° at ${Math.round(it.x)},${Math.round(it.y)}`);
    else if (it.t === "graph") lines.push(`- ${it.dim === 3 ? "3D " : ""}graph of ${it.fns.map((f) => `${it.dim === 3 ? "z" : "y"} = ${f}`).join("; ")} over x ${it.x0} to ${it.x1}${it.y0 !== undefined ? `, y ${it.y0} to ${it.y1}` : ""} at ${r(bounds(it))}`);
    else if (it.t === "math") lines.push(`- maths at ${r(bounds(it))}: ${one(it.s)}`);
    else if (it.t === "symbol") lines.push(`- ${it.kind} symbol at ${r(bounds(it))}${it.s ? `: ${one(it.s)}` : ""}`);
    else if (it.t === "chat") lines.push(`- chat card at ${r(bounds(it))}`); // never its words: whoever gets this may not be the chat's owner
    else if (it.t === "auto") lines.push(`- automation frame at ${r(bounds(it))}`); // nor what an automation does
    else if (it.t === "goal") lines.push(`- goal frame at ${r(bounds(it))}`); // nor a goal's: its name and work are the owner's
    else if (it.t === "widget") lines.push(`- widget at ${r(bounds(it))}`); // nor what a widget lists: the owner's chats
    else if (it.t === "notebook") lines.push(`- meeting notebook at ${r(bounds(it))}`); // nor what was said in it
    else if (it.t === "window") lines.push(`- window at ${r(bounds(it))}`); // nor which tab: a file's path, a chat's terminal
    else lines.push(`- picture at ${r(bounds(it))}`);
  });
  if (strokes) lines.push(`- ${strokes} pen stroke${strokes === 1 ? "" : "s"}`);
  return lines.join("\n");
}

/** Whether pasted or dropped text is a Mermaid flowchart. */
export const isFlowchart = (s: string) => /^\s*(flowchart|graph)\s+(TD|TB|BT|LR|RL)\b/i.test(s);

// ---------------------------------------------------------------- connectors

const eq = (a: number, b: number) => Math.abs(a - b) < 1e-6;

/** Items a connector can attach to: closed shapes, words, notes and pictures, not strokes or lines. */
export const bindable = (it: BoardItem): boolean =>
  it.t === "note" || it.t === "text" || it.t === "image" || it.t === "chat" || it.t === "auto" || it.t === "notebook" || it.t === "graph" || it.t === "math" || it.t === "symbol" || (it.t === "shape" && it.k !== "line" && it.k !== "arrow");

/** The box an item's outline runs along: a shape without its line width. */
const geom = (it: BoardItem): Box => it.t === "shape" ? [Math.min(it.x1, it.x2), Math.min(it.y1, it.y2), Math.max(it.x1, it.x2), Math.max(it.y1, it.y2)] : it.t === "symbol" ? [it.x, it.y, it.x + it.w, it.y + it.h] : bounds(it);
const centre = (b: Box): [number, number] => [(b[0] + b[2]) / 2, (b[1] + b[3]) / 2];

/** `f` worked in a turned shape's own (unturned) box: the target turned back about its middle, the answer turned forward. */
function unturned(it: BoardItem, tx: number, ty: number, f: (tx: number, ty: number) => [number, number]): [number, number] {
  const rot = turnOf(it);
  if (!rot) return f(tx, ty);
  const [cx, cy] = centre(geom(it)), [c, s] = [Math.cos(rot), Math.sin(rot)];
  const [lx, ly] = f(cx + (tx - cx) * c + (ty - cy) * s, cy - (tx - cx) * s + (ty - cy) * c);
  return [cx + (lx - cx) * c - (ly - cy) * s, cy + (lx - cx) * s + (ly - cy) * c];
}

/** Where a line from the middle of `it` toward (tx, ty) leaves it: its outline for an ellipse or diamond, its box otherwise (turned with the shape). */
export const edgePoint = (it: BoardItem, tx: number, ty: number) => unturned(it, tx, ty, (x, y) => edgeOfBox(it, x, y));
function edgeOfBox(it: BoardItem, tx: number, ty: number): [number, number] {
  const b = geom(it), [cx, cy] = centre(b), [hw, hh] = [Math.max((b[2] - b[0]) / 2, 0.01), Math.max((b[3] - b[1]) / 2, 0.01)];
  const [dx, dy] = [tx - cx, ty - cy];
  if (!dx && !dy) return [cx, cy];
  const k = it.t === "shape" && it.k === "ellipse" ? 1 / Math.hypot(dx / hw, dy / hh)
    : it.t === "shape" && it.k === "diamond" ? 1 / (Math.abs(dx) / hw + Math.abs(dy) / hh)
    : Math.min(hw / Math.max(Math.abs(dx), 1e-9), hh / Math.max(Math.abs(dy), 1e-9));
  return [cx + dx * k, cy + dy * k];
}

/** A connector's route as x, y pairs: straight, or with right angles through the middle. */
export function connectorPath(s: BoardShape): number[] {
  if (s.pts && s.pts.length >= 4) return s.pts;
  if (s.r !== "elbow" && s.cv) { // bent: the original's quadratic through the bend point, as 24 steps
    const [mx, my] = bendPoint(s), [cx, cy] = [2 * mx - (s.x1 + s.x2) / 2, 2 * my - (s.y1 + s.y2) / 2], out: number[] = [];
    for (let i = 0; i <= 24; i++) { const t = i / 24, u = 1 - t; out.push(u * u * s.x1 + 2 * u * t * cx + t * t * s.x2, u * u * s.y1 + 2 * u * t * cy + t * t * s.y2); }
    return out;
  }
  if (s.r !== "elbow") return [s.x1, s.y1, s.x2, s.y2];
  return Math.abs(s.x2 - s.x1) >= Math.abs(s.y2 - s.y1)
    ? [s.x1, s.y1, (s.x1 + s.x2) / 2, s.y1, (s.x1 + s.x2) / 2, s.y2, s.x2, s.y2]
    : [s.x1, s.y1, s.x1, (s.y1 + s.y2) / 2, s.x2, (s.y1 + s.y2) / 2, s.x2, s.y2];
}

/** A straight line's bend handle: the middle of the curve (of the chord when unbent). */
export function bendPoint(s: BoardShape): [number, number] {
  const [u, v] = s.cv ?? [0.5, 0], [dx, dy] = [s.x2 - s.x1, s.y2 - s.y1];
  return [s.x1 + u * dx - v * dy, s.y1 + u * dy + v * dx];
}

/** The bend that puts a line's middle at (x, y), as the original's handle: none when within `tol` of the chord's middle, so dragging back straightens it. */
export function bendTo(s: BoardShape, x: number, y: number, tol: number): [number, number] | undefined {
  const [dx, dy] = [s.x2 - s.x1, s.y2 - s.y1], l2 = dx * dx + dy * dy;
  if (!l2) return s.cv;
  const [mx, my] = [x - s.x1, y - s.y1], u = (mx * dx + my * dy) / l2, v = (-mx * dy + my * dx) / l2, l = Math.sqrt(l2);
  if (Math.abs(v) * l < tol && Math.abs(u - 0.5) * l < tol * 2) return undefined;
  return [Math.round(u * 1e4) / 1e4, Math.round(v * 1e4) / 1e4];
}

/** Where an elbow leaves `it` toward the other end: the middle of the side that faces it. */
const sidePoint = (it: BoardItem, tx: number, ty: number) => unturned(it, tx, ty, (tx, ty) => {
  const b = geom(it), [cx, cy] = centre(b);
  return Math.abs(tx - cx) >= Math.abs(ty - cy) ? [tx > cx ? b[2] : b[0], cy] : [cx, ty > cy ? b[3] : b[1]];
});

/**
 * Every attached connector with its ends back on the items they follow. A
 * connector whose item is gone lets go of that end and stays where it was.
 * The same array when nothing moved, so nothing saves.
 */
export function relink(items: BoardItem[]): BoardItem[] {
  const unsized = (it?: BoardItem) => { const tex = it && (it.t === "math" ? it : it.t === "text" ? inlineTex(it) : null); return !!tex && !mathSizes.has(mathKey(tex)); }; // maths not typeset yet (a board just opened): what is tied to it stays where it was left, as its size is a guess
  let ids: Map<string, BoardItem> | null = null;
  let out = items;
  items.forEach((it, i) => {
    if (it.t === "dim" && (it.ar || it.br)) { // a dimension's attached ends sit where they were on what they measure
      ids ??= new Map(items.flatMap((x) => ("id" in x && x.id ? [[x.id, x] as const] : [])));
      const n = { ...it }, A = it.ar && ids.get(it.ar[0]), B = it.br && ids.get(it.br[0]);
      if (it.ar && !A) delete n.ar;
      if (it.br && !B) delete n.br;
      if (A && !unsized(A)) [n.x1, n.y1] = placeOn(A, it.ar![1], it.ar![2]);
      if (B && !unsized(B)) [n.x2, n.y2] = placeOn(B, it.br![1], it.br![2]);
      if (n.ar !== it.ar || n.br !== it.br || !eq(n.x1, it.x1) || !eq(n.y1, it.y1) || !eq(n.x2, it.x2) || !eq(n.y2, it.y2)) {
        if (out === items) out = [...items];
        out[i] = n;
      }
      return;
    }
    if (it.t !== "shape" || !(it.a || it.b)) return;
    ids ??= new Map(items.flatMap((x) => ("id" in x && x.id ? [[x.id, x] as const] : [])));
    let A = it.a ? ids.get(it.a) : undefined, B = it.b ? ids.get(it.b) : undefined;
    const n: BoardShape = { ...it };
    if (it.a && !A) { delete n.a; delete n.af; }
    if (it.b && !B) { delete n.b; delete n.bf; }
    if (unsized(A) || unsized(B)) A = B = undefined;
    const [ca, cb] = [A ? centre(geom(A)) : [it.x1, it.y1], B ? centre(geom(B)) : [it.x2, it.y2]];
    const at = it.r === "elbow" ? sidePoint : edgePoint, p = it.pts, L = p ? p.length : 0;
    // a polyline or moment leaves each end toward its next point; a wire sits on the terminal it was tied to
    const pin = (X: BoardItem, key: string | undefined) => (X.t === "symbol" && key ? pinsOf(X).find((q) => q.k === key) : undefined);
    const pa = A && pin(A, it.ap), pb = B && pin(B, it.bp);
    if (A) [n.x1, n.y1] = pa ? [pa.x, pa.y] : it.af ? placeOn(A, ...it.af) : p && L >= 4 ? edgePoint(A, p[2]!, p[3]!) : at(A, cb[0], cb[1]);
    if (B) [n.x2, n.y2] = pb ? [pb.x, pb.y] : it.bf ? placeOn(B, ...it.bf) : p && L >= 4 ? edgePoint(B, p[L - 4]!, p[L - 3]!) : at(B, ca[0], ca[1]);
    if (p && (A || B)) { n.pts = [...p]; if (A) [n.pts[0], n.pts[1]] = [n.x1, n.y1]; if (B) [n.pts[L - 2], n.pts[L - 1]] = [n.x2, n.y2]; }
    if (n.a !== it.a || n.b !== it.b || !eq(n.x1, it.x1) || !eq(n.y1, it.y1) || !eq(n.x2, it.x2) || !eq(n.y2, it.y2)) {
      if (out === items) out = [...items];
      out[i] = n;
    }
  });
  return out;
}

/** The point at fractions (fx, fy) of an item's unturned box, turned with it. */
export const placeOn = (it: BoardItem, fx: number, fy: number): [number, number] => {
  const g = geom(it), [cx, cy] = centre(g), [x, y] = [g[0] + fx * (g[2] - g[0]), g[1] + fy * (g[3] - g[1])];
  const rot = turnOf(it);
  if (!rot) return [x, y];
  const [c, s] = [Math.cos(rot), Math.sin(rot)];
  return [cx + (x - cx) * c - (y - cy) * s, cy + (x - cx) * s + (y - cy) * c];
};
/** Where (x, y) is on an item's unturned box, as fractions: what `placeOn` takes back. */
const fractionOn = (it: BoardItem, x: number, y: number): [number, number] => {
  const g = geom(it), [cx, cy] = centre(g);
  const rot = turnOf(it);
  if (rot) { const [c, s] = [Math.cos(rot), Math.sin(rot)]; [x, y] = [cx + (x - cx) * c + (y - cy) * s, cy - (x - cx) * s + (y - cy) * c]; }
  return [(x - g[0]) / (g[2] - g[0] || 1), (y - g[1]) / (g[3] - g[1] || 1)];
};

/**
 * Dimension `i` with each end attached to the topmost item it lands on (within `tol`; ink and other dimensions are not
 * attached to, as in the original), so it follows that item. Those items get an `id`. The same array when neither end lands.
 */
export function attachDim(items: BoardItem[], i: number, tol: number): BoardItem[] {
  const d = items[i];
  if (d?.t !== "dim") return items;
  const taken = idsOf(items), out = [...items];
  const land = (x: number, y: number): [string, number, number] | undefined => {
    for (let j = out.length - 1; j >= 0; j--) {
      const it = out[j];
      if (j === i || it.t === "stroke" || it.t === "dim" || it.t === "frame" || it.lk || !(hits(it, x, y, tol) || within(it, x, y, tol))) continue;
      if (!("id" in it && it.id)) { const id = newId(taken); taken.add(id); out[j] = { ...it, id } as BoardItem; }
      return [(out[j] as { id: string }).id, ...fractionOn(out[j], x, y)];
    }
  };
  const [ar, br] = [land(d.x1, d.y1), land(d.x2, d.y2)];
  if (!ar && !br) return items;
  out[i] = { ...d, ...(ar ? { ar } : {}), ...(br ? { br } : {}) };
  return out;
}

/** A flat polygon's area (x, y pairs), by the shoelace formula. */
export function polyArea(p: number[]): number {
  let a = 0;
  for (let i = 0; i + 1 < p.length; i += 2) { const j = (i + 2) % p.length; a += p[i] * p[j + 1] - p[j] * p[i + 1]; }
  return Math.abs(a) / 2;
}
/** A path's length (x, y pairs). */
export const pathLen = (p: number[]) => { let l = 0; for (let i = 2; i + 1 < p.length; i += 2) l += Math.hypot(p[i] - p[i - 2], p[i + 1] - p[i - 1]); return l; };
/** An area in the board's unit, squared: "12.50 cm²". */
export const fmtArea = (a: number, u: Units) => `${(a * u.scale * u.scale).toFixed(PREC[u.unit])} ${u.unit}²`;

const newId = (taken: Set<string>) => {
  for (;;) { const id = Math.random().toString(36).slice(2, 8); if (!taken.has(id)) return id; }
};
const idsOf = (items: BoardItem[]) => new Set(items.flatMap((x) => ("id" in x && x.id ? [x.id] : [])));

/**
 * Item `i` (a line or arrow) attached at each end to the topmost item the end
 * lands on, within `tol`; those items get an `id` if they have none. The same array when neither end lands.
 */
export function bindEnds(items: BoardItem[], i: number, tol: number): BoardItem[] {
  const s = items[i];
  if (s?.t !== "shape" || (s.k !== "line" && s.k !== "arrow")) return items;
  const taken = idsOf(items), out = [...items];
  const land = (x: number, y: number): string | undefined => {
    for (let j = out.length - 1; j >= 0; j--) {
      const it = out[j];
      if (j === i || !bindable(it) || !within(it, x, y, tol)) continue;
      if (!("id" in it && it.id)) { const id = newId(taken); taken.add(id); out[j] = { ...it, id } as BoardItem; }
      return (out[j] as { id: string }).id;
    }
  };
  const [a, b] = [land(s.x1, s.y1), land(s.x2, s.y2)];
  if (!a && !b) return items;
  // a wire on a part keeps to the terminal nearest where it ended
  const near = (id: string | undefined, x: number, y: number) => {
    const X = id && out.find((it) => (it as { id?: string }).id === id);
    if (!isWire(s) || !X || X.t !== "symbol") return undefined;
    return pinsOf(X).reduce((m, q) => (Math.hypot(q.x - x, q.y - y) < Math.hypot(m.x - x, m.y - y) ? q : m)).k;
  };
  const [ap, bp] = [near(a, s.x1, s.y1), near(b, s.x2, s.y2)];
  // an end put on the edge (a snap caught it there) stays at that place, as the original's; one inside faces the other end
  const held = (id: string | undefined, x: number, y: number): [number, number] | undefined => {
    const X = !s.r && id ? out.find((it) => (it as { id?: string }).id === id) : undefined;
    if (!X) return undefined;
    const [ex, ey] = edgePoint(X, x, y);
    const f = fractionOn(X, x, y);
    return Math.hypot(ex - x, ey - y) < 0.5 && Math.hypot(f[0] - 0.5, f[1] - 0.5) > 0.01 ? f : undefined; // (its middle is no edge)
  };
  const [af, bf] = [held(a, s.x1, s.y1), held(b, s.x2, s.y2)];
  const { af: _a, bf: _b, ...rest } = s;
  out[i] = { ...rest, ...(a ? { a } : {}), ...(b ? { b } : {}), ...(ap ? { ap } : {}), ...(bp ? { bp } : {}), ...(af ? { af } : {}), ...(bf ? { bf } : {}) };
  return relink(out);
}

/** `items` with item `i` given an id if it has none, and that id. */
export function ensureId(items: BoardItem[], i: number): [BoardItem[], string] {
  const it = items[i] as BoardItem & { id?: string };
  if (it.id) return [items, it.id];
  const id = newId(idsOf(items)), out = [...items];
  out[i] = { ...it, id } as BoardItem;
  return [out, id];
}

/** Copies of `items` with fresh ids, no longer owned by a notebook; a connector keeps the ends that are among the copies and lets go of the rest. */
export function cloneItems(items: BoardItem[], all: BoardItem[]): BoardItem[] {
  const taken = idsOf(all), map = new Map<string, string>(), groups = new Map<string, string>();
  for (const it of items) if ("id" in it && it.id) { const id = newId(taken); taken.add(id); map.set(it.id, id); }
  return items.map((it) => {
    const c = { ...it } as BoardItem & { id?: string };
    if (c.id) c.id = map.get(c.id);
    delete (c as { nb?: string }).nb; // a copy of a notebook's line or photo is the user's own: the notebook's redraw leaves it be
    if (c.g) { if (!groups.has(c.g)) groups.set(c.g, newId(taken)); c.g = groups.get(c.g); } // a copy of a group is a group of its own
    if (c.t === "shape") {
      if (c.a) { const m = map.get(c.a); if (m) c.a = m; else delete c.a; }
      if (c.b) { const m = map.get(c.b); if (m) c.b = m; else delete c.b; }
    }
    return c;
  });
}

/** Where the label of a labelled item sits: the middle of a connector's route, else the item's centre. */
export function labelPoint(it: BoardShape): [number, number] {
  if (it.k !== "line" && it.k !== "arrow") return centre(geom(it));
  const p = connectorPath(it), k = ((p.length / 2 - 2) / 2) | 0; // the middle segment
  return [(p[2 * k] + p[2 * k + 2]) / 2, (p[2 * k + 1] + p[2 * k + 3]) / 2];
}

/**
 * Shift and Alt while drawing, as the original has them: Shift keeps a line to 15 degree steps and a box square;
 * Alt draws a box out from its centre. Answers the drag's start and end to draw with.
 */
export function constrainDrag(from: [number, number], to: [number, number], line: boolean, shift: boolean, alt: boolean): [[number, number], [number, number]] {
  let [dx, dy] = [to[0] - from[0], to[1] - from[1]];
  if (shift && line) {
    const a = Math.round(Math.atan2(dy, dx) / (Math.PI / 12)) * (Math.PI / 12), len = Math.hypot(dx, dy);
    [dx, dy] = [Math.cos(a) * len, Math.sin(a) * len];
  } else if (shift) {
    const m = Math.max(Math.abs(dx), Math.abs(dy));
    [dx, dy] = [Math.sign(dx || 1) * m, Math.sign(dy || 1) * m];
  }
  const end: [number, number] = [from[0] + dx, from[1] + dy];
  return alt && !line ? [[from[0] - dx, from[1] - dy], end] : [from, end];
}

/** A wire: a plain line with right-angled corners (the symbol tool's Wire). */
export const isWire = (it: BoardItem): it is BoardShape => it.t === "shape" && it.k === "line" && it.r === "elbow";

/**
 * Where a junction dot goes, as the original's symbols.js draws them: where three or more conductors meet. A wire end
 * counts one, a part's terminal that a wire is tied to counts one more (its lead), and a wire ending on the middle of
 * another counts two (that one runs on both ways).
 */
export function junctions(items: BoardItem[]): [number, number][] {
  const wires = items.filter(isWire);
  if (!wires.length) return [];
  const terms = items.flatMap((it) => (it.t === "symbol" ? pinsOf(it) : []));
  const ends = wires.flatMap((w) => [{ w, x: w.x1, y: w.y1 }, { w, x: w.x2, y: w.y2 }]);
  const near = (ax: number, ay: number, bx: number, by: number) => Math.abs(ax - bx) < 0.75 && Math.abs(ay - by) < 0.75;
  const out = new Map<string, [number, number]>();
  for (const e of ends) { // as the original's: each wire end, the other ends and every terminal on it, and a wire it lands on the middle of counts two
    let n = 1;
    for (const o of ends) if (o !== e && near(o.x, o.y, e.x, e.y)) n++;
    for (const t of terms) if (near(t.x, t.y, e.x, e.y)) n++;
    for (const v of wires) {
      if (v === e.w || Math.hypot(e.x - v.x1, e.y - v.y1) < 1 || Math.hypot(e.x - v.x2, e.y - v.y2) < 1) continue;
      const p = connectorPath(v);
      for (let i = 0; i + 3 < p.length; i += 2) if (distToSegment(e.x, e.y, p[i]!, p[i + 1]!, p[i + 2]!, p[i + 3]!) < 1) { n += 2; break; }
    }
    if (n >= 3) out.set(`${Math.round(e.x)},${Math.round(e.y)}`, [e.x, e.y]);
  }
  return [...out.values()];
}


const ITEM_NAMES: Record<string, string> = { stroke: "drawing", shape: "shape", text: "text", note: "sticky note", image: "picture", chat: "chat card", goal: "goal card", auto: "automation", widget: "widget", window: "window", notebook: "notebook", frame: "frame", graph: "graph", math: "formula", symbol: "symbol", dim: "dimension", ruler: "ruler", angle: "angle" };
/** What a screen reader hears for an item picked with . or , : its kind, and its words when it has some. */
export function itemWords(it: { t: string; s?: unknown; title?: unknown; kind?: unknown; k?: unknown }, chatTitle?: string): string {
  const name = (it.t === "shape" && typeof it.k === "string" ? it.k : ITEM_NAMES[it.t]) ?? "item";
  const words = [chatTitle, it.title, it.s, it.t === "widget" ? it.kind : undefined].find((w): w is string => typeof w === "string" && w.trim() !== "");
  return words ? `${name}: ${cut(words.trim().replace(/\s+/g, " "), 80)}` : name;
}
