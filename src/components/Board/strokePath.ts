import { taperAt, widthAt } from "../../lib/board.ts";

/** What an outline is written to: a Path2D, or any of the board's drawing contexts (canvas, SVG, PDF). */
export interface PathSink {
  moveTo(x: number, y: number): void;
  lineTo(x: number, y: number): void;
  quadraticCurveTo(cx: number, cy: number, x: number, y: number): void;
  arc(x: number, y: number, r: number, a0: number, a1: number, back?: boolean): void;
  closePath(): void;
}

/**
 * A pen stroke as one outline to fill: the curve through the midpoints of its samples, as wide at each as the pressure
 * there. One fill a stroke, where a stroke() a sample was what made a page of handwriting slow to draw.
 *
 * Gentle stretches are one ribbon; where the line turns hard, or tighter than the nib is wide, the ribbon would fold over
 * itself and cancel out, so there it is laid as short pieces with a disc at each joint. Every piece winds the same way.
 * `live`: the pen is still down, so the far end is not tapered yet. `from`: only the samples after this one.
 */
export function strokeOutline(out: PathSink, p: number[], w: number, { live = false, from = 0, to = p.length / 3 }: { live?: boolean; from?: number; to?: number } = {}) {
  const n = p.length / 3;
  const disc = (x: number, y: number, r: number) => { out.moveTo(x + r, y); out.arc(x, y, r, 0, 2 * Math.PI, true); out.closePath(); };
  if (n < 2) { disc(p[0], p[1], widthAt(w, p[2]) / 2); return; }
  const along = new Float64Array(n);
  for (let k = 1; k < n; k++) along[k] = along[k - 1] + Math.hypot(p[k * 3] - p[k * 3 - 3], p[k * 3 + 1] - p[k * 3 - 2]);
  const total = live ? Infinity : along[n - 1];
  const half = (k: number) => (widthAt(w, p[k * 3 + 2]) * taperAt(along[k], total, w)) / 2;
  // Piece k runs from node k to node k + 1, bent toward sample k. Node 0 is the first sample, node n the last, the rest are midpoints.
  const nx = (k: number) => (k === 0 ? p[0] : k === n ? p[n * 3 - 3] : (p[k * 3 - 3] + p[k * 3]) / 2);
  const ny = (k: number) => (k === 0 ? p[1] : k === n ? p[n * 3 - 2] : (p[k * 3 - 2] + p[k * 3 + 1]) / 2);
  const nh = (k: number) => (k === 0 ? half(0) : k === n ? half(n - 1) : (half(k - 1) + half(k)) / 2);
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
      const at = (i: number, o: number) => run[i * 9 + o];
      const side = (i: number, s: number): [number, number] => [at(i, 0) + s * at(i, 2) * at(i, 4), at(i, 1) + s * at(i, 3) * at(i, 4)];
      out.moveTo(...side(0, 1));
      for (let i = 1; i < m; i++) out.quadraticCurveTo(at(i - 1, 5) + at(i - 1, 7), at(i - 1, 6) + at(i - 1, 8), ...side(i, 1));
      out.lineTo(...side(m - 1, -1));
      for (let i = m - 2; i >= 0; i--) out.quadraticCurveTo(at(i, 5) - at(i, 7), at(i, 6) - at(i, 8), ...side(i, -1));
      out.closePath();
    }
    run = [];
  };
  const end = Math.min(to, n);
  let [ax, ay] = turn(from), x0 = nx(from), y0 = ny(from), h0 = nh(from);
  disc(x0, y0, h0);
  for (let k = from; k < end; k++) {
    const x1 = nx(k + 1), y1 = ny(k + 1), h1 = nh(k + 1), [bx, by] = turn(k + 1);
    const straight = k === 0 || k === n - 1, cx = straight ? (x0 + x1) / 2 : p[k * 3], cy = straight ? (y0 + y1) / 2 : p[k * 3 + 1];
    const dx = x1 - x0, dy = y1 - y0, cos = ax * bx + ay * by;
    const clear = (s: number) => (dx + s * (-by * h1 + ay * h0)) * dx + (dy + s * (bx * h1 - ax * h0)) * dy > 0; // this side still runs forward
    if (cos > 0.5 && clear(1) && clear(-1)) {
      if (!run.length) run.push(x0, y0, -ay, ax, h0, 0, 0, 0, 0);
      const i = run.length - 9, mx = -ay - by, my = ax + bx, q = (h0 + h1) / 2 / ((mx * mx + my * my) / 2); // the bend's offset reaches the corner of the two sides
      run[i + 5] = cx; run[i + 6] = cy; run[i + 7] = mx * q; run[i + 8] = my * q;
      run.push(x1, y1, -by, bx, h1, 0, 0, 0, 0);
    } else {
      flush();
      const steps = straight ? 1 : 8;
      let px = x0, py = y0, ph = h0;
      disc(x0, y0, h0);
      for (let s = 1; s <= steps; s++) {
        const t = s / steps, u = 1 - t, qx = u * u * x0 + 2 * u * t * cx + t * t * x1, qy = u * u * y0 + 2 * u * t * cy + t * t * y1, qh = h0 + (h1 - h0) * t;
        const l = Math.hypot(qx - px, qy - py);
        if (l > 1e-9) {
          const ox = -(qy - py) / l, oy = (qx - px) / l;
          out.moveTo(px + ox * ph, py + oy * ph); out.lineTo(qx + ox * qh, qy + oy * qh); out.lineTo(qx - ox * qh, qy - oy * qh); out.lineTo(px - ox * ph, py - oy * ph); out.closePath();
        }
        disc(qx, qy, qh);
        [px, py, ph] = [qx, qy, qh];
      }
    }
    [x0, y0, h0, ax, ay] = [x1, y1, h1, bx, by];
  }
  flush();
  disc(x0, y0, h0);
}
