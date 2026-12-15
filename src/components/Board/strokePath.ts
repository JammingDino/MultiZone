import { taperAt, widthAt } from "../../lib/board.ts";

/** What an outline is written to: a Path2D, or any of the board's drawing contexts (canvas, SVG, PDF). */
export interface PathSink {
  moveTo(x: number, y: number): void;
  lineTo(x: number, y: number): void;
  quadraticCurveTo(cx: number, cy: number, x: number, y: number): void;
  arc(x: number, y: number, r: number, a0: number, a1: number, back?: boolean): void;
  closePath(): void;
}

/** Half the line's width at each sample from `from` to `to`: the pressure there, and narrower at its ends (the far one not yet when `live`). */
function halves(p: number[], w: number, live: boolean, from: number, to: number): Float64Array {
  const n = p.length / 3, along = new Float64Array(n), half = new Float64Array(n);
  for (let k = 1; k < n; k++) along[k] = along[k - 1] + Math.hypot(p[k * 3] - p[k * 3 - 3], p[k * 3 + 1] - p[k * 3 - 2]);
  const total = live ? Infinity : along[n - 1];
  for (let k = Math.max(0, from - 1); k < Math.min(n, to + 1); k++) half[k] = (widthAt(w, p[k * 3 + 2]) * taperAt(along[k], total, w)) / 2;
  return half;
}

/**
 * The same line for a first picture, when hundreds have no outline yet: drawn along its curve in runs of one width, a new
 * one when the width has changed by a quarter of a device pixel (`scale` of them a unit). Only for ink that hides what is under it.
 */
export function strokeQuick(ctx: CanvasRenderingContext2D, p: number[], w: number, scale: number) {
  const n = p.length / 3, half = halves(p, w, false, 0, n), step = 0.25 / scale;
  let x = p[0], y = p[1], was = half[0], at = -1; // the run's width
  ctx.lineCap = ctx.lineJoin = "round";
  ctx.beginPath();
  ctx.moveTo(x, y);
  for (let k = 0; k < n; k++) {
    const end = k === n - 1, i = k * 3, h = end ? half[k] : (half[k] + half[k + 1]) / 2, width = was + h; // the middle of this piece's two half widths, doubled
    if (Math.abs(width - at) > step) {
      if (at >= 0) { ctx.lineWidth = at; ctx.stroke(); ctx.beginPath(); ctx.moveTo(x, y); }
      at = width;
    }
    const x1 = end ? p[i] : (p[i] + p[i + 3]) / 2, y1 = end ? p[i + 1] : (p[i + 1] + p[i + 4]) / 2;
    if (k && !end) ctx.quadraticCurveTo(p[i], p[i + 1], x1, y1); else ctx.lineTo(x1, y1);
    x = x1; y = y1; was = h;
  }
  ctx.lineWidth = at;
  ctx.stroke();
}

/**
 * A pen stroke as one outline to fill: the curve through the midpoints of its samples, as wide at each as the pressure
 * there. One fill a stroke, where a stroke() a sample was what made a page of handwriting slow to draw.
 *
 * Gentle stretches are one ribbon; where the line turns hard, or tighter than the nib is wide, the ribbon would fold over
 * itself and cancel out, so there it is halved until it does not, and what is left over is laid as short pieces with a disc at each joint. Every piece winds the same way.
 * `live`: the pen is still down, so the far end is not tapered yet. `from`: only the samples after this one.
 */
export function strokeOutline(out: PathSink, p: number[], w: number, { live = false, from = 0, to = p.length / 3 }: { live?: boolean; from?: number; to?: number } = {}) {
  const n = p.length / 3;
  let lx = NaN, ly = NaN, lr = 0; // where the last disc was
  const disc = (x: number, y: number, r: number) => { if (x === lx && y === ly && r <= lr) return; lx = x; ly = y; lr = r; out.moveTo(x + r, y); out.arc(x, y, r, 0, 2 * Math.PI, true); out.closePath(); };
  if (n < 2) { disc(p[0], p[1], widthAt(w, p[2]) / 2); return; }
  const half = halves(p, w, live, from, to);
  // Piece k runs from node k to node k + 1, bent toward sample k. Node 0 is the first sample, node n the last, the rest are midpoints.
  const nx = (k: number) => (k === 0 ? p[0] : k === n ? p[n * 3 - 3] : (p[k * 3 - 3] + p[k * 3]) / 2);
  const ny = (k: number) => (k === 0 ? p[1] : k === n ? p[n * 3 - 2] : (p[k * 3 - 2] + p[k * 3 + 1]) / 2);
  const nh = (k: number) => (k === 0 ? half[0] : k === n ? half[n - 1] : (half[k - 1] + half[k]) / 2);
  let tx = 1, ty = 0; // the last direction known, kept through samples on the same spot
  const turn = (k: number): [number, number] => { // the way the line runs at node k
    const a = Math.min(Math.max(k, 1), n - 1) * 3, dx = p[a] - p[a - 3], dy = p[a + 1] - p[a - 2], l = Math.hypot(dx, dy);
    if (l > 1e-9) { tx = dx / l; ty = dy / l; }
    return [tx, ty];
  };
  let run: number[] = []; // the ribbon so far: x, y, normal x, y, half width, then the next piece's control point and its offset
  const flush = () => {
    const m = run.length / 9;
    if (m > 1) {
      const X = (i: number, s: number) => run[i] + s * run[i + 2] * run[i + 4], Y = (i: number, s: number) => run[i + 1] + s * run[i + 3] * run[i + 4], last = (m - 1) * 9;
      out.moveTo(X(0, 1), Y(0, 1));
      for (let i = 0; i < last; i += 9) out.quadraticCurveTo(run[i + 5] + run[i + 7], run[i + 6] + run[i + 8], X(i + 9, 1), Y(i + 9, 1));
      out.lineTo(X(last, -1), Y(last, -1));
      for (let i = last - 9; i >= 0; i -= 9) out.quadraticCurveTo(run[i + 5] - run[i + 7], run[i + 6] - run[i + 8], X(i, -1), Y(i, -1));
      out.closePath();
    }
    run = [];
  };
  /** One piece of the curve, with its half width and direction at both ends: on the ribbon if it fits there, else in two halves, `deep` times over. */
  const piece = (x0: number, y0: number, h0: number, ax: number, ay: number, cx: number, cy: number, x1: number, y1: number, h1: number, bx: number, by: number, deep: number) => {
    const dx = x1 - x0, dy = y1 - y0;
    // it turns gently, and each side still runs forward
    if (ax * bx + ay * by > 0.5 && (dx - by * h1 + ay * h0) * dx + (dy + bx * h1 - ax * h0) * dy > 0 && (dx + by * h1 - ay * h0) * dx + (dy - bx * h1 + ax * h0) * dy > 0) {
      if (!run.length) run.push(x0, y0, -ay, ax, h0, 0, 0, 0, 0);
      const i = run.length - 9, mx = -ay - by, my = ax + bx, q = (h0 + h1) / 2 / ((mx * mx + my * my) / 2); // the bend's offset reaches the corner of the two sides
      run[i + 5] = cx; run[i + 6] = cy; run[i + 7] = mx * q; run[i + 8] = my * q;
      run.push(x1, y1, -by, bx, h1, 0, 0, 0, 0);
      return;
    }
    const l = Math.hypot(dx, dy);
    if (deep && l > 1e-9) {
      const ex = dx / l, ey = dy / l, mx = (x0 + 2 * cx + x1) / 4, my = (y0 + 2 * cy + y1) / 4, mh = (h0 + h1) / 2; // halfway it runs the way from one end to the other
      piece(x0, y0, h0, ax, ay, (x0 + cx) / 2, (y0 + cy) / 2, mx, my, mh, ex, ey, deep - 1);
      piece(mx, my, mh, ex, ey, (cx + x1) / 2, (cy + y1) / 2, x1, y1, h1, bx, by, deep - 1);
      return;
    }
    flush();
    disc(x0, y0, h0);
    if (l > 1e-9) {
      const ox = -dy / l, oy = dx / l;
      out.moveTo(x0 + ox * h0, y0 + oy * h0); out.lineTo(x1 + ox * h1, y1 + oy * h1); out.lineTo(x1 - ox * h1, y1 - oy * h1); out.lineTo(x0 - ox * h0, y0 - oy * h0); out.closePath();
    }
    disc(x1, y1, h1);
  };
  const end = Math.min(to, n);
  let [ax, ay] = turn(from), x0 = nx(from), y0 = ny(from), h0 = nh(from);
  disc(x0, y0, h0);
  for (let k = from; k < end; k++) {
    const x1 = nx(k + 1), y1 = ny(k + 1), h1 = nh(k + 1), [bx, by] = turn(k + 1);
    const straight = k === 0 || k === n - 1, cx = straight ? (x0 + x1) / 2 : p[k * 3], cy = straight ? (y0 + y1) / 2 : p[k * 3 + 1];
    piece(x0, y0, h0, ax, ay, cx, cy, x1, y1, h1, bx, by, straight ? 0 : 3);
    [x0, y0, h0, ax, ay] = [x1, y1, h1, bx, by];
  }
  flush();
  disc(x0, y0, h0);
}
