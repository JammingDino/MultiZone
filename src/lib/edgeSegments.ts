/**
 * Where a panned diagram's frame shows its edge (0.21). The frame has no border;
 * instead, each side lights up only along the stretch where part of the drawing
 * lies past it: the off-screen boxes, projected onto that edge and clipped to it.
 * Something hidden diagonally projects past the end of both edges it is beyond,
 * so it shows as a short piece of each meeting round that corner.
 *
 * Only the nearest hidden content counts (3 Dec review): what the edge cuts
 * through, or failing that the next thing past it, so the line faces the item
 * just out of view rather than everything anywhere beyond that side.
 */

export interface Box { left: number; top: number; right: number; bottom: number }
export type Side = "left" | "right" | "top" | "bottom";
/** Spans along each edge in frame px: y for left/right, x for top/bottom. */
export type Segments = Record<Side, [number, number][]>;

/** The lit edge's stroke (4 Dec evening review: back to 1 px; the span grows instead). */
export const EDGE_STROKE = 1;

/** EDGE_STROKE snapped to whole device pixels, so it stays crisp: never under one device pixel. */
export const edgeStroke = (dpr: number) => Math.max(1, Math.round(EDGE_STROKE * dpr)) / dpr;
/** Px a box must reach past an edge to count — rounding and stroke widths. */
const SLACK = 4;
/** Each span reaches this far past its item at both ends, or 15% of the item's length if that is more (4 Dec evening review). */
const OVERHANG = 12;
/** A span is never shorter than this, so a small thing past a corner still shows the corner. */
const MIN_SPAN = 12;
/** Spans closer than this merge into one. */
const GAP = 6;
/** Px past the nearest hidden thing that still counts as the same front (a column of nodes of different widths). */
const FRONT = 40;

/**
 * The boxes that are items rather than frames round them: a box that holds two
 * or more smaller ones (a subgraph round its nodes) gives way to what it holds,
 * while a node round its one label stays. Run once per drawing.
 */
export function itemBoxes(boxes: Box[]): Box[] {
  const area = (b: Box) => (b.right - b.left) * (b.bottom - b.top);
  const holds = (a: Box, b: Box) =>
    a !== b && a.left <= b.left && a.right >= b.right && a.top <= b.top && a.bottom >= b.bottom && area(b) < area(a);
  const items = boxes.filter((a) => boxes.filter((b) => holds(a, b)).length < 2);
  return items.length > 0 ? items : boxes;
}

/** `view` and `boxes` share a coordinate space (client px); spans come back relative to `view`. */
export function edgeSegments(view: Box, boxes: Box[]): Segments {
  const w = view.right - view.left;
  const h = view.bottom - view.top;
  // Per side: is the box past it, and how far past the edge its near side starts (0 when the edge cuts it).
  const sides: Record<Side, (b: Box) => number | null> = {
    left: (b) => (b.left < view.left - SLACK ? Math.max(0, view.left - b.right) : null),
    right: (b) => (b.right > view.right + SLACK ? Math.max(0, b.left - view.right) : null),
    top: (b) => (b.top < view.top - SLACK ? Math.max(0, view.top - b.bottom) : null),
    bottom: (b) => (b.bottom > view.bottom + SLACK ? Math.max(0, b.top - view.bottom) : null),
  };
  const out = {} as Segments;
  for (const side of Object.keys(sides) as Side[]) {
    const past = boxes.flatMap((b) => {
      const depth = sides[side](b);
      return depth === null ? [] : [{ b, depth }];
    });
    const along = side === "left" || side === "right";
    // The front is set by what lies straight past the edge, when anything does: a nearer
    // thing off to the side (past a corner) mustn't hide it.
    const facing = past.filter(({ b }) => (along ? b.bottom > view.top && b.top < view.bottom : b.right > view.left && b.left < view.right));
    const front = Math.min(...(facing.length ? facing : past).map((p) => p.depth)) + FRONT;
    out[side] = spans(
      past.filter((p) => p.depth <= front).map(({ b }): [number, number] =>
        along ? [b.top - view.top, b.bottom - view.top] : [b.left - view.left, b.right - view.left],
      ),
      along ? h : w,
    );
  }
  return out;
}

/** Merge neighbours, widen each span past its item (keeping separate items apart), clip it to [0, len] with a minimum length, merge again. */
function spans(list: [number, number][], len: number): [number, number][] {
  if (len <= 0) return [];
  const min = Math.min(MIN_SPAN, len);
  const items = merge(list);
  const widened = items.map(([a, b], k): [number, number] => {
    const pad = Math.max(OVERHANG, (b - a) * 0.15);
    // Into a gap, each side widens only so far that a gap of 2 × GAP stays between them.
    const into = (gap: number) => Math.max(0, Math.min(pad, gap / 2 - GAP));
    let lo = a - (k > 0 ? into(a - items[k - 1][1]) : pad);
    let hi = b + (k < items.length - 1 ? into(items[k + 1][0] - b) : pad);
    lo = Math.max(0, Math.min(len, lo));
    hi = Math.max(0, Math.min(len, hi));
    if (hi - lo < min) {
      lo = Math.max(0, Math.min(len - min, (lo + hi) / 2 - min / 2));
      hi = lo + min;
    }
    return [lo, hi];
  });
  return merge(widened).map(([a, b]) => [Math.round(a), Math.round(b)]);
}

function merge(list: [number, number][]): [number, number][] {
  const out: [number, number][] = [];
  for (const s of [...list].sort((p, q) => p[0] - q[0])) {
    const last = out[out.length - 1];
    if (last && s[0] <= last[1] + GAP) last[1] = Math.max(last[1], s[1]);
    else out.push([s[0], s[1]]);
  }
  return out;
}

/**
 * SVG path for one span on a `w`×`h` frame with corner radius `r`. A span that
 * reaches a corner carries on round it, so it meets the neighbouring edge's.
 * Drawn half a pixel in, so a 1px stroke isn't clipped by the frame.
 */
export function segmentPath(side: Side, [a, b]: [number, number], w: number, h: number, r: number, stroke = EDGE_STROKE): string {
  const i = stroke / 2;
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
