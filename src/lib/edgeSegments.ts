/**
 * Where a panned diagram's frame shows its edge (0.21). The frame has no border;
 * instead, each side lights up only along the stretch where part of the drawing
 * lies past it: the off-screen boxes, projected onto that edge and clipped to it.
 * Something hidden diagonally projects past the end of both edges it is beyond,
 * so it shows as a short piece of each meeting round that corner.
 */

export interface Box { left: number; top: number; right: number; bottom: number }
export type Side = "left" | "right" | "top" | "bottom";
/** Spans along each edge in frame px: y for left/right, x for top/bottom. */
export type Segments = Record<Side, [number, number][]>;

/** Px a box must reach past an edge to count — rounding and stroke widths. */
const SLACK = 4;
/** A span is never shorter than this, so a small thing past a corner still shows the corner. */
const MIN_SPAN = 12;
/** Spans closer than this merge into one. */
const GAP = 6;

/** `view` and `boxes` share a coordinate space (client px); spans come back relative to `view`. */
export function edgeSegments(view: Box, boxes: Box[]): Segments {
  const w = view.right - view.left;
  const h = view.bottom - view.top;
  const raw: Segments = { left: [], right: [], top: [], bottom: [] };
  for (const b of boxes) {
    const ys: [number, number] = [b.top - view.top, b.bottom - view.top];
    const xs: [number, number] = [b.left - view.left, b.right - view.left];
    if (b.left < view.left - SLACK) raw.left.push(ys);
    if (b.right > view.right + SLACK) raw.right.push(ys);
    if (b.top < view.top - SLACK) raw.top.push(xs);
    if (b.bottom > view.bottom + SLACK) raw.bottom.push(xs);
  }
  return {
    left: spans(raw.left, h),
    right: spans(raw.right, h),
    top: spans(raw.top, w),
    bottom: spans(raw.bottom, w),
  };
}

/** Clip each span to [0, len], give it a minimum length, then merge neighbours. */
function spans(list: [number, number][], len: number): [number, number][] {
  if (len <= 0) return [];
  const min = Math.min(MIN_SPAN, len);
  const clipped = list.map(([a, b]): [number, number] => {
    let lo = Math.max(0, Math.min(len, a));
    let hi = Math.max(0, Math.min(len, b));
    if (hi - lo < min) {
      lo = Math.max(0, Math.min(len - min, (lo + hi) / 2 - min / 2));
      hi = lo + min;
    }
    return [lo, hi];
  });
  clipped.sort((p, q) => p[0] - q[0]);
  const out: [number, number][] = [];
  for (const s of clipped) {
    const last = out[out.length - 1];
    if (last && s[0] <= last[1] + GAP) last[1] = Math.max(last[1], s[1]);
    else out.push([Math.round(s[0]), Math.round(s[1])]);
  }
  for (const s of out) s[1] = Math.round(s[1]);
  return out;
}

/**
 * SVG path for one span on a `w`×`h` frame with corner radius `r`. A span that
 * reaches a corner carries on round it, so it meets the neighbouring edge's.
 * Drawn half a pixel in, so a 1px stroke isn't clipped by the frame.
 */
export function segmentPath(side: Side, [a, b]: [number, number], w: number, h: number, r: number): string {
  const i = 0.5;
  const rr = Math.max(0, r - i);
  const len = side === "left" || side === "right" ? h : w;
  const atStart = a <= r;
  const atEnd = b >= len - r;
  // Each side is traced in its own direction; `pt(t)` is a point t along it.
  const pt = (t: number) =>
    side === "left" ? `${i} ${t}` : side === "right" ? `${w - i} ${t}` : side === "top" ? `${t} ${i}` : `${t} ${h - i}`;
  // Where the arc at each end lands on the neighbouring edge.
  const startCorner = side === "left" ? `${r} ${i}` : side === "right" ? `${w - r} ${i}` : side === "top" ? `${i} ${r}` : `${i} ${h - r}`;
  const endCorner = side === "left" ? `${r} ${h - i}` : side === "right" ? `${w - r} ${h - i}` : side === "top" ? `${w - i} ${r}` : `${w - i} ${h - r}`;
  // Right and top are traced clockwise round the frame, left and bottom against it.
  const sweep = side === "right" || side === "top" ? 1 : 0;
  let d = atStart && rr > 0 ? `M ${startCorner} A ${rr} ${rr} 0 0 ${sweep} ${pt(r)}` : `M ${pt(a)}`;
  d += atEnd && rr > 0 ? ` L ${pt(len - r)} A ${rr} ${rr} 0 0 ${sweep} ${endCorner}` : ` L ${pt(b)}`;
  return d;
}
