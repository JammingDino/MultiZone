import type { BoardStroke } from "./types.ts";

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

/** The strokes left after erasing at (x, y); the same array when none was touched, so nothing saves. */
export function eraseAt(strokes: BoardStroke[], x: number, y: number, r: number): BoardStroke[] {
  const left = strokes.filter((s) => !touches(s, x, y, r));
  return left.length === strokes.length ? strokes : left;
}

/** What came over the API, keeping only strokes the canvas can draw. */
export function cleanStrokes(v: unknown): BoardStroke[] {
  if (!Array.isArray(v)) return [];
  return v.filter(
    (s): s is BoardStroke =>
      !!s && typeof s.c === "string" && typeof s.w === "number" && Array.isArray(s.p) && s.p.length >= 3 && s.p.every((n: unknown) => typeof n === "number"),
  );
}
