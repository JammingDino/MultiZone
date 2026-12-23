/**
 * Small pictures of boards, for the sidebar's Boards tab. A board is read and drawn only once its tile is on screen, one at
 * a time, and the picture is kept in this browser's own storage (IndexedDB), so the same board is not read again until it
 * changes.
 */
import type { Board, BoardItem } from "@/lib/types";
import { boardColours, boardToDraw } from "@/lib/useBoardSnapshotBridge";
import { boardPng } from "@/components/Board/exportPng";
import { printBox } from "@/components/Board/paint";
import { lookColours, worn, wornLook } from "@/lib/gridTheme";
import { thumbBox, tileNote } from "@/lib/thumbBox";

/** `look`: when the board was last changed, and the colours it was drawn in. `png` is null for an empty board. */
interface Kept { look: string; png: Blob | null }
const KEEP = 400; // boards; past that the store is emptied and fills again from what is looked at

const asked = <T>(r: IDBRequest<T>) => new Promise<T>((ok, bad) => { r.onsuccess = () => ok(r.result); r.onerror = () => bad(r.error); });
const store = async (mode: IDBTransactionMode) => {
  const open = indexedDB.open("mz-board-thumbs", 1);
  open.onupgradeneeded = () => open.result.createObjectStore("thumbs");
  const db = await asked(open);
  db.onversionchange = () => db.close(); // forgetConnection deletes it, and an open one would hold that up
  return db.transaction("thumbs", mode).objectStore("thumbs");
};

const lookOf = (b: Board) => { const { ink, bg } = boardColours(b); return `${b.updatedAt} ${ink} ${bg}`; };
const urls = new Map<string, { look: string; url: string | null }>();
let queue: Promise<unknown> = Promise.resolve();

/** Its picture as last drawn, to show at once. */
export const thumbNow = (id: string) => urls.get(id)?.url ?? null;

/** Its picture as it is now, or null when there is nothing on it. `wanted` is asked when its turn comes: a tile scrolled past is not read. */
export function boardThumb(board: Board, wanted: () => boolean): Promise<string | null | undefined> {
  const look = lookOf(board), had = urls.get(board.id);
  if (had?.look === look) return Promise.resolve(had.url);
  const mine = queue.then(async () => {
    if (!wanted()) return undefined;
    const kept = await store("readonly").then((s) => asked<Kept | undefined>(s.get(board.id))).catch(() => undefined);
    let png: Blob | null;
    if (kept?.look === look) png = kept.png;
    else {
      png = await draw(board.id);
      await store("readwrite").then(async (s) => { if ((await asked(s.count())) > KEEP) s.clear(); s.put({ look, png } satisfies Kept, board.id); }).catch(() => {}); // no storage: drawn again next time
    }
    const old = urls.get(board.id)?.url, url = png && URL.createObjectURL(png);
    urls.set(board.id, { look, url });
    if (old) setTimeout(() => URL.revokeObjectURL(old), 1000); // once its tile shows the new one
    return url;
  });
  queue = mine.catch(() => {});
  return mine;
}

async function draw(id: string): Promise<Blob | null> {
  const { b, pages } = await boardToDraw(id);
  const c = worn && lookColours(wornLook, worn);
  const items: BoardItem[] = (pages.find((p) => p.length > 0) ?? []).flatMap((it) => (it.t === "notebook" && c ? tileNote(it, c) : [it]));
  const box = printBox(items);
  if (!box) return null;
  const { ink, bg } = boardColours(b);
  return boardPng(items, b.paper, bg, ink, { unit: b.unit ?? "px", scale: b.scale ?? 1 }, { box: thumbBox(box), maxSide: 320 });
}
