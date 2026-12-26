import type { BoardItem } from "./types";
import { fitClear, unionBox, type Box, type Clear, type View } from "./board.ts";
import { READ_ZOOM } from "./gridCards.ts";

/** A thing on a board worth stopping at on a phone: a chat card, a goal, a widget, a window, an automation or a notebook. */
export interface Place { item: BoardItem; kind: "chat" | "goal" | "widget" | "window" | "auto" | "notebook"; box: { x: number; y: number; w: number; h: number } }

const KINDS = new Set(["chat", "goal", "widget", "window", "auto", "notebook"]);
export const isPlace = (it: BoardItem) => KINDS.has(it.t);

/** The board's places in reading order: rows from the top, each left to right. Drawings, notes and frames are not places. */
export function placesOf(items: BoardItem[]): Place[] {
  const all = items.flatMap((item): Place[] => (isPlace(item) ? [{ item, kind: item.t as Place["kind"], box: { x: (item as { x: number }).x, y: (item as { y: number }).y, w: (item as { w: number }).w, h: (item as { h: number }).h } }] : []));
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

type Card = Place["box"];
const GAP = 12, OUT = 4; // px between a card and the bars or edge it stands clear of; and between one left out and the window's edge
/**
 * View `v`, one the app is about to go to by itself, moved so the window's edges cut as few `cards` as they can: each whole, or clearly
 * out of sight. What it goes to (`keep`) stays whole and clear of the bars, and it may come further out for the cards
 * round it, to 60% of the zoom asked for but not under `least`. With no `keep` (the zoom buttons) the zoom is as asked and what was in the middle stays in sight.
 * Never for a view someone moves by hand.
 */
export function wholeCards(v: View, cards: Card[], w: number, h: number, clear: Clear, keep?: Card, least = v.z): View {
  const c = w - clear.l - clear.r <= 84 || h - clear.t - clear.b <= 84 ? { l: 0, t: 0, r: 0, b: 0 } : clear;
  // One axis at a time: where the view is, how long the window is, and what of it the bars leave free.
  const axes = [{ at: "x", len: "w", full: w, lo: c.l, hi: w - c.r }, { at: "y", len: "h", full: h, lo: c.t, hi: h - c.b }] as const;
  const end = keep ? Math.min(v.z, Math.max(least, v.z * 0.6)) : v.z;
  let best = v, bestCost = Infinity;
  for (let z = v.z, k = 1; ; z = Math.max(end, z - v.z * 0.05), k = z / v.z) {
    const far = (1 - k) * 2.5; // further out is worth it for a cut card, not for nothing
    if (far >= bestCost) break;
    const mid = keep ? [keep.x + keep.w / 2, keep.y + keep.h / 2] : [0, 0], from = { x: v.x + mid[0]! * (v.z - z), y: v.y + mid[1]! * (v.z - z) };
    const range = axes.map((a) => {
      if (!keep) return [from[a.at] - (a.hi - a.lo) * 0.4, from[a.at] + (a.hi - a.lo) * 0.4];
      const lo = a.lo + GAP - keep[a.at] * z, hi = a.hi - GAP - (keep[a.at] + keep[a.len]) * z;
      return lo <= hi ? [Math.min(lo, from[a.at]), Math.max(hi, from[a.at])] : [from[a.at], from[a.at]]; // no room to spare: it stays where it was put
    }) as [number, number][];
    // Inside a frame bigger than the window, what counts is the cards in it.
    const on = keep ? mid : [(w / 2 - from.x) / z, (h / 2 - from.y) / z], round = (b: Card) => (b.w * z > w || b.h * z > h) && on[0]! >= b.x && on[0]! <= b.x + b.w && on[1]! >= b.y && on[1]! <= b.y + b.h;
    const near = cards.filter((b) => !round(b) && axes.every((a, i) => range[i]![1] + (b[a.at] + b[a.len]) * z > 0 && range[i]![0] + b[a.at] * z < a.full));
    const cost = (at: { x: number; y: number }) => {
      let n = far + (Math.abs(at.x - from.x) + Math.abs(at.y - from.y)) / (2 * (w + h));
      for (const b of near) {
        const x = at.x + b.x * z, y = at.y + b.y * z, X = x + b.w * z, Y = y + b.h * z;
        if (X <= 0 || Y <= 0 || x >= w || y >= h) continue;
        if (x < 0 || y < 0 || X > w || Y > h) n += 1;
        else if (x < c.l || y < c.t || X > w - c.r || Y > h - c.b) n += 0.5; // whole, but under a bar
      }
      return n;
    };
    let at = from, now = cost(from);
    for (const i of [0, 1, 0]) {
      const a = axes[i]!, stops = new Set(near.flatMap((b) => [a.lo + GAP - b[a.at] * z, a.hi - GAP - (b[a.at] + b[a.len]) * z, -OUT - (b[a.at] + b[a.len]) * z, a.full + OUT - b[a.at] * z]).filter((s) => s >= range[i]![0] && s <= range[i]![1]).map(Math.round));
      for (const s of stops) { const to = { ...at, [a.at]: s }, n = cost(to); if (n < now - 1e-6) { at = to; now = n; } }
    }
    if (now < bestCost) { best = k === 1 && at === from ? v : { ...at, z }; bestCost = now; }
    if (!(z > end)) break;
  }
  return best;
}
