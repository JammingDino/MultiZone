import { PX, unionBox, type Units } from "@/lib/board";
import type { BoardItem, BoardPaper } from "@/lib/types";
import { paintItem, paintPaper } from "./paint";

const MAX_SIDE = 1600;
const MARGIN = 24;

/** The items on their paper as a PNG, no larger than 1600 px a side; null when there is nothing to draw. */
export function boardPng(items: BoardItem[], paper: BoardPaper, background: string, ink: string, units: Units = PX): Promise<Blob | null> {
  const b = unionBox(items);
  if (!b) return Promise.resolve(null);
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
  for (const s of items) if (s.t === "stroke" && s.e) paintItem(ctx, s, ink, units); // highlighter under the ink
  for (const s of items) if (!(s.t === "stroke" && s.e)) paintItem(ctx, s, ink, units);
  return new Promise((res) => cv.toBlob(res, "image/png"));
}
