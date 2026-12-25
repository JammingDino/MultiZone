// Drawing that could not be saved, kept on this device until it is. Each open board tab keeps its own copy, under its
// own key, so two windows never write over each other. Only what differs from the board as the app last had it is
// stored: an item both have is a short hash, which keeps a full board well inside the few MB a browser gives. Put back,
// it is a change to the board as it is by then, item by item: nothing drawn since is lost or covered.
import { keyOf, mergePages, take, tally, type Sent } from "./boardLive.ts";
import type { BoardPage } from "./boardPages.ts";
import type { BoardItem } from "./types.ts";

/** `sent`: what saves no answer came to added, and is not here any more; `sentPages`: the pages they went with. */
export interface Unsaved { items: (string | BoardItem)[]; gone: string[]; pages: BoardPage[]; basePages: BoardPage[]; sent?: string[]; sentPages?: BoardPage[][] }

const hashes = new WeakMap<BoardItem, string>();
/** 53 bits of what an item holds (cyrb53), worked out once per item: a change to an item makes a new one. */
function hashOf(it: BoardItem): string {
  const had = hashes.get(it);
  if (had) return had;
  const s = keyOf(it);
  let a = 0xdeadbeef, b = 0x41c6ce57;
  for (let i = 0; i < s.length; i++) { const c = s.charCodeAt(i); a = Math.imul(a ^ c, 2654435761); b = Math.imul(b ^ c, 1597334677); }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  const h = (4294967296 * (2097151 & b) + (a >>> 0)).toString(36);
  hashes.set(it, h);
  return h;
}

/** What was done since `base`, or null when that is nothing. `unheard`: what saves no answer came to did meanwhile, which one of them may have done to the board. */
export function packUnsaved(base: BoardItem[], basePages: BoardPage[], mine: BoardItem[], pages: BoardPage[], unheard?: Sent): Unsaved | null {
  const left = tally(base.map(hashOf)), put = new Set(unheard?.gone.map(hashOf));
  const items = mine.map((it) => (take(left, hashOf(it)) && !put.has(hashOf(it)) ? hashOf(it) : it)); // whole when it was put back: the board may be without it
  const here = tally(items.flatMap((x) => (typeof x === "string" ? [] : [hashOf(x)])));
  const sent = (unheard?.added ?? []).map(hashOf).filter((h) => !take(here, h));
  const gone = [...left].flatMap(([h, n]) => Array<string>(n).fill(h));
  const none = items.length === base.length && items.every((x, i) => x === hashOf(base[i]!)) && JSON.stringify(pages) === JSON.stringify(basePages);
  return none && !sent.length ? null : { items, gone, pages, basePages, ...(unheard?.pages.length && { sent, sentPages: unheard.pages }) };
}

/** What was kept, done again to the board as it is `now`: mine in my order, with what was added since on top. */
export function applyUnsaved(kept: Unsaved, now: BoardItem[], nowPages: BoardPage[]): { items: BoardItem[]; pages: BoardPage[] } {
  const pool = new Map<string, BoardItem[]>();
  for (const it of now) { const l = pool.get(hashOf(it)); if (l) l.push(it); else pool.set(hashOf(it), [it]); }
  const pull = (h: string) => pool.get(h)?.shift();
  const had = kept.items.map((x) => (typeof x === "string" ? pull(x) : x)); // one no longer there was taken away or changed since
  kept.gone.forEach(pull);
  for (const x of kept.items) if (typeof x !== "string") pull(hashOf(x)); // it did land: only the answer was lost
  kept.sent?.forEach(pull); // what one that landed had put there, and was changed or rubbed out after
  const since = new Set([...pool.values()].flat());
  return { items: [...had.filter((x) => !!x), ...now.filter((it) => since.has(it))], pages: mergePages(kept.sentPages?.find((p) => JSON.stringify(p) === JSON.stringify(nowPages)) ?? kept.basePages, kept.pages, nowPages) };
}

const prefix = (boardId: string) => `mz.board.unsaved.${boardId}.`;
/** A name for one open tab's copy. */
export const unsavedKey = (boardId: string) => prefix(boardId) + Math.random().toString(36).slice(2);
export const readUnsaved = (key: string): string | null => { try { return localStorage.getItem(key); } catch { return null; } };
/** Keep it (null: there is nothing to keep). False when this device has no room, or keeps nothing; an older copy then stays. */
export const keepUnsaved = (key: string, kept: Unsaved | null): boolean => {
  try { if (kept) localStorage.setItem(key, JSON.stringify(kept)); else localStorage.removeItem(key); return true; } catch { return !kept; }
};
/** The copies left by tabs that are gone. One still open holds a lock by its key's name, and saves its own. */
export async function leftUnsaved(boardId: string): Promise<string[]> {
  let keys: string[];
  try { keys = Object.keys(localStorage).filter((k) => k.startsWith(prefix(boardId))); } catch { return []; }
  if (!keys.length) return keys;
  const open = new Set((await navigator.locks?.query().catch(() => null))?.held?.map((l) => l.name)); // no locks over plain http: then all of them, and the merge sorts it out
  return keys.filter((k) => !open.has(k));
}
/** Copies that are saved by now, or are in another copy: gone, unless their tab has written a newer one since it was read. */
export const dropUnsaved = (read: Map<string, string>) => { for (const [k, raw] of read) if (readUnsaved(k) === raw) keepUnsaved(k, null); };
/** The board is deleted: what was waiting for it goes too, also what a joined board kept for its host. */
export function forgetUnsaved(boardId: string) {
  try { for (const k of Object.keys(localStorage)) if (k.startsWith(prefix(boardId)) || k === `mz.board.offline.${boardId}`) localStorage.removeItem(k); } catch { /* private window */ }
}
