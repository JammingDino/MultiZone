import { openPdf } from "@/lib/pdf";
import { previewUrl } from "@/lib/tauri";
import type { View } from "@/lib/board";
import type { BoardItem } from "@/lib/types";
import { hires, hiresKey } from "./paint";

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

/**
 * Re-render the PDF pages in view at the pixels this zoom needs (zoom x devicePixelRatio, capped at MAX_EDGE), so a page stays
 * sharp however far in you go. The stored 1568 px picture stays the item and the placeholder. Call it once the view has settled;
 * `done` runs after a page is ready, to repaint. shortcut: one canvas per page up to 8192 px, not tiles; past about 1000% a page
 * softens again, and tiles are the upgrade.
 */
export async function sharpen(items: BoardItem[], v: View, dpr: number, w: number, h: number, done: () => void): Promise<void> {
  if (busy) return;
  const [x0, y0, x1, y1] = [-v.x / v.z, -v.y / v.z, (w - v.x) / v.z, (h - v.y) / v.z];
  const want: { key: string; path: string; pn: number; px: number }[] = [];
  for (const it of items) {
    if (it.t !== "image" || !it.pdf || !it.pn || it.x > x1 || it.x + it.w < x0 || it.y > y1 || it.y + it.h < y0) continue;
    const px = Math.min(MAX_EDGE, Math.ceil((Math.max(it.w, it.h) * v.z * dpr) / 256) * 256), key = hiresKey(it);
    used.set(key, Date.now());
    if (px > 1568 * 1.05 && px > (hires.get(key) ? Math.max(hires.get(key)!.width, hires.get(key)!.height) : 0)) want.push({ key, path: it.pdf, pn: it.pn, px });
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
    c.width = Math.ceil(vp.width);
    c.height = Math.ceil(vp.height);
    await page.render({ canvasContext: c.getContext("2d")!, viewport: vp } as never).promise;
    page.cleanup();
    hires.set(job.key, c);
    while (hires.size > KEEP) { const old = [...hires.keys()].sort((a, b) => (used.get(a) ?? 0) - (used.get(b) ?? 0))[0]!; hires.delete(old); }
    done();
  } catch { docs.delete(job.path); /* file moved or unreadable: the stored picture stays */ }
  finally { busy = false; }
}
