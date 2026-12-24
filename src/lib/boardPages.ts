// Board pages and replay (Workings phase 6). A board's items are one list; an item's `pg` names its
// page (none = the first), and the canvas only ever holds the page in front, so every index in
// BoardTab stays an index into that page's items.
import type { BoardItem } from "@/lib/types";

export interface BoardPage { id: string; name: string }

/** A board with no pages is one page. */
export const normPages = (p?: BoardPage[] | null): BoardPage[] => (p && p.length ? p : [{ id: "p1", name: "Page 1" }]);

export const newPageId = () => `p${Math.random().toString(36).slice(2, 8)}`;

/** The name a page shows: its own, or "Page N". */
export const pageName = (p: BoardPage, i: number) => p.name.trim() || `Page ${i + 1}`;

/** The items of each page, in order; an item with no `pg`, or one naming a page that is gone, is on the first. */
export function splitPages(items: BoardItem[], pages: BoardPage[]): BoardItem[][] {
  const out: BoardItem[][] = pages.map(() => []);
  for (const it of items) {
    const at = it.pg ? pages.findIndex((p) => p.id === it.pg) : -1;
    out[Math.max(0, at)].push(it);
  }
  return out;
}

const placed = new WeakMap<BoardItem, BoardItem>();
/** The item as it is stored on page `id` (none: the first). The same object each time, so a save can tell what has not changed. */
export function onPage(it: BoardItem, id: string | undefined): BoardItem {
  if (it.pg === id) return it;
  const had = placed.get(it);
  if (had && had.pg === id) return had;
  const { pg: _gone, ...rest } = it, to = (id === undefined ? rest : { ...rest, pg: id }) as BoardItem;
  placed.set(it, to);
  return to;
}
/** One list again; the first page's items carry no `pg`, so a board of one page is as it always was. */
export function joinPages(lists: BoardItem[][], pages: BoardPage[]): BoardItem[] {
  return lists.length === 1 && lists[0].every((it) => it.pg === undefined) ? lists[0] : lists.flatMap((l, i) => l.map((it) => onPage(it, i ? pages[i].id : undefined)));
}

/** A list as a tab holds it: page by page, the first page's items without their `pg` (a notebook writes it on them). What the
 * app has must be compared like that, or nothing on page 1 is found again and the old write-up stays under the new one. */
export const asHeld = (items: BoardItem[], pages: BoardPage[]) => joinPages(splitPages(items, pages), pages);

/**
 * The list `now`, said by what the app has (`was`, in its order): [start, count] for a run of its items, the item itself
 * where it is new or changed. An item is never changed in place, so the same object is the same item: a pen stroke on a
 * board of many MB is one item to write out and send.
 */
export function deltaOf(was: BoardItem[], now: BoardItem[]): ([number, number] | BoardItem)[] {
  const at = new Map(was.map((it, i) => [it, i])), out: ([number, number] | BoardItem)[] = [];
  let run: [number, number] | null = null;
  for (const it of now) {
    const i = at.get(it);
    if (i === undefined) { out.push(it); run = null; }
    else if (run && i === run[0] + run[1]) run[1]++;
    else out.push((run = [i, 1]));
  }
  return out;
}

/**
 * The list `was` (as the app had it at the revision asked about) after each of `steps` in turn, the app's `itemsSince`:
 * the same runs and new items a save sends. What stayed is the very object it was, so nothing that did not change is
 * painted or compared again. Null when a step does not fit the list: read the board whole.
 */
export function applySteps(was: BoardItem[], steps: ([number, number] | BoardItem)[][]): BoardItem[] | null {
  let l = was;
  for (const d of steps) {
    const out: BoardItem[] = [];
    for (const x of d) {
      if (!Array.isArray(x)) { out.push(x); continue; }
      const [s, n] = x;
      if (!Number.isInteger(s) || !Number.isInteger(n) || s < 0 || n < 0 || s + n > l.length) return null;
      for (let i = s; i < s + n; i++) out.push(l[i]);
    }
    l = out;
  }
  return l;
}

/** The item each board is to open at (its id, and the words looked for near it), until its tab has gone there; "mz-board-show" tells a tab already open. */
export const placeWanted = new Map<string, { item: string; words?: string[] }>();

/** The boards open in a tab, each with the list it has from the app and that list's revision (none while shared). */
export const openLists = new Map<string, () => { rev: number; wire: BoardItem[] } | null>();

/** What a save sends, with half an emoji as "\ufffd": the app refuses JSON holding one, so the board could not be saved again. */
export function wellFormed<T>(sent: T): T {
  const text = JSON.stringify(sent); // which writes a half, and nothing else that is in a board, as \ud83d
  return /\\ud[89a-f]/.test(text) ? JSON.parse(text, (_, v) => (typeof v === "string" ? v.replace(/\p{Surrogate}/gu, "\ufffd") : v)) : sent;
}

const MANY = 100, SLICE_MS = 2;
/** A delta ready to send. Many items written out in one go would hold a frame (30 ms for 10,000 strokes): that is done as text, a little at a time, with `rest` between. */
export async function packDelta(d: ReturnType<typeof deltaOf>, rest: () => Promise<void>): Promise<([number, number] | BoardItem | string)[]> {
  if (d.reduce((n, x) => n + (Array.isArray(x) ? 0 : 1), 0) < MANY) return d;
  const out: ([number, number] | string)[] = [];
  let t0 = performance.now(), text: string[] = [];
  const close = () => { if (text.length) out.push(text.join(",")); text = []; };
  for (const x of d) {
    if (Array.isArray(x)) { close(); out.push(x); continue; }
    text.push(JSON.stringify(x));
    if (performance.now() - t0 > SLICE_MS) { await rest(); t0 = performance.now(); }
  }
  close();
  return out;
}

/** A delta as the JSON text a save sends, written out a little at a time with `rest` between: what `packDelta` makes, in a form sent as it is. */
export async function packBlob(d: ReturnType<typeof deltaOf>, rest: () => Promise<void>): Promise<Blob> {
  const parts: (string | Blob)[] = ["["];
  let t0 = performance.now(), text: string[] = [];
  const close = () => { if (text.length) parts.push(new Blob([(parts.length > 1 ? "," : "") + text.join(",")])); text = []; };
  for (const x of d) {
    const s = JSON.stringify(x);
    text.push(/\\ud[89a-f]/.test(s) ? JSON.stringify(wellFormed(x)) : s); // the web route reads these as written
    if (performance.now() - t0 > SLICE_MS) { close(); await rest(); t0 = performance.now(); }
  }
  close();
  parts.push("]");
  return new Blob(parts);
}

/** What the sound has reached at `ms`: items made later are not there yet, and a stroke in progress is drawn as far as it had got. */
export function replayAt(items: BoardItem[], ms: number): BoardItem[] {
  return items.flatMap((it) => {
    if (it.at === undefined || it.at <= ms) {
      if (it.t === "stroke" && it.at !== undefined && it.d && ms < it.at + it.d) {
        const n = Math.max(1, Math.ceil(((ms - it.at) / it.d) * (it.p.length / 3)));
        return [{ ...it, p: it.p.slice(0, n * 3) }];
      }
      return [it];
    }
    return [];
  });
}

/** What happened during a recording besides drawing: the page in front from `at` ms, or an item erased then. */
export type RecEvent = { at: number; k: "page"; id: string } | { at: number; k: "erase"; page: string; item: BoardItem };

/** The page (an index) and items on show `ms` into a recording: the page changes and erased items come back until they were erased. */
export function replayFrame(lists: BoardItem[][], pages: BoardPage[], events: RecEvent[], ms: number, fallback: number): { page: number; items: BoardItem[] } {
  let id: string | undefined;
  for (const e of events) if (e.k === "page" && e.at <= ms) id = e.id;
  const found = id === undefined ? -1 : pages.findIndex((p) => p.id === id);
  const page = found >= 0 ? found : fallback;
  const back = events.flatMap((e) => (e.k === "erase" && e.page === (pages[page]?.id ?? "") && ms < e.at ? [e.item] : []));
  return { page, items: replayAt([...(lists[page] ?? []), ...back], ms) };
}

/** Where a row let go at `y` lands, among rows whose middles are `mids` (top to bottom), moving row `from`. */
export function dropIndex(mids: number[], from: number, y: number): number {
  let to = mids.filter((m) => y > m).length; // rows above the pointer
  if (to > from) to -= 1; // the row itself is out of the list while it moves
  return Math.max(0, Math.min(mids.length - 1, to));
}
