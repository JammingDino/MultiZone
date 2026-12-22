import type { BoardItem } from "./types";
import { fitClear, type Clear, type View } from "./board.ts";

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

/** The view that shows the whole of place `p` as large as the bars over a w × h screen allow (never past 120%, `ui` times that where the app is so much bigger). */
export const placeView = (p: Place, w: number, h: number, clear: Clear, ui = 1): View => fitClear([p.item], w, h, clear, 12, 1.2 * ui);
