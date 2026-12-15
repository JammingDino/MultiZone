/**
 * How near, how long and how far, by what pressed: the original Workings app's numbers
 * (draw-plan-order js/app.js "pen and touch", js/tools.js, js/render.js), so a board feels the same in the hand.
 * All in screen px or ms. See docs/designs/workings-feel-gaps.md.
 */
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

/** The laser trail's width in board units: 12 px thinning to 2 as it fades (k is 1 fresh, 0 gone), so it scales with the zoom as Workings'. */
export const laserWidth = (k: number, zoom: number): number => (10 * k + 2) / zoom;
