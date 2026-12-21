import type { BoardItem } from "./types";
import { fitView, type View } from "./board.ts";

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

/** The view that shows place `p` as large as the free part of a w × h screen allows (never past 120%): `top` and `bottom` are the bars over it. */
export function placeView(p: Place, w: number, h: number, top = 0, bottom = 0): View {
  if (p.kind === "auto") return { x: 12 - p.box.x, y: top + 12 - p.box.y, z: 1 }; // nodes and their buttons are only finger-sized at 100%: its start, and the rest is a pan away
  const v = fitView([p.item], w, Math.max(120, h - top - bottom), 12, 1.2);
  return { ...v, y: v.y + top };
}
