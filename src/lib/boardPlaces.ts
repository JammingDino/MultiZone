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
 * review cards, may be taken in too). On a phone, or where all of it is too far out to know anything by, its first thing (`first`),
 * unless the rest comes with it at close to the same size.
 */
export function firstView(items: BoardItem[], w: number, h: number, clear: Clear, ui = 1, phone = false): { v: View; fit?: number; first?: Place["box"]; column?: { v: View; first: Place["box"] } } {
  const cap = (items.length <= 3 && items.every((it) => ROOMY.has(it.t)) ? 1.5 : 1) * ui, all = fitClear(items, w, h, clear, 24, cap), first = placesOf(items)[0], b = unionBox(items);
  if (first && (phone || all.z < 0.25 * ui)) {
    const v = placeView(first, w, h, clear, ui);
    if (!phone) return { v, first: first.box, column: columnView(placesOf(items), v, w, h, clear, ui) };
    // goals say their name and state at any size, so a column of them is all shown down to half size
    const near = items.every((it) => it.t === "goal" || (it.t === "widget" && it.kind === "goal")) ? Math.min(v.z * 0.8, 0.5 * ui) : v.z * 0.8;
    if (items.length === 1 || all.z < near) return { v, first: first.box };
  }
  const tall = b ? Math.min(READ_ZOOM * ui, (h - clear.t - clear.b - 48) / Math.max(1, b[3] - b[1])) : 0; // a wide drawing on a phone: as big as it is read at, from its left, not a strip across an empty screen
  if (b && phone && all.z < tall * 0.75) return { v: fromLeft(b, h, clear, tall) };
  return { v: all, fit: cap };
}
/**
 * On a computer, the first place `v` and what stands under it, as many as fit at two thirds of its size or more; nothing
 * where nothing does. For where the first alone leaves one of them half behind the bars (`halfSeen`).
 */
function columnView([first, ...rest]: Place[], v: View, w: number, h: number, clear: Clear, ui: number): { v: View; first: Place["box"] } | undefined {
  const f = first!.box, column = [first!.item];
  let out: { v: View; first: Place["box"] } | undefined;
  for (const p of rest) {
    if (p.box.x >= f.x + f.w || p.box.x + p.box.w <= f.x) continue;
    column.push(p.item);
    const to = fitClear(column, w, h, clear, 12, v.z), [x, y, x1, y1] = unionBox(column)!;
    if (to.z < Math.max(v.z * 2 / 3, Math.min(v.z, 0.25 * ui))) break;
    out = { v: to, first: { x, y, w: x1 - x, h: y1 - y } };
  }
  return out;
}
/** How many of `cards` view `v` shows only part of: cut by the window's edge, or partly under a bar. */
export const halfSeen = (v: View, cards: Place["box"][], w: number, h: number, c: Clear) => cards.filter((b) => {
  const x = v.x + b.x * v.z, y = v.y + b.y * v.z, X = x + b.w * v.z, Y = y + b.h * v.z;
  return X > 0 && Y > 0 && x < w && y < h && (x < c.l || y < c.t || X > w - c.r || Y > h - c.b);
}).length;
/** Whether `v`, as a board was left, is so far out that all of it takes less than half the screen each way: it opens as if for the first time. */
export const leftFar = (v: View, items: BoardItem[], w: number, h: number, clear: Clear, ui = 1) => items.length > 0 && v.z < fitClear(items, w, h, clear, 24, ui).z / 2;

/** A page's view as it was left by hand, in a window of `win` px where the app was `ui` times its size. */
export interface LeftView extends View { ui?: number; win?: [number, number] }
const sameWindow = (a: LeftView["win"], b: LeftView["win"]) => !a || !b || a.every((n, i) => n > b[i]! * 0.75 && b[i]! > n * 0.75); // give or take a phone's address bar; one left before windows were kept is of any
/** Of the views a page was left at, the one left in a window like `win`: another window shows other things, a phone's a corner of them. */
export const leftIn = (kept: unknown, win: [number, number]) => ([kept].flat() as (LeftView | undefined)[]).find((v) => !!v && [v.x, v.y, v.z].every(Number.isFinite) && v.z > 0 && sameWindow(v.win, win));
/** `kept` with `v` as the view for windows like its own; the last few others stay for theirs. */
export const leaveIn = (kept: unknown, v: LeftView): LeftView[] => [v, ...([kept].flat() as (LeftView | undefined)[]).filter((o): o is LeftView => !!o && !sameWindow(o.win, v.win))].slice(0, 4);

/** The view that shows the whole of place `p` as large as the bars over a w × h screen allow (never past 120%, `ui` times that where the app is so much bigger). */
export const placeView = (p: Place, w: number, h: number, clear: Clear, ui = 1): View => fitClear([p.item], w, h, clear, 12, 1.2 * ui);

type Card = Place["box"];
const GAP = 12, OUT = 4; // px between a card and the bars or edge it stands clear of; and between one left out and the window's edge

interface Axis { at: "x" | "y"; len: "w" | "h"; full: number; lo: number; hi: number }
/** The first of the sorted `list` that `is` true of, its length for none; `is` must stay true from there on. */
function firstAt(list: Float64Array, is: (s: number) => boolean): number {
  let lo = 0, hi = list.length;
  while (lo < hi) { const m = (lo + hi) >> 1; if (is(list[m]!)) hi = m; else lo = m + 1; }
  return lo;
}
/**
 * What `cards` cost (1 each cut by the edge, half for one under a bar) with the view at each of `stops` along axis `a`, the
 * other axis `o` staying at `held`. Each card finds the stretches of stops it is seen, whole and clear in: adding it up
 * stop by stop took a quarter of a second on a board of 2,000.
 */
function cardCosts(stops: Float64Array, cards: Card[], z: number, a: Axis, o: Axis, held: number): Float64Array {
  const d = new Float64Array(stops.length + 1), add = (i: number, j: number, n: number) => { if (i < j) { d[i] += n; d[j] -= n; } };
  for (const b of cards) {
    const p = held + b[o.at] * z, P = p + b[o.len] * z;
    if (P <= 0 || p >= o.full) continue;
    const start = b[a.at] * z, size = b[a.len] * z, i = firstAt(stops, (s) => s + start + size > 0), j = firstAt(stops, (s) => s + start >= a.full);
    add(i, j, 1);
    if (p < 0 || P > o.full) continue;
    const wi = Math.max(i, firstAt(stops, (s) => s + start >= 0)), wj = Math.min(j, firstAt(stops, (s) => s + start + size > a.full));
    add(wi, wj, -0.5);
    if (p < o.lo || P > o.hi) continue;
    add(Math.max(wi, firstAt(stops, (s) => s + start >= a.lo)), Math.min(wj, firstAt(stops, (s) => s + start + size > a.hi)), -0.5);
  }
  for (let i = 1; i < stops.length; i++) d[i] += d[i - 1]!;
  return d;
}
/**
 * View `v`, one the app is about to go to by itself, moved so the window's edges cut as few `cards` as they can: each whole, or clearly
 * out of sight. What it goes to (`keep`) stays whole and clear of the bars, and it may come further out for the cards
 * round it, to 60% of the zoom asked for but not under `least`.
 * Never for a view someone moves by hand or with the zoom buttons: that stays about its middle.
 * `held`: `keep` goes no further right or down.
 */
export function wholeCards(v: View, cards: Card[], w: number, h: number, clear: Clear, keep: Card, least = v.z, held = false): View {
  const c = w - clear.l - clear.r <= 84 || h - clear.t - clear.b <= 84 ? { l: 0, t: 0, r: 0, b: 0 } : clear;
  // One axis at a time: where the view is, how long the window is, and what of it the bars leave free.
  const axes = [{ at: "x", len: "w", full: w, lo: c.l, hi: w - c.r }, { at: "y", len: "h", full: h, lo: c.t, hi: h - c.b }] as const;
  const end = Math.min(v.z, Math.max(least, v.z * 0.6)), mid = [keep.x + keep.w / 2, keep.y + keep.h / 2] as const;
  let best = v, bestCost = Infinity;
  for (let z = v.z, k = 1; ; z = Math.max(end, z - v.z * 0.05), k = z / v.z) {
    const far = (1 - k) * 2.5; // further out is worth it for a cut card, not for nothing
    if (far >= bestCost) break;
    const from = { x: v.x + mid[0] * (v.z - z), y: v.y + mid[1] * (v.z - z) };
    const range = axes.map((a) => {
      const lo = a.lo + GAP - keep[a.at] * z, hi = a.hi - GAP - (keep[a.at] + keep[a.len]) * z;
      return lo <= hi ? [Math.min(lo, from[a.at]), held ? from[a.at] : Math.max(hi, from[a.at])] : [from[a.at], from[a.at]]; // no room to spare: it stays where it was put
    }) as [number, number][];
    // Inside a frame bigger than the window, what counts is the cards in it.
    const round = (b: Card) => (b.w * z > w || b.h * z > h) && mid[0] >= b.x && mid[0] <= b.x + b.w && mid[1] >= b.y && mid[1] <= b.y + b.h;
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
    let at = from, now = cost(from), moved = false;
    for (const i of [0, 1, 0]) {
      const a = axes[i]!, o = axes[1 - i]!, stops = new Set<number>(), [min, max] = range[i]!;
      const stop = (s: number) => { if (s >= min && s <= max) stops.add(Math.round(s)); };
      for (const b of near) {
        const start = b[a.at] * z, end = (b[a.at] + b[a.len]) * z;
        stop(a.lo + GAP - start); stop(a.hi - GAP - end); stop(-OUT - end); stop(a.full + OUT - start);
      }
      const sorted = Float64Array.from(stops).sort(), cards = cardCosts(sorted, near, z, a, o, at[o.at]), there = at[a.at], other = Math.abs(at[o.at] - from[o.at]);
      for (const s of stops) {
        const n = far + (Math.abs(s - from[a.at]) + other) / (2 * (w + h)) + cards[firstAt(sorted, (t) => t >= s)]!;
        if (s !== there && n < now - 1e-6) { at = { ...at, [a.at]: s }; now = n; if (i) moved = true; }
      }
      if (i && !moved) break; // the first axis again would find what it found
    }
    if (now < bestCost) { best = k === 1 && at === from ? v : { ...at, z }; bestCost = now; }
    if (!(z > end)) break;
  }
  return best;
}
/**
 * `wholeCards` for a board as it opens on `keep`, its first thing. Moved right or down, that shows only empty board: done
 * where it puts a neighbour neatly out of sight, not where it pushes away whole cards to save one from a bar.
 */
export function openingView(v: View, cards: Card[], w: number, h: number, clear: Clear, keep: Card, least = v.z): View {
  const whole = (at: View) => cards.filter((b) => { const x = at.x + b.x * at.z, y = at.y + b.y * at.z; return x >= clear.l && y >= clear.t && x + b.w * at.z <= w - clear.r && y + b.h * at.z <= h - clear.b; }).length;
  const free = wholeCards(v, cards, w, h, clear, keep, least), held = wholeCards(v, cards, w, h, clear, keep, least, true);
  return whole(held) > whole(free) ? held : free;
}
