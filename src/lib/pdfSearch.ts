/** Where a search hit sits on its page, as fractions of the page's width and height, from the top left. */
export interface PdfRect { x: number; y: number; w: number; h: number }
export interface PdfMatch { page: number; rects: PdfRect[] }
/** The fields of a pdf.js text item that placing a hit needs. */
export interface PdfTextItem { str: string; transform: number[]; width: number; height: number }

/**
 * Every place `query` occurs on one page (case-insensitive, not overlapping).
 * The items are joined with a space between them, so a phrase that runs across
 * two items is still found; each hit's box is cut out of the items it touches
 * in proportion to its characters.
 *
 * shortcut: a box is a share of its item's width, so a proportional font is
 * off by a character or two inside a long item; upgrade to a pdf.js text layer
 * if that is ever noticed.
 */
export function findInItems(items: PdfTextItem[], query: string, pageW: number, pageH: number, page: number): PdfMatch[] {
  const q = query.toLowerCase();
  if (!q.trim()) return [];
  let text = "";
  const spans: { item: PdfTextItem; start: number }[] = [];
  for (const item of items) {
    if (typeof item.str !== "string") continue;
    spans.push({ item, start: text.length });
    text += item.str + " ";
  }
  const hay = text.toLowerCase();
  const out: PdfMatch[] = [];
  for (let at = hay.indexOf(q); at >= 0; at = hay.indexOf(q, at + q.length)) {
    const end = at + q.length;
    const rects: PdfRect[] = [];
    for (const { item, start } of spans) {
      const len = item.str.length;
      const s = Math.max(at, start) - start;
      const e = Math.min(end, start + len) - start;
      if (len === 0 || e <= s) continue;
      const [, , , , x0, y0] = item.transform;
      const h = item.height || Math.abs(item.transform[3]) || 10;
      rects.push({
        x: (x0 + (item.width * s) / len) / pageW,
        y: (pageH - y0 - h * 0.85) / pageH,
        w: (item.width * (e - s)) / len / pageW,
        h: (h * 1.05) / pageH,
      });
    }
    if (rects.length) out.push({ page, rects });
  }
  return out;
}
