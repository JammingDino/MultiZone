import * as api from "@/lib/tauri";
import { cleanItems } from "@/lib/board";
import { isLight } from "@/lib/ink";
import { applySteps, normPages, openLists, splitPages } from "@/lib/boardPages";
import type { Board, BoardItem } from "@/lib/types";
import { setPictureSource } from "@/components/Board/paint";
export { boardPng } from "@/components/Board/exportPng";

// A saved board read to be drawn, for an agent's picture of it and the sidebar's small ones: loaded when first wanted.
setPictureSource((hash) => api.getBoardPicture(hash).then((p) => p.src)); // boards are read with their pictures beside them

let last: { id: string; rev: number; wire: BoardItem[] } | null = null; // the board drawn last, as the app had it

/** A board to draw a picture of: its items by page. */
export async function boardToDraw(id: string): Promise<{ b: Board; pages: BoardItem[][] }> {
  // From the list a tab has open, or the one drawn last time, and only what changed since: the same objects, whose
  // outlines are made already. A full board read whole and made afresh took most of a second.
  const base = openLists.get(id)?.() ?? (last?.id === id ? last : null);
  let b = await api.getBoard(id, base ? { rev: base.rev, of: base.wire.length } : undefined);
  const since = b.itemsSince && base && applySteps(base.wire, b.itemsSince);
  if (b.itemsSince && !since) b = await api.getBoard(id);
  const wire = since || b.items || [];
  last = { id, rev: b.updatedAt, wire };
  return { b, pages: splitPages(cleanItems(wire), normPages(b.pages)) };
}

/** The ink and the paper a picture of it is drawn in: the theme's, or what goes with its own paper. */
export function boardColours(b: Pick<Board, "paperColor">): { ink: string; bg: string } {
  const light = isLight(b.paperColor), css = getComputedStyle(document.documentElement);
  return {
    ink: light === null ? css.getPropertyValue("--color-text").trim() || "#000" : light ? "#111827" : "#e5e7eb",
    bg: b.paperColor || css.getPropertyValue("--color-bg").trim() || "#fff",
  };
}
