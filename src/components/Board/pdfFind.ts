import { findInItems, type PdfTextItem } from "@/lib/pdfSearch";
import { rectOnBoard, type Hit } from "@/lib/boardSearch";
import type { BoardItem } from "@/lib/types";
import { pdfDoc } from "./sharpPdf";

const MAX_PAGES = 80; // pictures of PDF pages read for one search
const MAX_HITS = 300;
const texts = new Map<string, { items: PdfTextItem[]; w: number; h: number } | null>(); // a page's words, kept so typing more of a word does not read it again
const KEEP = 120;

async function wordsOf(path: string, pn: number) {
  const key = `${path}#${pn}`;
  if (texts.has(key)) return texts.get(key)!;
  let out: { items: PdfTextItem[]; w: number; h: number } | null = null;
  try {
    const doc = await pdfDoc(path), page = await doc?.getPage(pn);
    if (page) {
      const vp = page.getViewport({ scale: 1 }), tc = await page.getTextContent();
      out = { items: tc.items.filter((i): i is typeof i & PdfTextItem => "str" in i) as PdfTextItem[], w: vp.width, h: vp.height };
      page.cleanup();
    }
  } catch { /* unreadable, or no such page: no words from it */ }
  texts.set(key, out);
  if (texts.size > KEEP) texts.delete(texts.keys().next().value!);
  return out;
}

/** Words of `q` inside the PDF pages placed on the board (read from each page's text layer; a scanned page has none), as hits with their boxes. `stale()` ends it early when a newer search began. */
export async function findInBoardPdfs(pages: BoardItem[][], q: string, stale: () => boolean): Promise<Hit[]> {
  const out: Hit[] = [];
  let read = 0;
  for (let page = 0; page < pages.length; page++) {
    for (let i = 0; i < pages[page].length; i++) {
      const it = pages[page][i];
      if (it.t !== "image" || !it.pdf || !it.pn) continue;
      if (read++ >= MAX_PAGES || stale()) return out;
      const w = await wordsOf(it.pdf, it.pn);
      if (!w) continue;
      const found = findInItems(w.items, q, w.w, w.h, it.pn);
      if (found.length) out.push({ page, i, rects: found.flatMap((m) => m.rects.map((r) => rectOnBoard(it, r))) });
      if (out.length >= MAX_HITS) return out;
    }
  }
  return out;
}
