import type { BoardShape } from "./types.ts";
/**
 * Points along the circular arc from a to b that bulges `sag` board units at its middle: positive to the right of the way a runs to b
 * (screen, y down), negative to the left. Returns x, y, pressure triples for a stroke; two points when there is no bulge.
 */
export function arcPoints(a: [number, number], b: [number, number], sag: number, n: number): number[] {
  const ch = Math.hypot(b[0] - a[0], b[1] - a[1]);
  if (!ch || Math.abs(sag) < 0.5) return [a[0], a[1], 0.5, b[0], b[1], 0.5];
  const [nx, ny] = [(b[1] - a[1]) / ch, -(b[0] - a[0]) / ch], [mx, my] = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2], s = Math.abs(sag), r = (ch * ch / 4 + s * s) / (2 * s);
  const k = Math.sign(sag), apex = [mx + nx * sag, my + ny * sag], [ox, oy] = [apex[0] - nx * k * r, apex[1] - ny * k * r];
  const a0 = Math.atan2(a[1] - oy, a[0] - ox), a1 = Math.atan2(b[1] - oy, b[0] - ox), ap = Math.atan2(apex[1] - oy, apex[0] - ox);
  const norm = (d: number) => ((d % (2 * Math.PI)) + 2 * Math.PI) % (2 * Math.PI);
  // go the way that passes the apex
  const ccw = norm(ap - a0) <= norm(a1 - a0), d = ccw ? norm(a1 - a0) : -norm(a0 - a1);
  const out: number[] = [];
  for (let i = 0; i <= n; i++) { const t = a0 + (d * i) / n; out.push(+(ox + r * Math.cos(t)).toFixed(2), +(oy + r * Math.sin(t)).toFixed(2), 0.5); }
  return out;
}

/**
 * The original's moment arrow: three quarters of a circle about (cx, cy), anticlockwise on screen, its filled head landing at (x, y)
 * where the drag ended. A line shape through the arc's points (`pts`), so it moves, turns and exports as any arrow does.
 */
export function momentArrow(cx: number, cy: number, x: number, y: number, look: { c: string; w: number } & Partial<BoardShape>): BoardShape {
  const r = Math.hypot(x - cx, y - cy), end = Math.atan2(y - cy, x - cx), n = 48, pts: number[] = [];
  for (let i = 0; i <= n; i++) { const a = end + (1.5 * Math.PI * (n - i)) / n; pts.push(+(cx + r * Math.cos(a)).toFixed(2), +(cy + r * Math.sin(a)).toFixed(2)); } // angles fall: anticlockwise on a y-down screen
  return { t: "shape", k: "arrow", he: "closed", ...look, x1: pts[0], y1: pts[1], x2: pts[pts.length - 2], y2: pts[pts.length - 1], pts };
}
