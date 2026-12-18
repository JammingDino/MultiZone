import { compile } from "./calc.ts";
import type { BoardGraph } from "./types.ts";

/** The plot's colours for its curves, in order; the first is the accent blue. */
export const CURVES = ["#3b6cff", "#e5484d", "#12a150", "#e08a00", "#8e4ec6", "#0aa2b8"];
export const GRAPH_PAD = { l: 38, r: 10, t: 10, b: 22 }; // room for tick labels, in board units
const SAMPLES = 400;

/** Tick positions in [lo, hi]: 1, 2 or 5 times a power of ten, about `n` of them. */
export function niceTicks(lo: number, hi: number, n = 6): number[] {
  const span = hi - lo;
  if (!(span > 0) || !Number.isFinite(span)) return [];
  const raw = span / n, p = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((m) => m * p).find((s) => s >= raw)!;
  const out: number[] = [];
  for (let v = Math.ceil(lo / step - 1e-9) * step; v <= hi + step * 1e-9; v += step) out.push(+v.toPrecision(12));
  return out;
}

/** A y range that shows the curves rather than their asymptotes: the 2nd to 98th percentile, padded. */
export function fitY(ys: number[]): [number, number] {
  const v = ys.filter(Number.isFinite).sort((a, b) => a - b);
  if (!v.length) return [-1, 1];
  let lo = v[Math.floor((v.length - 1) * 0.02)]!, hi = v[Math.ceil((v.length - 1) * 0.98)]!;
  if (hi - lo < 1e-9) { lo -= 1; hi += 1; }
  const pad = (hi - lo) * 0.1;
  return [lo - pad, hi + pad];
}

/** `arc(cx, cy, r, from, to)`: a circle's arc in graph units, angles in degrees, counter-clockwise; else null. */
export function parseArc(src: string): [number, number, number, number, number] | null {
  const m = /^\s*arc\s*\((.*)\)\s*$/i.exec(src);
  if (!m) return null;
  const args: string[] = []; let depth = 0, from = 0;
  for (let i = 0; i < m[1]!.length; i++) { const c = m[1]![i]; if (c === "(") depth++; else if (c === ")") depth--; else if (c === "," && !depth) { args.push(m[1]!.slice(from, i)); from = i + 1; } }
  args.push(m[1]!.slice(from));
  const v = args.map((a) => compile(a)());
  return v.length === 5 && v.every(Number.isFinite) && v[2]! > 0 ? (v as [number, number, number, number, number]) : null;
}

/** The arc through three points in graph units (start, a point on it, end) as an `arc(…)` function, or null when they are in a line. */
export function arcThrough3(a: [number, number], b: [number, number], c: [number, number]): string | null {
  const d = 2 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
  if (Math.abs(d) < 1e-12) return null;
  const sq = (p: [number, number]) => p[0] * p[0] + p[1] * p[1];
  const cx = (sq(a) * (b[1] - c[1]) + sq(b) * (c[1] - a[1]) + sq(c) * (a[1] - b[1])) / d, cy = (sq(a) * (c[0] - b[0]) + sq(b) * (a[0] - c[0]) + sq(c) * (b[0] - a[0])) / d;
  const ang = (p: [number, number]) => (Math.atan2(p[1] - cy, p[0] - cx) * 180) / Math.PI, up = (x: number, from: number) => ((((x - from) % 360) + 360) % 360);
  let [s, e] = [ang(a), ang(c)];
  if (up(ang(b), s) > up(e, s)) [s, e] = [e, s]; // the middle point is not on the counter-clockwise way: go the other way round
  const r = (n: number) => +n.toPrecision(5);
  return `arc(${r(cx)}, ${r(cy)}, ${r(Math.hypot(a[0] - cx, a[1] - cy))}, ${r(s)}, ${r(s + up(e, s))})`;
}

/**
 * The curves of a graph, sampled over its x range: one array of x, y pairs per
 * function or arc (NaN where it is not a number), and the y range, as set or fitted.
 */
export function sampleGraph(g: Pick<BoardGraph, "fns" | "x0" | "x1" | "y0" | "y1" | "deg">): { curves: number[][]; y0: number; y1: number } {
  const curves = g.fns.map((src) => {
    const arc = parseArc(src), f = compile(src, !!g.deg), out: number[] = [];
    if (arc) { const [cx, cy, r, a0, a1] = arc; for (let i = 0; i <= 120; i++) { const t = ((a0 + ((a1 - a0) * i) / 120) * Math.PI) / 180; out.push(cx + r * Math.cos(t), cy + r * Math.sin(t)); } return out; }
    for (let i = 0; i <= SAMPLES; i++) { const x = g.x0 + ((g.x1 - g.x0) * i) / SAMPLES; out.push(x, f({ x })); }
    return out;
  });
  const [y0, y1] = g.y0 !== undefined && g.y1 !== undefined && g.y1 > g.y0 ? [g.y0, g.y1] : fitY(curves.flatMap((c) => c.filter((_, i) => i % 2)));
  return { curves, y0, y1 };
}

/* ── 3D: z = f(x, y), a surface in a box, as the original's graph.js ───────────────────────────────────────────────────
   Sampled on a GRID3 × GRID3 grid and drawn as quads far to near (the painter's way), each shaded by its height and by
   how square it is to the light. The box stands on its floor with the three edges nearest the eye left open, so it
   never hides the surface; ticks run along the floor's front edges and up its leftmost corner. */
const GRID3 = 32, ZH = 0.75; // ZH: the box's height against its half-width
export const VIEW3 = { az: 0.6, el: 0.5 };
const LIGHT = (() => { const v = [-0.45, -0.55, 0.7], l = Math.hypot(...v); return v.map((a) => a / l); })();
type G3 = Pick<BoardGraph, "fns" | "x0" | "x1" | "y0" | "y1" | "z0" | "z1" | "az" | "el" | "deg" | "x" | "y" | "w" | "h">;
const sampled = new Map<string, { z: Float64Array[]; z0: number; z1: number }>();

/** The surfaces' heights on the grid (NaN where not a number) and the z range they span, kept for the last few graphs. */
export function sampleSurface(g: G3) {
  const key = JSON.stringify([g.fns, g.x0, g.x1, g.y0, g.y1, g.deg]), had = sampled.get(key);
  if (had) return had;
  const n = GRID3, [y0, y1] = [g.y0 ?? g.x0, g.y1 ?? g.x1], all: number[] = [];
  const z = g.fns.map((src) => {
    const f = compile(src, !!g.deg), out = new Float64Array((n + 1) * (n + 1));
    for (let j = 0; j <= n; j++) for (let i = 0; i <= n; i++) { const v = f({ x: g.x0 + ((g.x1 - g.x0) * i) / n, y: y0 + ((y1 - y0) * j) / n }); out[j * (n + 1) + i] = Number.isFinite(v) ? v : NaN; if (Number.isFinite(v)) all.push(v); }
    return out;
  });
  const [z0, z1] = fitY(all), s = { z, z0, z1 };
  if (sampled.size > 16) sampled.delete(sampled.keys().next().value!);
  sampled.set(key, s);
  return s;
}

export interface Surface3 { quads: { pts: number[]; depth: number; fill: string; stroke: string }[]; edges: number[][]; grid: number[][]; labels: { x: number; y: number; text: string; align: CanvasTextAlign }[]; axes: { x: number; y: number; text: string }[] }

/** A 3D graph as what is painted, in board units: the open box, the floor's grid, the ticks, and the shaded quads far to near. */
export function surface3(g: G3, fs = 11): Surface3 | null {
  const out: Surface3 = { quads: [], edges: [], grid: [], labels: [], axes: [] };
  const L = g.x + fs * 0.8, R = g.x + g.w - fs * 0.8, T = g.y + fs * (0.8 + 1.35 * Math.max(1, g.fns.length)), B = g.y + g.h - fs * 0.8;
  if (R - L < 20 || B - T < 20) return null;
  const s = sampleSurface(g), [y0, y1] = [g.y0 ?? g.x0, g.y1 ?? g.x1];
  const [z0, z1] = g.z0 !== undefined && g.z1 !== undefined && g.z1 > g.z0 ? [g.z0, g.z1] : [s.z0, s.z1];
  if (!(g.x1 > g.x0) || !(y1 > y0) || !(z1 > z0)) return null;
  const az = g.az ?? VIEW3.az, el = Math.max(0, Math.min(Math.PI / 2, g.el ?? VIEW3.el));
  const [ca, sa, ce, se] = [Math.cos(az), Math.sin(az), Math.cos(el), Math.sin(el)];
  const proj = (nx: number, ny: number, nz: number) => { const px = nx * ca - ny * sa, py = nx * sa + ny * ca; return [px, -(nz * ce + py * se), -py * ce + nz * se] as const; }; // right, down, toward the eye
  const corners: [number, number, number][] = [];
  for (const a of [-1, 1]) for (const b of [-1, 1]) for (const c of [-ZH, ZH]) corners.push([a, b, c]);
  const reach = [...corners, ...[[-1.2, -1.2], [-1.2, 1.2], [1.2, -1.2], [1.2, 1.2], [0, 1.45], [0, -1.45], [1.45, 0], [-1.45, 0]].map(([a, b]) => [a!, b!, -ZH] as [number, number, number])];
  let [mnx, mxx, mny, mxy] = [Infinity, -Infinity, Infinity, -Infinity];
  for (const c of reach) { const p = proj(...c); mnx = Math.min(mnx, p[0]); mxx = Math.max(mxx, p[0]); mny = Math.min(mny, p[1]); mxy = Math.max(mxy, p[1]); }
  const k = Math.min((R - L - fs * 4.4) / (mxx - mnx), (B - T - fs * 2.2) / (mxy - mny));
  if (!(k > 0)) return null;
  const ox = (L + R) / 2 - ((mnx + mxx) / 2) * k, oy = (T + B) / 2 - ((mny + mxy) / 2) * k;
  const S = (nx: number, ny: number, nz: number) => { const p = proj(nx, ny, nz); return [ox + p[0] * k, oy + p[1] * k, p[2]] as const; };
  const NX = (v: number) => -1 + (2 * (v - g.x0)) / (g.x1 - g.x0), NY = (v: number) => -1 + (2 * (v - y0)) / (y1 - y0);
  const NZ = (v: number) => -ZH + (2 * ZH * (Math.max(z0, Math.min(z1, v)) - z0)) / (z1 - z0);
  let near = 0;
  corners.forEach((c, i) => { if (proj(...c)[2] > proj(...corners[near]!)[2]) near = i; });
  for (let i = 0; i < 8; i++) for (let j = i + 1; j < 8; j++) {
    const [a, b] = [corners[i]!, corners[j]!];
    if (+(a[0] !== b[0]) + +(a[1] !== b[1]) + +(a[2] !== b[2]) !== 1 || i === near || j === near) continue;
    const [p, q] = [S(...a), S(...b)];
    out.edges.push([p[0], p[1], q[0], q[1]]);
  }
  const fmt = (v: number) => String(+v.toPrecision(4)).replace("-", "−");
  const frontY = proj(0, 1, -ZH)[2] > proj(0, -1, -ZH)[2] ? 1 : -1, frontX = proj(1, 0, -ZH)[2] > proj(-1, 0, -ZH)[2] ? 1 : -1;
  const label = (p: readonly number[], text: string, align: CanvasTextAlign, dx = 0) => out.labels.push({ x: p[0]! + dx, y: p[1]! + fs * 0.35, text, align });
  for (const v of niceTicks(g.x0, g.x1, 5)) { const [a, b] = [S(NX(v), -1, -ZH), S(NX(v), 1, -ZH)]; out.grid.push([a[0], a[1], b[0], b[1]]); label(S(NX(v), frontY * 1.18, -ZH), fmt(v), "center"); }
  for (const v of niceTicks(y0, y1, 5)) { const [a, b] = [S(-1, NY(v), -ZH), S(1, NY(v), -ZH)]; out.grid.push([a[0], a[1], b[0], b[1]]); label(S(frontX * 1.18, NY(v), -ZH), fmt(v), "center"); }
  const axis = (p: readonly number[], text: string) => out.axes.push({ x: p[0]!, y: p[1]! + fs * 0.35, text });
  axis(S(0, frontY * 1.42, -ZH), "x"); axis(S(frontX * 1.42, 0, -ZH), "y");
  let left = corners[0]!;
  for (const c of corners) if (S(...c)[0] < S(...left)[0]) left = c;
  for (const v of niceTicks(z0, z1, 4)) if (NZ(v) > -ZH * 0.85) label(S(left[0], left[1], NZ(v)), fmt(v), "right", -fs * 0.5);
  const top = S(left[0], left[1], ZH);
  axis([top[0], top[1] - fs * 1.1], "z");
  const n = GRID3, cell = 2 / n;
  s.z.forEach((z, si) => {
    const m = /^#([0-9a-f]{6})$/i.exec(CURVES[si % CURVES.length]!)!, base = [0, 2, 4].map((i) => parseInt(m[1]!.slice(i, i + 2), 16));
    for (let j = 0; j < n; j++) for (let i = 0; i < n; i++) {
      const r0 = j * (n + 1) + i, r1 = r0 + n + 1, v = [z[r0]!, z[r0 + 1]!, z[r1 + 1]!, z[r1]!];
      if (v.some((a) => a !== a)) continue;
      const nz = v.map(NZ), [xa, ya] = [-1 + i * cell, -1 + j * cell];
      const p = [S(xa, ya, nz[0]!), S(xa + cell, ya, nz[1]!), S(xa + cell, ya + cell, nz[2]!), S(xa, ya + cell, nz[3]!)];
      const t = ((nz[0]! + nz[1]! + nz[2]! + nz[3]!) / 4 + ZH) / (2 * ZH); // its height picks the colour, its slope the shade
      const gx = (nz[1]! - nz[0]! + nz[2]! - nz[3]!) / 2, gy = (nz[3]! - nz[0]! + nz[2]! - nz[1]!) / 2;
      const nrm = [-gx * cell, -gy * cell, cell * cell], nl = Math.hypot(...nrm) || 1;
      const lit = 0.62 + 0.38 * Math.abs((nrm[0]! * LIGHT[0]! + nrm[1]! * LIGHT[1]! + nrm[2]! * LIGHT[2]!) / nl), wash = 0.55 * (1 - t);
      const c = base.map((b) => Math.round((b + (255 - b) * wash) * lit));
      out.quads.push({ pts: p.flatMap((q) => [q[0], q[1]]), depth: (p[0]![2] + p[1]![2] + p[2]![2] + p[3]![2]) / 4, fill: `rgb(${c.join(",")})`, stroke: `rgb(${c.map((a) => Math.round(a * 0.78)).join(",")})` });
    }
  });
  out.quads.sort((a, b) => a.depth - b.depth);
  return out;
}
