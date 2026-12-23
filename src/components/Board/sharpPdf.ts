import { openPdf } from "@/lib/pdf";
import { previewUrl } from "@/lib/tauri";
import type { View } from "@/lib/board";
import type { BoardImage, BoardItem } from "@/lib/types";
import { hires, hiresKey, tiles, trimPictures } from "./paint";

const MAX_EDGE = 8192; // longest side of a re-rendered page, in pixels
const KEEP = 4; // re-rendered pages kept; the least recently needed go first
const docs = new Map<string, ReturnType<typeof openPdf>>();
const used = new Map<string, number>();
let busy = false;

/** The open PDF behind a placed page (its file path), or null when it cannot be read here. Shared with search. */
export async function pdfDoc(path: string) {
  const url = previewUrl(path) ?? (window as { __pdfUrl?: (p: string) => string }).__pdfUrl?.(path);
  if (!url) return null;
  try { return await (docs.get(path) ?? docs.set(path, openPdf(url)).get(path)!); } catch { docs.delete(path); return null; }
}

const boards = new Set<() => readonly BoardItem[]>();
/** A board is open, with these items: its pictures and PDFs are kept. The answer says it closed, and lets go of what no open board has: an open PDF is a worker with the file in it, a sharp page up to 190 MB. */
export function holdPictures(items: () => readonly BoardItem[]): () => void {
  boards.add(items);
  return () => {
    boards.delete(items);
    const pics = (l: readonly BoardItem[]) => l.filter((i): i is BoardItem & BoardImage => i.t === "image"), open = [...boards].flatMap((f) => pics(f())), pdfs = new Set(open.map((i) => i.pdf)), keys = new Set(open.map(hiresKey));
    trimPictures(pics(items()).map((i) => i.src), new Set(open.map((i) => i.src)));
    for (const [path, doc] of docs) if (!pdfs.has(path)) { docs.delete(path); void doc.then((d) => d.destroy()).catch(() => {}); }
    for (const m of [hires, tiles, used] as Map<string, unknown>[]) for (const k of [...m.keys()]) if (!keys.has(k)) m.delete(k);
  };
}

/**
 * Re-render the PDF pages in view at the pixels this zoom needs (zoom x devicePixelRatio, capped at MAX_EDGE), so a page stays
 * sharp however far in you go. The stored 1568 px picture stays the item and the placeholder. Call it once the view has settled;
 * `done` runs after a page is ready, to repaint. Past MAX_EDGE (about 1000%) the whole page stays at MAX_EDGE and the part of it
 * in view is drawn again at full zoom as one tile over it, as the original tiles a page at any zoom. shortcut: one tile per page,
 * the view's; a cropped or mirrored page stops at MAX_EDGE.
 */
export async function sharpen(items: BoardItem[], v: View, dpr: number, w: number, h: number, done: () => void): Promise<void> {
  if (busy) return;
  const [x0, y0, x1, y1] = [-v.x / v.z, -v.y / v.z, (w - v.x) / v.z, (h - v.y) / v.z];
  const want: { key: string; path: string; pn: number; px: number; part?: [number, number, number, number] }[] = [];
  for (const it of items) {
    if (it.t !== "image" || !it.pdf || !it.pn || it.x > x1 || it.x + it.w < x0 || it.y > y1 || it.y + it.h < y0) continue;
    const need = Math.ceil((Math.max(it.w, it.h) * v.z * dpr) / 256) * 256, px = Math.min(MAX_EDGE, need), key = hiresKey(it);
    used.set(key, Date.now());
    if (px > 1568 * 1.05 && px > (hires.get(key) ? Math.max(hires.get(key)!.width, hires.get(key)!.height) : 0)) want.push({ key, path: it.pdf, pn: it.pn, px });
    else if (need > MAX_EDGE && !it.cr && !it.fx && !it.fy) { // the part in view, unless the tile there already covers it this finely
      const part = tilePart(it, [x0, y0, x1, y1]), t = tiles.get(key);
      if (!t || t.px < need * 0.95 || part[0] < t.u0 || part[1] < t.v0 || part[2] > t.u1 || part[3] > t.v1) want.push({ key, path: it.pdf, pn: it.pn, px: need, part });
    }
  }
  const job = want[0];
  const url = job && (previewUrl(job.path) ?? (window as { __pdfUrl?: (p: string) => string }).__pdfUrl?.(job.path)); // the hook is for browser-mode tests, which have no mzfile scheme
  if (!job || !url) return;
  busy = true;
  try {
    const doc = await (docs.get(job.path) ?? docs.set(job.path, openPdf(url)).get(job.path)!);
    const page = await doc.getPage(job.pn);
    const base = page.getViewport({ scale: 1 });
    const vp = page.getViewport({ scale: job.px / Math.max(base.width, base.height) });
    const c = document.createElement("canvas");
    const [u0, v0, u1, v1] = job.part ?? [0, 0, 1, 1];
    c.width = Math.ceil((u1 - u0) * vp.width);
    c.height = Math.ceil((v1 - v0) * vp.height);
    await page.render({ canvasContext: c.getContext("2d")!, viewport: vp, transform: [1, 0, 0, 1, -u0 * vp.width, -v0 * vp.height] } as never).promise;
    page.cleanup();
    if (job.part) tiles.set(job.key, { c, u0, v0, u1, v1, px: job.px });
    else hires.set(job.key, c);
    for (const m of [hires, tiles] as Map<string, unknown>[]) while (m.size > KEEP) { const old = [...m.keys()].sort((a, b) => (used.get(a) ?? 0) - (used.get(b) ?? 0))[0]!; m.delete(old); }
    done();
  } catch { docs.delete(job.path); /* file moved or unreadable: the stored picture stays */ }
  finally { busy = false; }
}

/** The part of a placed page in the view box, as fractions of the page [u0, v0, u1, v1], grown by a quarter of the view each way so a small pan stays sharp. */
export function tilePart(it: { x: number; y: number; w: number; h: number }, view: [number, number, number, number]): [number, number, number, number] {
  const [x0, y0, x1, y1] = view, gx = (x1 - x0) / 4, gy = (y1 - y0) / 4, c = (v: number) => Math.max(0, Math.min(1, v));
  return [c((x0 - gx - it.x) / it.w), c((y0 - gy - it.y) / it.h), c((x1 + gx - it.x) / it.w), c((y1 + gy - it.y) / it.h)];
}
