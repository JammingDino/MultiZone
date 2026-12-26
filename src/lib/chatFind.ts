// Find in a chat (Ctrl+F): the thread draws only the turns near the view (lib/threadWindow.ts), so the browser's own
// find sees only those. This searches every turn's text in the store and the thread draws and centres each hit.
import { create } from "zustand";
import { backToComposer } from "./keyboard.ts";

/** The chat the find bar is open on (one at a time), what it looks for, and which hit is current. */
export const useFind = create<{ chatId: string | null; query: string; at: number; opened: number }>(() => ({ chatId: null, query: "", at: 0, opened: 0 }));

/** Opens the bar on a chat (Ctrl+F, the pane menu, the palette, POST /api/layout/show `@find:<chat id>[:words]`). */
export function openFind(chatId: string, query?: string): void {
  useFind.setState((s) => ({ chatId, query: query ?? (s.chatId === chatId ? s.query : ""), at: 0, opened: s.opened + 1 }));
}
export function closeFind(): void {
  const { chatId } = useFind.getState();
  useFind.setState({ chatId: null });
  if (chatId) backToComposer(chatId);
}

export type FindHit = { unit: number; k: number };

/** Every place `query` occurs, case aside, in each turn's text, in order: the turn and which occurrence in it. */
export function findHits(texts: string[], query: string): FindHit[] {
  const q = query.trim().toLowerCase();
  const out: FindHit[] = [];
  if (!q) return out;
  texts.forEach((t, unit) => {
    const low = t.toLowerCase();
    for (let i = low.indexOf(q), k = 0; i >= 0; i = low.indexOf(q, i + q.length), k++) out.push({ unit, k });
  });
  return out;
}

/** The hit after (or before) `at`, going round at the ends. */
export const stepHit = (at: number, by: number, count: number) => (count ? (((at + by) % count) + count) % count : 0);

/** Where `query` occurs, case aside, in the text nodes under `root`, as ranges to highlight. */
export function rangesIn(root: Node, query: string): Range[] {
  const q = query.trim().toLowerCase(), out: Range[] = [];
  if (!q) return out;
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n = walk.nextNode(); n; n = walk.nextNode()) {
    if (n.parentElement?.closest(".mz-stuck-head")) continue; // a table's headings again
    const low = (n.nodeValue ?? "").toLowerCase();
    for (let i = low.indexOf(q); i >= 0; i = low.indexOf(q, i + q.length)) {
      const r = document.createRange();
      r.setStart(n, i);
      r.setEnd(n, i + q.length);
      out.push(r);
    }
  }
  return out;
}
