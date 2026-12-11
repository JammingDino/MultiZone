/**
 * Ink quality for boards (Workings phase 2.1, ported from Workings'
 * freehand.js and recognize.js): a live low-pass on the pen, pressure curves,
 * recognising a held stroke as a line, arrow, rectangle or ellipse, and
 * telling a scribble from a stroke. Flat point lists are [x, y, pressure, …]
 * unless named `xy`, which are [x, y, …].
 */
import type { BoardShape } from "./types.ts";

/** How much of the way a new sample pulls the line: lower is steadier, higher keeps up with the nib. */
export const STREAMLINE = 0.42;

/** Append the smoothed form of `raw`'s last sample to `sm`; each output depends only on the previous one, so a stroke in progress is never refiltered. */
export function smoothStep(raw: number[], sm: number[], amount = STREAMLINE): void {
  const i = raw.length - 3, n = sm.length;
  if (!n) { sm.push(raw[i], raw[i + 1], raw[i + 2]); return; }
  sm.push(
    sm[n - 3] + (raw[i] - sm[n - 3]) * (1 - amount),
    sm[n - 2] + (raw[i + 1] - sm[n - 2]) * (1 - amount),
    sm[n - 1] + (raw[i + 2] - sm[n - 1]) * 0.5,
  );
}

/** How hard the live low-pass pulls for the Smoothing setting (0 to 1) and the pen's speed (screen px between samples): a slow pen, where a shaky hand shows, is smoothed most; a quick one keeps up with the nib. As in the original app. */
export const liveAmount = (smooth: number, speed: number) =>
  smooth <= 0 ? STREAMLINE : STREAMLINE + (0.9 - STREAMLINE) * Math.min(1, smooth) * Math.min(1, Math.max(0.15, 1 - speed / 10));

/** The radius, in screen px, a finished stroke is steadied over for the Smoothing setting `smooth` (0 to 1); as in the original app. */
export const relaxPx = (smooth: number) => 1.5 + Math.min(1, Math.max(0, smooth)) * 24;

/**
 * A finished stroke, steadied (the original app's `relax`): the pointer's own last position is added (the live low-pass lags
 * it, leaving a gap at the end), then each point becomes a gaussian average of the points within `radius` (board units) of
 * it along the line. The window shrinks toward the ends so the stroke starts and stops where the pen did, and it never
 * reaches past a sharp corner, so a 4 or a 7 keeps its points while the wobble between them goes. A mouse's whole-pixel
 * steps, which show as wobble once zoomed in, go with it. Pressure is left as it was.
 */
export function settle(p: number[], rawEnd: number[] | undefined, radius: number): number[] {
  const q = p.slice();
  if (rawEnd && q.length >= 3 && Math.hypot(rawEnd[0] - q[q.length - 3], rawEnd[1] - q[q.length - 2]) > 0.05) q.push(rawEnd[0], rawEnd[1], rawEnd[2]);
  const n = q.length / 3;
  if (n < 5 || !(radius > 0)) return q;
  const along = new Float64Array(n);
  for (let i = 1; i < n; i++) along[i] = along[i - 1] + Math.hypot(q[i * 3] - q[i * 3 - 3], q[i * 3 + 1] - q[i * 3 - 2]);
  const total = along[n - 1], span = Math.max(radius * 1.5, 1e-9), corner = new Uint8Array(n);
  for (let i = 1, a = 0, b = 0; i < n - 1; i++) { // where the line turns hard over about a radius either side
    while (a < i && along[i] - along[a] > span) a++;
    while (b < n - 1 && along[b] - along[i] < span) b++;
    const ax = q[i * 3] - q[a * 3], ay = q[i * 3 + 1] - q[a * 3 + 1], bx = q[b * 3] - q[i * 3], by = q[b * 3 + 1] - q[i * 3 + 1];
    const la = Math.hypot(ax, ay), lb = Math.hypot(bx, by);
    if (la > span * 0.5 && lb > span * 0.5 && (ax * bx + ay * by) / (la * lb) < 0.35) corner[i] = 1; // turned more than ~70 degrees
  }
  const out = q.slice(), sig = radius / 2.5;
  for (let i = 1; i < n - 1; i++) {
    if (corner[i]) continue;
    const r = Math.min(radius, along[i], total - along[i]);
    if (r <= 0) continue;
    let sx = 0, sy = 0, sw = 0;
    for (let j = i; j >= 0 && along[i] - along[j] <= r; j--) {
      if (j !== i && corner[j]) break;
      const d = (along[i] - along[j]) / sig, w = Math.exp(-0.5 * d * d);
      sx += q[j * 3] * w; sy += q[j * 3 + 1] * w; sw += w;
    }
    for (let j = i + 1; j < n && along[j] - along[i] <= r; j++) {
      if (corner[j]) break;
      const d = (along[j] - along[i]) / sig, w = Math.exp(-0.5 * d * d);
      sx += q[j * 3] * w; sy += q[j * 3 + 1] * w; sw += w;
    }
    out[i * 3] = Math.round((sx / sw) * 1000) / 1000;
    out[i * 3 + 1] = Math.round((sy / sw) * 1000) / 1000;
  }
  return out;
}

export type Pressure = "light" | "normal" | "firm";
export const PRESSURES: Pressure[] = ["light", "normal", "firm"];
/** A pen's raw pressure (0–1) shaped by the hand: a light hand is boosted, a heavy one needs more push to widen. */
export const pressureCurve = (p: number, feel: Pressure) => Math.pow(Math.min(1, Math.max(0, p)), feel === "light" ? 0.6 : feel === "firm" ? 1.6 : 1);

const dist = (ax: number, ay: number, bx: number, by: number) => Math.hypot(ax - bx, ay - by);

function pathLength(xy: number[]): number {
  let l = 0;
  for (let i = 2; i < xy.length; i += 2) l += dist(xy[i - 2], xy[i - 1], xy[i], xy[i + 1]);
  return l;
}

/** The pressure out: [x, y, p, …] → [x, y, …]. */
export const xyOf = (pts: number[]): number[] => {
  const o: number[] = [];
  for (let i = 0; i + 2 < pts.length; i += 3) o.push(pts[i], pts[i + 1]);
  return o;
};

/** Douglas-Peucker: the fewest points that stay within `tol` of the line. */
export function simplify(xy: number[], tol: number): number[] {
  const n = xy.length / 2;
  if (n < 3) return xy.slice();
  const keep = new Uint8Array(n);
  keep[0] = keep[n - 1] = 1;
  const stack: [number, number][] = [[0, n - 1]];
  while (stack.length) {
    const [a, b] = stack.pop()!;
    let far = -1, fd = tol;
    const [ax, ay, bx, by] = [xy[a * 2], xy[a * 2 + 1], xy[b * 2], xy[b * 2 + 1]];
    const len2 = (bx - ax) ** 2 + (by - ay) ** 2;
    for (let i = a + 1; i < b; i++) {
      const t = len2 ? Math.max(0, Math.min(1, ((xy[i * 2] - ax) * (bx - ax) + (xy[i * 2 + 1] - ay) * (by - ay)) / len2)) : 0;
      const d = dist(xy[i * 2], xy[i * 2 + 1], ax + t * (bx - ax), ay + t * (by - ay));
      if (d > fd) { fd = d; far = i; }
    }
    if (far > 0) { keep[far] = 1; stack.push([a, far], [far, b]); }
  }
  const out: number[] = [];
  for (let i = 0; i < n; i++) if (keep[i]) out.push(xy[i * 2], xy[i * 2 + 1]);
  return out;
}

const box = (xy: number[]) => {
  let [x, y, x2, y2] = [Infinity, Infinity, -Infinity, -Infinity];
  for (let i = 0; i < xy.length; i += 2) { x = Math.min(x, xy[i]); y = Math.min(y, xy[i + 1]); x2 = Math.max(x2, xy[i]); y2 = Math.max(y2, xy[i + 1]); }
  return { x, y, x2, y2, w: x2 - x, h: y2 - y };
};

const shoelace = (p: number[]) => {
  let a = 0;
  for (let i = 0, j = p.length - 2; i < p.length; j = i, i += 2) a += p[j] * p[i + 1] - p[i] * p[j + 1];
  return Math.abs(a) / 2;
};

/** Pull a segment's end onto 0 or 45 or 90 degrees when it is already within `deg` of one. */
export function snapAngle(x1: number, y1: number, x2: number, y2: number, deg: number): [number, number] {
  const len = Math.hypot(x2 - x1, y2 - y1);
  let a = Math.atan2(y2 - y1, x2 - x1);
  const snapped = Math.round(a / (Math.PI / 4)) * (Math.PI / 4);
  if (Math.abs(a - snapped) < (deg * Math.PI) / 180) a = snapped;
  return [x1 + Math.cos(a) * len, y1 + Math.sin(a) * len];
}

type Snap = Pick<BoardShape, "k" | "x1" | "y1" | "x2" | "y2" | "n">;

/** An arrow is a long shaft with a short barb or two doubling back at its end. */
function detectArrow(p: number[], len: number): Snap | null {
  const s = simplify(p, Math.max(len * 0.03, 4));
  const n = s.length / 2;
  if (n < 3 || n > 6) return null;
  let shaftEnd = -1;
  for (let i = 1; i < n - 1; i++) {
    if (dist(s[i * 2], s[i * 2 + 1], s[i * 2 + 2], s[i * 2 + 3]) < len * 0.3) { shaftEnd = i; break; }
  }
  if (shaftEnd < 1) return null;
  const [x1, y1, x2, y2] = [s[0], s[1], s[shaftEnd * 2], s[shaftEnd * 2 + 1]];
  if (dist(x1, y1, x2, y2) < len * 0.45) return null;
  const sa = Math.atan2(y2 - y1, x2 - x1);
  // The first barb must fold back toward the shaft; the legs after it return to the tip, so only this one is judged.
  const ba = Math.atan2(s[shaftEnd * 2 + 3] - s[shaftEnd * 2 + 1], s[shaftEnd * 2 + 2] - s[shaftEnd * 2]);
  let d = Math.abs(sa - ba);
  if (d > Math.PI) d = Math.PI * 2 - d;
  if (d < Math.PI * 0.45) return null; // still heading forward: not a barb
  const [ex, ey] = snapAngle(x1, y1, x2, y2, 5);
  return { k: "arrow", x1, y1, x2: ex, y2: ey };
}

/** Which clean shape a stroke (x, y, pressure triples) was reaching for, or null. */
export function recognise(raw: number[]): Snap | null {
  const p = xyOf(raw);
  if (p.length < 6) return null;
  const b = box(p), diag = Math.hypot(b.w, b.h), len = pathLength(p);
  if (diag < 12 || len < 20) return null;
  const gap = dist(p[0], p[1], p[p.length - 2], p[p.length - 1]);
  const closed = gap < Math.max(diag * 0.28, 18) && len > diag * 1.6;
  if (!closed) {
    const straight = diag / len;
    if (straight > 0.9) {
      const [x2, y2] = snapAngle(p[0], p[1], p[p.length - 2], p[p.length - 1], 5);
      return { k: "line", x1: p[0], y1: p[1], x2, y2 };
    }
    const arrow = detectArrow(p, len);
    if (arrow) return arrow;
    if (straight > 0.8) {
      const [x2, y2] = snapAngle(p[0], p[1], p[p.length - 2], p[p.length - 1], 5);
      return { k: "line", x1: p[0], y1: p[1], x2, y2 };
    }
    return null;
  }
  const area = shoelace(p);
  const circularity = (4 * Math.PI * area) / (len * len); // 1 is a perfect circle
  const fill = area / (b.w * b.h || 1); // 0.785 a circle, 1 a square
  const tol = Math.max(diag * 0.055, 4);
  let s = simplify(p, tol);
  if (s.length >= 4 && dist(s[0], s[1], s[s.length - 2], s[s.length - 1]) < tol * 1.5) s = s.slice(0, -2);
  const corners = s.length / 2;
  const boxed = (k: "rect" | "ellipse" | "diamond" | "poly"): Snap => ({ k, x1: b.x, y1: b.y, x2: b.x2, y2: b.y2, ...(k === "poly" ? { n: 3 } : {}) });
  if (circularity > 0.74 && fill > 0.62 && fill < 0.92 && corners > 4) return boxed("ellipse");
  if (corners === 3 && fill > 0.34 && fill < 0.68) return boxed("poly"); // a triangle, as the original's recognise.js
  if (corners === 4) {
    // a diamond: its corners sit near the middles of the box's sides
    const [cx, cy] = [(b.x + b.x2) / 2, (b.y + b.y2) / 2];
    let mids = 0;
    for (let i = 0; i < 8; i += 2) {
      const nearV = Math.abs(s[i] - cx) < b.w * 0.22 && (Math.abs(s[i + 1] - b.y) < b.h * 0.22 || Math.abs(s[i + 1] - b.y2) < b.h * 0.22);
      const nearH = Math.abs(s[i + 1] - cy) < b.h * 0.22 && (Math.abs(s[i] - b.x) < b.w * 0.22 || Math.abs(s[i] - b.x2) < b.w * 0.22);
      if (nearV || nearH) mids++;
    }
    if (mids >= 3 && fill < 0.72) return boxed("diamond");
  }
  if (corners === 4 && fill > 0.66) return boxed("rect");
  if (corners >= 4 && corners <= 6 && fill > 0.72) return boxed("rect");
  if (circularity > 0.62 && corners > 4) return boxed("ellipse");
  return null;
}

const ccw = (ax: number, ay: number, bx: number, by: number, cx: number, cy: number) => (cy - ay) * (bx - ax) > (by - ay) * (cx - ax);
const cross = (a: number[], b: number[]) =>
  ccw(a[0], a[1], b[0], b[1], b[2], b[3]) !== ccw(a[2], a[3], b[0], b[1], b[2], b[3]) &&
  ccw(a[0], a[1], a[2], a[3], b[0], b[1]) !== ccw(a[0], a[1], a[2], a[3], b[2], b[3]);

/** Whether a stroke was scrubbed back and forth: a dense zig-zag that crosses itself and reverses direction. */
export function isScribble(raw: number[]): boolean {
  const p = xyOf(raw);
  if (p.length < 16) return false;
  const b = box(p), diag = Math.hypot(b.w, b.h), len = pathLength(p);
  if (diag < 16 || len < diag * 2.4) return false;
  const s = simplify(p, Math.max(diag * 0.03, 2.5));
  const n = s.length / 2;
  if (n < 5) return false;
  let reversals = 0;
  for (let i = 1; i < n - 1; i++) {
    const [ax, ay] = [s[i * 2] - s[i * 2 - 2], s[i * 2 + 1] - s[i * 2 - 1]], [bx, by] = [s[i * 2 + 2] - s[i * 2], s[i * 2 + 3] - s[i * 2 + 1]];
    const m = Math.hypot(ax, ay) * Math.hypot(bx, by);
    if (m > 0 && (ax * bx + ay * by) / m < -0.25) reversals++;
  }
  let crossings = 0;
  for (let i = 0; i < s.length - 2 && crossings < 12; i += 2)
    for (let j = i + 4; j < s.length - 2; j += 2) if (cross(s.slice(i, i + 4), s.slice(j, j + 4))) crossings++;
  return crossings >= 4 || (reversals >= 4 && len > diag * 3.2);
}

/** The points along a path, no more than `gap` apart, so a hit test along a fast scribble misses nothing. */
export function densify(xy: number[], gap: number): [number, number][] {
  const out: [number, number][] = [];
  for (let i = 0; i < xy.length; i += 2) {
    if (i) {
      const steps = Math.floor(dist(xy[i - 2], xy[i - 1], xy[i], xy[i + 1]) / gap);
      for (let k = 1; k <= steps; k++) out.push([xy[i - 2] + ((xy[i] - xy[i - 2]) * k) / (steps + 1), xy[i - 1] + ((xy[i + 1] - xy[i - 1]) * k) / (steps + 1)]);
    }
    out.push([xy[i], xy[i + 1]]);
  }
  return out;
}

/** The pen colours a board offers; "ink" follows the theme. */
/** The original's palette (ui.js PALETTE): ink, grey, blue, sky, green, amber, red, violet; and the lighter set it offers on a dark board. */
export const PEN_COLOURS = ["ink", "#5b6472", "#4f6bff", "#0ea5e9", "#12a150", "#f5a524", "#e5484d", "#8e4ec6"];
export const PEN_COLOURS_DARK = ["ink", "#a3adbd", "#7d92ff", "#38bdf8", "#3ecf8e", "#fbbf24", "#ff6b6b", "#c084fc"];
/** The highlighter's own pastels (ui.js HL). */
export const HIGHLIGHTER_COLOURS = ["#ffe066", "#a7f3d0", "#bfdbfe", "#fbcfe8", "#fed7aa", "#ddd6fe", "#bbf7d0", "#fecaca"];
export const PAPERS = ["plain", "lined", "grid", "dots"] as const;
/** Paper colours offered in the toolbar; "" is the theme's own. The API takes any CSS colour. */
export const PAPER_COLOURS = ["", "#fffbe6", "#f1f5f9", "#e8f5e9", "#1e293b"];
export const PAPER_STEP = 32; // board units between lines, rules and dots

/** Whether a CSS colour (#rgb or #rrggbb) is light, so the ink on it can go dark; null when it cannot be read. */
export function isLight(css: string): boolean | null {
  const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(css.trim());
  if (!m) return null;
  const h = m[1].length === 3 ? [...m[1]].map((c) => c + c).join("") : m[1];
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16));
  return 0.299 * r + 0.587 * g + 0.114 * b > 140;
}
