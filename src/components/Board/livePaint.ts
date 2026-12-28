// The other people on a shared board (docs/LIVE_SHARING.md, phase 2): each one's cursor with their name,
// and a box round what they have selected, in their colour. Used by the board tab and the guest's page.
import { bounds, type View } from "@/lib/board";
import { personColour, personInk } from "@/lib/boardLive";
import type { BoardCursor, BoardItem } from "@/lib/types";

/** A cursor not moved for this long is hidden (they may still be here, just not pointing). */
export const CURSOR_IDLE_MS = 30_000;

export type SeenCursor = BoardCursor & { at: number };

/** Paint `cursors` that are on `pageId` (null for the first page) over the canvas. `at`: an item where it is now, when it is in the hand. */
export function paintCursors(ctx: CanvasRenderingContext2D, dpr: number, v: View, cursors: Iterable<SeenCursor>, items: BoardItem[], pageId: string | null, at = (it: BoardItem) => it) {
  const now = Date.now();
  for (const c of cursors) {
    if (now - c.at > CURSOR_IDLE_MS || (c.pg ?? null) !== pageId) continue;
    const col = personColour(c.id);
    ctx.setTransform(dpr * v.z, 0, 0, dpr * v.z, dpr * v.x, dpr * v.y);
    ctx.strokeStyle = col;
    ctx.lineWidth = 2 / v.z;
    ctx.setLineDash([6 / v.z, 4 / v.z]);
    for (const u of c.sel) {
      const it = items.find((i) => i.u === u);
      if (!it) continue;
      const b = bounds(at(it)), pad = 4 / v.z;
      ctx.strokeRect(b[0] - pad, b[1] - pad, b[2] - b[0] + pad * 2, b[3] - b[1] + pad * 2);
    }
    ctx.setLineDash([]);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const x = c.x * v.z + v.x, y = c.y * v.z + v.y;
    ctx.fillStyle = col;
    ctx.beginPath(); // an arrow pointer, tip at (x, y)
    ctx.moveTo(x, y); ctx.lineTo(x, y + 16); ctx.lineTo(x + 4.5, y + 12); ctx.lineTo(x + 11, y + 12); ctx.closePath();
    ctx.fill();
    ctx.font = "12px -apple-system, BlinkMacSystemFont, \"Segoe UI\", sans-serif";
    ctx.textBaseline = "alphabetic";
    ctx.textAlign = "start";
    const w = ctx.measureText(c.name).width + 10;
    ctx.fillRect(x + 10, y + 14, w, 18);
    ctx.fillStyle = personInk(c.id);
    ctx.fillText(c.name, x + 15, y + 27);
  }
}

/** Sends at most every `ms`, and always the last one: a pointer that stops still is where it stopped. */
export function throttleLast<A extends unknown[]>(send: (...a: A) => void, ms = 80): (...a: A) => void {
  let at = 0, timer = 0, last: A | null = null;
  const fire = () => { timer = 0; at = performance.now(); if (last) { const a = last; last = null; send(...a); } };
  return (...a: A) => {
    last = a;
    if (timer) return;
    const wait = ms - (performance.now() - at);
    if (wait <= 0) fire(); else timer = window.setTimeout(fire, wait);
  };
}
