// A thread draws only the turns on screen and a screen's worth around them (virtual, 0.23.10). Every mounted turn keeps
// its DOM, styles and layers alive even when `content-visibility` skips painting it: a 500-message chat cost ~225 MB of
// WebContent that way, and a reader scrolling up through 2,000 turns mounted all of them. Turns off screen are padding
// of their measured (or guessed) height, so the scrollbar and the reader's place stay true.

/** Most turns a thread's first frame draws. */
export const THREAD_PAGE = 40;

/** Roughly how tall a turn of this many characters draws in the message column (about 100 characters a 24 px line, plus its chrome). */
export const turnHeight = (chars: number) => 60 + Math.min(chars, 24000) / 4;

/**
 * Turns drawn in a thread's first frame: from the latest back, until their guessed heights fill a window this tall,
 * plus one. A guess that fell short is topped up from the real layout before the frame is shown.
 */
export function firstTurns(windowHeight: number, charsFromEnd: number[]): number {
  let n = 0;
  for (let px = 0; n < charsFromEnd.length && n < THREAD_PAGE && px < windowHeight; n++) px += turnHeight(charsFromEnd[n]);
  return Math.max(2, Math.min(THREAD_PAGE, n + 1, charsFromEnd.length));
}

export type Range = { start: number; end: number };

/** The turns `[start, end)` within `over` px of the view `[top, top + height)`, given each turn's height (gap included). */
export function rangeIn(sizes: number[], top: number, height: number, over: number): Range {
  const from = top - over, to = top + height + over;
  let y = 0, i = 0;
  while (i < sizes.length - 1 && y + sizes[i] <= from) y += sizes[i++];
  const start = i;
  while (i < sizes.length && y < to) y += sizes[i++];
  return { start, end: Math.max(i, Math.min(start + 1, sizes.length)) };
}

/**
 * The turns to draw next. The drawn range stays while it still holds the view with three quarters of the margin to
 * spare, so a scroll draws a turn or two at a time (a frame each), not a half screen at once nor every frame; it is replaced when it falls short or has grown to more than
 * twice what is wanted (a reader following a long stream, or back from a jump). `keep` (a focused turn) stays drawn
 * when it is near, so keyboard focus is not dropped by a scroll.
 */
export function nextRange(cur: Range | null, sizes: number[], top: number, height: number, over: number, keep = -1): Range {
  const need = rangeIn(sizes, top, height, (over * 3) / 4);
  let want = cur && cur.start <= need.start && cur.end >= need.end && cur.end - cur.start <= 2 * (need.end - need.start) + 8
    ? cur
    : rangeIn(sizes, top, height, over);
  if (keep >= 0 && keep < sizes.length && (keep < want.start || keep >= want.end) && Math.abs(keep - need.start) <= 60) {
    want = { start: Math.min(want.start, keep), end: Math.max(want.end, keep + 1) };
  }
  return cur && cur.start === want.start && cur.end === want.end ? cur : want;
}

/** Padding standing in for the turns not drawn: above `start` and from `end` on. */
export function spacers(sizes: number[], r: Range): { above: number; below: number } {
  let above = 0, below = 0;
  for (let i = 0; i < sizes.length; i++) {
    if (i < r.start) above += sizes[i];
    else if (i >= r.end) below += sizes[i];
  }
  return { above, below };
}
