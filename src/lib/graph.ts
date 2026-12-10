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

/**
 * The curves of a graph, sampled over its x range: one array of x, y pairs per
 * function (NaN where it is not a number), and the y range, as set or fitted.
 */
export function sampleGraph(g: Pick<BoardGraph, "fns" | "x0" | "x1" | "y0" | "y1" | "deg">): { curves: number[][]; y0: number; y1: number } {
  const curves = g.fns.map((src) => {
    const f = compile(src, !!g.deg), out: number[] = [];
    for (let i = 0; i <= SAMPLES; i++) { const x = g.x0 + ((g.x1 - g.x0) * i) / SAMPLES; out.push(x, f({ x })); }
    return out;
  });
  const [y0, y1] = g.y0 !== undefined && g.y1 !== undefined && g.y1 > g.y0 ? [g.y0, g.y1] : fitY(curves.flatMap((c) => c.filter((_, i) => i % 2)));
  return { curves, y0, y1 };
}
