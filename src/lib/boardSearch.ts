import type { BoardItem } from "./types.ts";

// Searching a board for words (the original's Ctrl+F): over what text boxes, notes, maths, shape labels, frame names, symbols, dimensions and graph functions say.
import { fold } from "./foldText.ts";

/** What an item says, for searching. */
export const textOf = (it: BoardItem): string => (it.t === "graph" ? it.fns.join("\n") : "s" in it && typeof it.s === "string" ? it.s : "");

/** A hit: the item (by page and place), and, for words found inside a PDF page's picture, where they sit on the board as [x, y, w, h]. */
export interface Hit { page: number; i: number; rects?: [number, number, number, number][] }

/** A hit's box on the page's picture (fractions of its width and height) as board units, for a picture at (x, y) w by h. */
export const rectOnBoard = (it: { x: number; y: number; w: number; h: number; cr?: [number, number, number, number] }, r: { x: number; y: number; w: number; h: number }): [number, number, number, number] => {
  const [l, t, rt, b] = it.cr ?? [0, 0, 1, 1]; // a cropped picture shows only part of the page
  const [fx, fy] = [(r.x - l) / (rt - l), (r.y - t) / (b - t)];
  return [it.x + fx * it.w, it.y + fy * it.h, (r.w / (rt - l)) * it.w, (r.h / (b - t)) * it.h];
};

/** Every item (by page and place) whose words contain `q`, ignoring case, in reading order: page by page, then as drawn. */
export function findText(pages: BoardItem[][], q: string): Hit[] {
  const w = fold(q.trim());
  if (!w) return [];
  const out: Hit[] = [];
  pages.forEach((items, page) => items.forEach((it, i) => { if (fold(textOf(it)).includes(w)) out.push({ page, i }); }));
  return out;
}

/** What was found, as the board is now; words inside a PDF page's picture are kept as they were found. */
export const hitsNow = (was: Hit[], pages: BoardItem[][], q: string): Hit[] => [...findText(pages, q), ...was.filter((h) => h.rects && pages[h.page]?.[h.i]?.t === "image")];

/** Which of `now` comes after (`d` 1) or before (-1) the one shown, `was[n]`; -1 with none left. */
export function nextHit(was: Hit[], n: number, d: number, now: Hit[]): number {
  const at = was[n];
  if (!now.length || !at) return now.length ? 0 : -1;
  let from = at.rects ? now.indexOf(at) : now.findIndex((h) => h.rects || h.page > at.page || (h.page === at.page && h.i >= at.i));
  if (from < 0) from = now.length;
  const gone = d > 0 && now.length < was.length; // the one shown was deleted: the next is in its place
  return (from + (gone ? 0 : d) + now.length) % now.length;
}

/** Where a passage found elsewhere is on the board: the item that holds the most of `words`, the first of them from item `id` on; without words, that item. */
export function placeOf(pages: BoardItem[][], id: string, words: string[] = []): Hit | null {
  const all = pages.flatMap((items, page) => items.map((it, i) => ({ page, i, it }))), from = all.findIndex(({ it }) => "id" in it && it.id === id);
  const w = words.map((x) => x.toLowerCase()), n = ({ it }: { it: BoardItem }) => { const s = textOf(it).toLowerCase(); return w.filter((x) => s.includes(x)).length; };
  let best = all[from], most = best ? n(best) : 0;
  for (const h of [...all.slice(Math.max(0, from)), ...all.slice(0, Math.max(0, from))]) { const k = n(h); if (k > most) { best = h; most = k; } }
  return best ? { page: best.page, i: best.i } : null;
}
