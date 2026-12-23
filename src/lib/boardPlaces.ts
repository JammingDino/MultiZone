import type { BoardItem } from "./types";
import { fitClear, unionBox, type Box, type Clear, type View } from "./board.ts";
import { READ_ZOOM } from "./gridCards.ts";

/** A thing on a board worth stopping at on a phone: a chat card, a goal, a widget, a window, an automation or a notebook. */
export interface Place { item: BoardItem; kind: "chat" | "goal" | "widget" | "window" | "auto" | "notebook"; box: { x: number; y: number; w: number; h: number } }

const KINDS = new Set(["chat", "goal", "widget", "window", "auto", "notebook"]);

/** The board's places in reading order: rows from the top, each left to right. Drawings, notes and frames are not places. */
export function placesOf(items: BoardItem[]): Place[] {
  const all = items.flatMap((item): Place[] => (KINDS.has(item.t) ? [{ item, kind: item.t as Place["kind"], box: { x: (item as { x: number }).x, y: (item as { y: number }).y, w: (item as { w: number }).w, h: (item as { h: number }).h } }] : []));
  all.sort((a, b) => a.box.y - b.box.y || a.box.x - b.box.x);
  const out: Place[] = [];
  while (all.length) { // a row: whatever starts within half a card's height of the first one left
    const top = all[0]!, row = all.filter((p) => p.box.y < top.box.y + top.box.h / 2);
    row.sort((a, b) => a.box.x - b.box.x);
    out.push(...row);
    for (const p of row) all.splice(all.indexOf(p), 1);
  }
  return out;
}

const fromLeft = (b: Box, h: number, clear: Clear, z: number): View => ({ z, x: clear.l + 24 - b[0] * z, y: clear.t + 24 + Math.max(0, (h - clear.t - clear.b - 48 - (b[3] - b[1]) * z) / 2) - b[1] * z });

/** Things whose words stay the size they are however close the view: closer only gives them more room. */
const ROOMY = new Set(["chat", "window", "widget", "notebook"]);
/**
 * Where a board opens when it was not seen on this device before (`fit`: with all of it in sight, so what comes after it, its
 * review cards, may be taken in too). On a phone, or where all of it is too far out to know anything by, its first thing.
 */
export function firstView(items: BoardItem[], w: number, h: number, clear: Clear, ui = 1, phone = false): { v: View; fit?: number } {
  const cap = (items.length <= 3 && items.every((it) => ROOMY.has(it.t)) ? 1.5 : 1) * ui, all = fitClear(items, w, h, clear, 24, cap), first = placesOf(items)[0], b = unionBox(items);
  if (first && (phone || all.z < 0.25 * ui)) return { v: placeView(first, w, h, clear, ui) };
  const tall = b ? Math.min(READ_ZOOM * ui, (h - clear.t - clear.b - 48) / Math.max(1, b[3] - b[1])) : 0; // a wide drawing on a phone: as big as it is read at, from its left, not a strip across an empty screen
  if (b && phone && all.z < tall * 0.75) return { v: fromLeft(b, h, clear, tall) };
  return { v: all, fit: cap };
}
/** Whether `v`, as a board was left, is so far out that all of it takes less than half the screen each way: it opens as if for the first time. */
export const leftFar = (v: View, items: BoardItem[], w: number, h: number, clear: Clear, ui = 1) => items.length > 0 && v.z < fitClear(items, w, h, clear, 24, ui).z / 2;

/** The view that shows the whole of place `p` as large as the bars over a w × h screen allow (never past 120%, `ui` times that where the app is so much bigger). */
export const placeView = (p: Place, w: number, h: number, clear: Clear, ui = 1): View => fitClear([p.item], w, h, clear, 12, 1.2 * ui);
