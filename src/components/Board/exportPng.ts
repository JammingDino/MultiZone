import { PX, inlineTex, unionBox, type Units } from "@/lib/board";
import type { BoardItem, BoardPaper } from "@/lib/types";
import { paintItem, paintJunctions, paintPaper, startLabels } from "./paint";
import { mathImage } from "./mathImage";

const MAX_SIDE = 1600;
const MARGIN = 24;

/**
 * The items on their paper as a PNG, no larger than 1600 px a side; null when there is nothing to draw.
 * Maths is typeset like the page shows it. Where the webview will not export a canvas holding such a picture
 * (Safari taints it), the PNG is made again with the TeX as text.
 */
export async function boardPng(items: BoardItem[], paper: BoardPaper, background: string, ink: string, units: Units = PX, frame?: { box?: [number, number, number, number]; maxSide: number }): Promise<Blob | null> {
  const b = frame?.box ?? unionBox(items);
  if (!b) return null;
  const maths = new Map<BoardItem, { img: HTMLImageElement; w: number; h: number }>();
  await Promise.all(items.map(async (it) => { const tex = it.t === "math" ? it : inlineTex(it); if (tex) { const m = await mathImage(tex, ink); if (m) maths.set(it, m); } }));
  try { return await render(items, b, paper, background, ink, units, maths, frame); } catch (e) {
    if (!maths.size) throw e;
    return render(items, b, paper, background, ink, units, new Map(), frame);
  }
}

function render(items: BoardItem[], b: [number, number, number, number], paper: BoardPaper, background: string, ink: string, units: Units, maths: Map<BoardItem, { img: HTMLImageElement; w: number; h: number }>, frame?: { box?: unknown; maxSide: number }): Promise<Blob | null> {
  const m = frame?.box ? 0 : MARGIN; // a chosen frame is exactly that area
  const [x0, y0] = [b[0] - m, b[1] - m];
  const [w, h] = [b[2] - b[0] + 2 * m, b[3] - b[1] + 2 * m];
  const z = Math.min(2, (frame?.maxSide ?? MAX_SIDE) / Math.max(w, h));
  const cv = document.createElement("canvas");
  cv.width = Math.max(1, Math.round(w * z));
  cv.height = Math.max(1, Math.round(h * z));
  const ctx = cv.getContext("2d");
  if (!ctx) return Promise.resolve(null);
  ctx.fillStyle = background;
  ctx.fillRect(0, 0, cv.width, cv.height);
  ctx.setTransform(z, 0, 0, z, -x0 * z, -y0 * z);
  ctx.lineCap = ctx.lineJoin = "round";
  paintPaper(ctx, paper, { x: -x0 * z, y: -y0 * z, z }, cv.width, cv.height, ink);
  startLabels(true);
  for (const s of items) if (s.t === "stroke" && s.e) paintItem(ctx, s, ink, units); // highlighter under the ink
  for (const s of items) if (!(s.t === "stroke" && s.e) && (s.t === "note" || !maths.has(s))) paintItem(ctx, s, ink, units); // a note's paper still, its maths over it
  paintJunctions(ctx, items, ink);
  startLabels(false);
  for (const [it, m] of maths) { const t = it.t === "math" ? it : inlineTex(it); if (t) ctx.drawImage(m.img, t.x, t.y, m.w, m.h); }
  return new Promise((res, rej) => { try { cv.toBlob(res, "image/png"); } catch (e) { rej(e); } });
}
