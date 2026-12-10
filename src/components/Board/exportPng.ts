import { PX, unionBox, type Units } from "@/lib/board";
import type { BoardItem, BoardPaper } from "@/lib/types";
import { paintItem, paintPaper, startLabels } from "./paint";
import { mathImage } from "./mathImage";

const MAX_SIDE = 1600;
const MARGIN = 24;

/**
 * The items on their paper as a PNG, no larger than 1600 px a side; null when there is nothing to draw.
 * Maths is typeset like the page shows it. Where the webview will not export a canvas holding such a picture
 * (Safari taints it), the PNG is made again with the TeX as text.
 */
export async function boardPng(items: BoardItem[], paper: BoardPaper, background: string, ink: string, units: Units = PX): Promise<Blob | null> {
  const b = unionBox(items);
  if (!b) return null;
  const maths = new Map<BoardItem, { img: HTMLImageElement; w: number; h: number }>();
  await Promise.all(items.map(async (it) => { if (it.t === "math") { const m = await mathImage(it, ink); if (m) maths.set(it, m); } }));
  try { return await render(items, b, paper, background, ink, units, maths); } catch (e) {
    if (!maths.size) throw e;
    return render(items, b, paper, background, ink, units, new Map());
  }
}

function render(items: BoardItem[], b: [number, number, number, number], paper: BoardPaper, background: string, ink: string, units: Units, maths: Map<BoardItem, { img: HTMLImageElement; w: number; h: number }>): Promise<Blob | null> {
  const [x0, y0] = [b[0] - MARGIN, b[1] - MARGIN];
  const [w, h] = [b[2] - b[0] + 2 * MARGIN, b[3] - b[1] + 2 * MARGIN];
  const z = Math.min(2, MAX_SIDE / Math.max(w, h));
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
  for (const s of items) if (!(s.t === "stroke" && s.e) && !maths.has(s)) paintItem(ctx, s, ink, units);
  startLabels(false);
  for (const [it, m] of maths) if (it.t === "math") ctx.drawImage(m.img, it.x, it.y, m.w, m.h);
  return new Promise((res, rej) => { try { cv.toBlob(res, "image/png"); } catch (e) { rej(e); } });
}
