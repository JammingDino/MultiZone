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
