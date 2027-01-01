import { pictureItems } from "@/lib/gridCards";
import { PX, inlineTex, type Units } from "@/lib/board";
import type { BoardItem, BoardPaper } from "@/lib/types";
import { THIN_PX, detail, inkBox, paintItem, paintJunctions, paintPaper, paperFill, picturesIn, printBox, startLabels, thinLine } from "./paint";
import { isLight } from "@/lib/ink";
import { itemBox } from "./scene";
import { mathImage } from "./mathImage";

const MAX_SIDE = 1600;
const MARGIN = 24;
// shortcut: a canvas this big works in Chromium and WebKit on a desktop; a phone's WebView may refuse less, so lower it if Android exports come out blank
export const PNG_MAX_SIDE = 16384, PNG_MAX_AREA = 64e6;

/** Pixels per board unit for a `w` × `h` area: `scale` (the export's 1×–4×) within the canvas limits, else 2 at most and no more than `maxSide` a side. */
export const pngZoom = (w: number, h: number, maxSide: number, scale?: number) =>
  scale ? Math.min(scale, PNG_MAX_SIDE / Math.max(w, h, 1), Math.sqrt(PNG_MAX_AREA / Math.max(1, w * h))) : Math.min(2, maxSide / Math.max(w, h));

/**
 * The items on their paper as a PNG, no larger than 1600 px a side; null when there is nothing to draw.
 * Maths is typeset like the page shows it. Where the webview will not export a canvas holding such a picture
 * (Safari taints it), the PNG is made again with the TeX as text.
 */
export async function boardPng(items: BoardItem[], paper: BoardPaper, background: string, ink: string, units: Units = PX, frame?: { box?: [number, number, number, number]; maxSide: number; scale?: number }): Promise<Blob | null> {
  items = pictureItems(items);
  const b = frame?.box ?? printBox(items);
  if (!b) return null;
  if (frame?.box) { // a part of a full board: what is nowhere near it has nothing to paint there (dimensions nudge each other's labels, so all of those stay)
    const m = 24 + 12 / pngZoom(b[2] - b[0], b[3] - b[1], frame.maxSide, frame.scale);
    items = items.filter((it) => { if (it.t === "dim" || it.t === "ruler") return true; const r = inkBox(it, itemBox(it)); return r[0] <= b[2] + m && r[2] >= b[0] - m && r[1] <= b[3] + m && r[3] >= b[1] - m; });
  }
  await picturesIn(items);
  const maths = new Map<BoardItem, { img: HTMLImageElement; w: number; h: number }>();
  await Promise.all(items.map(async (it) => { const tex = it.t === "math" ? it : inlineTex(it); if (tex) { const m = await mathImage(tex, ink); if (m) maths.set(it, m); } }));
  try { return await render(items, b, paper, background, ink, units, maths, frame); } catch (e) {
    if (!maths.size) throw e;
    return render(items, b, paper, background, ink, units, new Map(), frame);
  }
}

function render(items: BoardItem[], b: [number, number, number, number], paper: BoardPaper, background: string, ink: string, units: Units, maths: Map<BoardItem, { img: HTMLImageElement; w: number; h: number }>, frame?: { box?: unknown; maxSide: number; scale?: number }): Promise<Blob | null> {
  const m = frame?.box ? 0 : MARGIN; // a chosen frame is exactly that area
  const [x0, y0] = [b[0] - m, b[1] - m];
  const [w, h] = [b[2] - b[0] + 2 * m, b[3] - b[1] + 2 * m];
  const z = pngZoom(w, h, frame?.maxSide ?? MAX_SIDE, frame?.scale);
  const cv = document.createElement("canvas");
  cv.width = Math.max(1, Math.round(w * z));
  cv.height = Math.max(1, Math.round(h * z));
  const ctx = cv.getContext("2d");
  if (!ctx) return Promise.resolve(null);
  ctx.fillStyle = paperFill.c = background;
  ctx.fillRect(0, 0, cv.width, cv.height);
  ctx.setTransform(z, 0, 0, z, -x0 * z, -y0 * z);
  ctx.lineCap = ctx.lineJoin = "round";
  paintPaper(ctx, paper, { x: -x0 * z, y: -y0 * z, z }, cv.width, cv.height, ink);
  detail.saved = true;
  detail.scale = z; // ink thinner than a pixel here is painted as the board paints it this far out: a plain line, many of one pen as one path
  startLabels(true);
  try {
    for (const s of items) if (s.t === "stroke" && s.e) paintItem(ctx, s, ink, units); // highlighter under the ink
    const rest = items.filter((s) => !(s.t === "stroke" && s.e) && (s.t === "note" || !maths.has(s))); // a note's paper still, its maths over it
    const thin = (it: BoardItem | undefined) => (it?.t === "stroke" && !it.e && (it.o ?? 1) >= 1 && it.w * z < THIN_PX ? it : null);
    for (let k = 0; k < rest.length; ) {
      const s = thin(rest[k]), c = s && (s.c === "ink" ? ink : s.c);
      if (!s || isLight(c!) === null) { paintItem(ctx, rest[k++], ink, units); continue; } // see-through ink darkens where two lines cross
      ctx.beginPath();
      for (let n = s; k < rest.length; k++, n = thin(rest[k])!) { if (!n || n.c !== s.c || n.w !== s.w) break; thinLine(ctx, n, z); }
      ctx.strokeStyle = c!;
      ctx.lineWidth = Math.max(s.w, 0.9 / z);
      ctx.stroke();
    }
    paintJunctions(ctx, items, ink);
  } finally { // a painting that failed must not leave the board thinking it is being saved
    startLabels(false);
    detail.scale = Infinity;
    detail.saved = false;
  }
  for (const [it, m] of maths) { const t = it.t === "math" ? it : inlineTex(it); if (t) ctx.drawImage(m.img, t.x, t.y, m.w, m.h); }
  return new Promise((res, rej) => { try { cv.toBlob(res, "image/png"); } catch (e) { rej(e); } });
}
