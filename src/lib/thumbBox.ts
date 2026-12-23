import { keptStrip } from "./notebookCard.ts";
import type { BoardItem, BoardNotebook } from "./types.ts";
type Box = [number, number, number, number];
/** A tile's picture, wide by high (133 × 74 px at the sidebar's usual width). */
const RATIO = 133 / 74;

/** What of a board its small picture shows: all of it with a margin, or the start of one so long that all of it would be too small to know. */
export function thumbBox([x0, y0, x1, y1]: Box): Box {
  const w = Math.max(1, x1 - x0), h = Math.max(1, y1 - y0), m = Math.max(w, h) * 0.06;
  // At its longest side it is shown at no less than a third of the size its other side would fit at.
  const vw = Math.min(w, 3 * h * RATIO) + 2 * m, vh = Math.min(h, (3 * w) / RATIO) + 2 * m;
  const bw = Math.max(vw, vh * RATIO, 240), bh = bw / RATIO; // 240: one note alone is not blown up
  const cx = vw < bw ? (bw - vw) / 2 : 0, cy = vh < bh ? (bh - vh) / 2 : 0;
  return [x0 - m - cx, y0 - m - cy, x0 - m - cx + bw, y0 - m - cy + bh];
}

/**
 * A meeting notebook in a tile, drawn with a board's own shapes: its card, a line for its name, who spoke when in their
 * colours, and lines for the write-up once there is one. Pictures that leave the app have an empty box there (`pictureItems`).
 */
export function tileNote(it: BoardNotebook, c: { note: string; noteMute: string; speakers: { fill: string }[] }): BoardItem[] {
  const u = it.w / 20, left = it.x + 1.5 * u, wide = it.w - 3 * u, n = 17, keep = it.keep;
  const line = (x1: number, y1: number, x2: number, y2: number, c: string, w: number, o = 1): BoardItem => ({ t: "shape", k: "line", c, w, o, x1, y1, x2, y2 });
  const out: BoardItem[] = [{ t: "shape", k: "rect", c: c.noteMute, f: c.note, w: u / 8, rr: u, x1: it.x, y1: it.y, x2: it.x + it.w, y2: it.y + it.h }];
  if (it.h < 6.5 * u) return out;
  out.push(line(left, it.y + 1.7 * u, left + wide * 0.5, it.y + 1.7 * u, c.noteMute, u * 0.6));
  keptStrip(keep?.strip?.length ? keep.strip : [-1], n).forEach(({ who }, i) => {
    const x = left + ((i + 0.5) * wide) / n, tall = who < 0 ? 0.2 : 1.2, mid = it.y + 4.4 * u;
    out.push(line(x, mid - tall * u, x, mid + tall * u, who < 0 ? c.noteMute : c.speakers[who % c.speakers.length]!.fill, u * 0.55, who < 0 ? 0.5 : 1));
  });
  if (keep?.summary) for (let i = 0; i < 6 && 7.4 + i * 1.5 < it.h / u - 1; i++) out.push(line(left, it.y + (7.4 + i * 1.5) * u, left + wide * (i % 3 === 2 ? 0.6 : 0.95), it.y + (7.4 + i * 1.5) * u, c.noteMute, u * 0.4, 0.6));
  return out;
}
