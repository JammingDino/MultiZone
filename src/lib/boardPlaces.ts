import type { BoardItem } from "./types";
import { fitClear, unionBox, type Box, type Clear, type View } from "./board.ts";
import { READ_ZOOM } from "./gridCards.ts";

/** A thing on a board worth stopping at on a phone: a chat card, a goal, a widget, a window or an automation. */
export interface Place { item: BoardItem; kind: "chat" | "goal" | "widget" | "window" | "auto"; box: { x: number; y: number; w: number; h: number } }

const KINDS = new Set(["chat", "goal", "widget", "window", "auto"]);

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

/**
 * Where a board opens the first time, when the notebook beside it (`clear`; `bare`: without it) is what would make all of it too
 * small to read: at reading size from its left, the rest a pan away. `null`: all of it, as ever.
 */
export function openingView(items: BoardItem[], w: number, h: number, clear: Clear, bare: Clear, ui = 1): View | null {
  const least = READ_ZOOM * ui, b = unionBox(items), all = fitClear(items, w, h, clear, 24, ui).z, was = fitClear(items, w, h, bare, 24, ui).z;
  if (!b || all >= least || was <= all || was < least * 0.75) return null; // a big board is an overview with or without it
  return fromLeft(b, h, clear, least);
}
const fromLeft = (b: Box, h: number, clear: Clear, z: number): View => ({ z, x: clear.l + 24 - b[0] * z, y: clear.t + 24 + Math.max(0, (h - clear.t - clear.b - 48 - (b[3] - b[1]) * z) / 2) - b[1] * z });

/**
 * Where the view goes as the notebook opens beside a board (`clear`; `bare`: before it) that was all in sight at `v`: all of it
 * again in what is left, or from its left at half size, never nearer. `null`: nothing of it goes under, or the view was in the midst of it.
 */
export function besideView(items: BoardItem[], w: number, h: number, v: View, clear: Clear, bare: Clear, ui = 1): View | null {
  const b = unionBox(items);
  if (!b) return null;
  const x0 = b[0] * v.z + v.x, x1 = b[2] * v.z + v.x, y0 = b[1] * v.z + v.y, y1 = b[3] * v.z + v.y;
  if (x0 < bare.l - 1 || x1 > w - bare.r + 1 || y0 < bare.t - 1 || y1 > h - bare.b + 1 || (x0 >= clear.l && x1 <= w - clear.r)) return null;
  const to = fitClear(items, w, h, clear, 24, v.z), least = Math.min(v.z, 0.5 * ui);
  return to.z >= least ? { ...to, y: (y0 + y1) / 2 - ((b[1] + b[3]) / 2) * to.z } : fromLeft(b, h, clear, least);
}

/** Things whose words stay the size they are however close the view: closer only gives them more room. */
const ROOMY = new Set(["chat", "window", "widget"]);
/**
 * Where a board opens when it was not seen on this device before (`fit`: with all of it in sight, so what comes after it, its
 * review cards, may be taken in too). On a phone, or where all of it is too far out to know anything by, its first thing.
 */
export function firstView(items: BoardItem[], w: number, h: number, clear: Clear, bare: Clear, ui = 1, phone = false): { v: View; fit?: number } {
  const cap = (items.length <= 3 && items.every((it) => ROOMY.has(it.t)) ? 1.5 : 1) * ui, all = fitClear(items, w, h, clear, 24, cap), first = placesOf(items)[0], b = unionBox(items);
  if (first && (phone || all.z < 0.25 * ui)) return { v: placeView(first, w, h, clear, ui) };
  const tall = b ? Math.min(READ_ZOOM * ui, (h - clear.t - clear.b - 48) / Math.max(1, b[3] - b[1])) : 0; // a wide drawing on a phone: as big as it is read at, from its left, not a strip across an empty screen
  if (b && phone && all.z < tall * 0.75) return { v: fromLeft(b, h, clear, tall) };
  const beside = openingView(items, w, h, clear, bare, ui);
  return beside ? { v: beside } : { v: all, fit: cap };
}
/** Whether `v`, as a board was left, is so far out that all of it takes less than half the screen each way: it opens as if for the first time. */
export const leftFar = (v: View, items: BoardItem[], w: number, h: number, clear: Clear, ui = 1) => items.length > 0 && v.z < fitClear(items, w, h, clear, 24, ui).z / 2;

/** The view that shows the whole of place `p` as large as the bars over a w × h screen allow (never past 120%, `ui` times that where the app is so much bigger). */
export const placeView = (p: Place, w: number, h: number, clear: Clear, ui = 1): View => fitClear([p.item], w, h, clear, 12, 1.2 * ui);
