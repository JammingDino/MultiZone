import type { BoardItem } from "./types.ts";

// Searching a board for words (the original's Ctrl+F): over what text boxes, notes, maths, shape labels, frame names, symbols, dimensions and graph functions say.

/** What an item says, for searching. */
export const textOf = (it: BoardItem): string => (it.t === "graph" ? it.fns.join("\n") : "s" in it && typeof it.s === "string" ? it.s : "");

export interface Hit { page: number; i: number }

/** Every item (by page and place) whose words contain `q`, ignoring case, in reading order: page by page, then as drawn. */
export function findText(pages: BoardItem[][], q: string): Hit[] {
  const w = q.trim().toLowerCase();
  if (!w) return [];
  const out: Hit[] = [];
  pages.forEach((items, page) => items.forEach((it, i) => { if (textOf(it).toLowerCase().includes(w)) out.push({ page, i }); }));
  return out;
}
