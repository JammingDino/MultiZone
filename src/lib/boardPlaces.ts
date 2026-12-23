import type { BoardItem } from "./types";
import { fitClear, unionBox, type Clear, type View } from "./board.ts";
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
  return { z: least, x: clear.l + 24 - b[0] * least, y: clear.t + 24 + Math.max(0, (h - clear.t - clear.b - 48 - (b[3] - b[1]) * least) / 2) - b[1] * least };
}

/** The view that shows the whole of place `p` as large as the bars over a w × h screen allow (never past 120%, `ui` times that where the app is so much bigger). */
export const placeView = (p: Place, w: number, h: number, clear: Clear, ui = 1): View => fitClear([p.item], w, h, clear, 12, 1.2 * ui);
