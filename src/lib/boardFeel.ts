/**
 * How near, how long and how far, by what pressed: the original Workings app's numbers
 * (draw-plan-order js/app.js "pen and touch", js/tools.js, js/render.js), so a board feels the same in the hand.
 * All in screen px or ms. See docs/designs/workings-feel-gaps.md.
 */
import { PRESSURE_AMOUNT } from "./board.ts";

type Kind = "mouse" | "pen" | "touch";
const per = (t: Record<Kind, number>) => (kind: string) => t[kind as Kind] ?? t.mouse;

/** How far from an item a press may land and still be on it (App.hitPx). */
export const hitPx = per({ touch: 16, pen: 10, mouse: 8 });
/** A resize handle: half its hit square (11 px, 22 for a pen or finger) plus the pad (3, 6, 12). */
export const handlePx = per({ touch: 23, pen: 17, mouse: 9 });
/** The turn handle: half of its larger square (24, 30) plus the pad. */
export const turnPx = per({ touch: 27, pen: 21, mouse: 15 });
/** A selected line's end or bend handle: the hit reach, the pad and 2. */
export const endPx = per({ touch: 30, pen: 18, mouse: 13 });
/** How far a tap may wander and still be a tap. */
export const tapSlop = per({ touch: 12, pen: 6, mouse: 4 });
/** Once a hold has armed (or a right press), how far it moves before it is a drag. */
export const dragSlop = per({ touch: 16, pen: 10, mouse: 5 });
/** How far into a drag before a selection starts to move (so a click does not nudge it). */
export const MOVE_SLOP = 3;

export const TAP_MS = 280; // down to up, at most, for a tap
export const DOUBLE_MS = 380; // first tap up to second tap down
export const DOUBLE_GUARD = 450; // the browser's dblclick for a pair already handled
export const GRAB_GRACE = 300; // the hold menu waits this much longer on what the select tool can drag
const DOUBLE_SLOP: Record<string, number> = { touch: 28, pen: 12 };

export type Tap = { kind: string; x: number; y: number; t0: number; t1: number };
/** A pen or finger tap `b` that makes a double tap with the one before (`a`): the same kind, soon after, near it. */
export const isDoubleTap = (a: Tap | null, b: Tap) =>
  !!a && a.kind === b.kind && (b.kind === "pen" || b.kind === "touch") && b.t0 - a.t1 < DOUBLE_MS && b.t1 - b.t0 <= TAP_MS && Math.hypot(b.x - a.x, b.y - a.y) < (DOUBLE_SLOP[b.kind] ?? 12);

/** A turn of `a` radians settles on 15 degree steps when it comes near one (0.06 rad), always with Shift. */
export function settleTurn(a: number, shift: boolean): number {
  const step = Math.PI / 12, near = Math.round(a / step) * step;
  return shift || Math.abs(a - near) < 0.06 ? near : a;
}

/** A move with Shift keeps to the axis it is mostly along. */
export const axisLock = (dx: number, dy: number): [number, number] => (Math.abs(dx) > Math.abs(dy) ? [dx, 0] : [0, dy]);

/**
 * The pressure kept for a sample, as the original's pressureOf (js/app.js:2391): a pen's own, or 0.35 when it reports
 * none; a finger's own when it has one (not 0 or the browser's stand-in 0.5), else 0.6; a mouse 0.55. Our widths are
 * set so the mouse's 0.55 draws at 0.5 here (widthAt is 1x at 0.5), so the other two are put on that scale too:
 * 0.35 -> 0.307 and 0.6 -> 0.546 draw the original's width for the same pen size.
 */
export const PEN_NONE = 0.307, FINGER = 0.546;
export function inkPressure(kind: string, p: number, curve: (p: number) => number): number {
  if (kind === "pen") return p > 0 ? curve(p) : PEN_NONE;
  if (kind === "touch") return p > 0 && p !== 0.5 ? p : FINGER;
  return 0.5;
}

/** The Pressure setting as one amount (0 is off), and the settings that make it `v`; a board's panel and Settings → Boards share them. */
export const pressureAmount = (s: { boardPressure?: boolean; boardPressureAmount?: number }) => (s.boardPressure === false ? 0 : s.boardPressureAmount ?? PRESSURE_AMOUNT);
export const pressurePatch = (v: number) => (v > 0 ? { boardPressure: true, boardPressureAmount: v } : { boardPressure: false });
export const percentOr = (v: number, none: string) => (v > 0 ? `${Math.round(v * 100)}%` : none);

/** The laser trail's width in board units: 12 px thinning to 2 as it fades (k is 1 fresh, 0 gone), so it scales with the zoom as Workings'. */
export const laserWidth = (k: number, zoom: number): number => (10 * k + 2) / zoom;

const LEAD_MS = 10, LEAD_PX = 28;
/**
 * Where the pen will be when this frame is seen: its last samples (`[x, y, ms]`, screen px, oldest first) carried on for a few ms. None while it is
 * slow, turning or pulling up, where a guess would overshoot. Null: draw to where the pen is.
 */
export function penAhead(s: [number, number, number][]): [number, number] | null {
  const n = s.length;
  if (n < 4) return null;
  const c = s[n - 1];
  let i = n - 2;
  while (i > 0 && c[2] - s[i][2] < 24) i--;
  const a = s[i], m = s[(i + n - 1) >> 1], t1 = m[2] - a[2], t2 = c[2] - m[2];
  if (t1 <= 0 || t2 <= 0 || t1 + t2 > 80) return null;
  const [ux, uy, vx, vy] = [(m[0] - a[0]) / t1, (m[1] - a[1]) / t1, (c[0] - m[0]) / t2, (c[1] - m[1]) / t2], u = Math.hypot(ux, uy), v = Math.hypot(vx, vy);
  if (v < 0.15 || u < 1e-6) return null;
  const turn = (ux * vx + uy * vy) / (u * v);
  if (turn < 0.85) return null;
  const sure = ((turn - 0.85) / 0.15) * Math.min(1, v / u), far = Math.min(LEAD_PX, v * LEAD_MS * sure); // slowing down: lead less
  return far < 0.5 ? null : [c[0] + (vx / v) * far, c[1] + (vy / v) * far];
}

/** The blunt end of a pen: X2 (bit 32 of `buttons`, also while it only hovers) or button 5 on the press. */
export const isEraserEnd = (e: { pointerType: string; button: number; buttons: number }): boolean =>
  e.pointerType === "eraser" || (e.pointerType === "pen" && ((e.buttons & 32) !== 0 || e.button === 5));
