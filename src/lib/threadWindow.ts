// A thread draws only the turns on screen and a screen's worth around them (virtual, 0.23.10). Every mounted turn keeps
// its DOM, styles and layers alive even when `content-visibility` skips painting it: a 500-message chat cost ~225 MB of
// WebContent that way, and a reader scrolling up through 2,000 turns mounted all of them. Turns off screen are padding
// of their measured (or guessed) height, so the scrollbar and the reader's place stay true.

/** Most turns a thread's first frame draws. */
export const THREAD_PAGE = 40;

/** Roughly how tall a turn of this many characters draws in the message column (about 100 characters a 24 px line, plus its chrome). */
export const turnHeight = (chars: number) => 60 + Math.min(chars, 24000) / 4;

/**
 * The same from the text itself: a short line of code, a table row or a formula is as tall as a long line or taller, so
 * counting characters alone drew two or three times the turns that fit (T203). Read only for the few turns that may be in
 * the first frame.
 */
export function textHeight(text: string): number {
  let px = 60;
  for (const line of text.split("\n")) px += !line ? 12 : line.startsWith("|") ? 36 : line.startsWith("$$") ? 80 : Math.ceil(line.length / 100) * 22;
  return px;
}

/**
 * Turns drawn in a thread's first frame: from the latest back, until their guessed heights fill a window this tall,
 * plus one. A guess that fell short is topped up from the real layout before the frame is shown.
 */
export function firstTurns(windowHeight: number, turns: number, heightFromEnd: (i: number) => number): number {
  let n = 0;
  for (let px = 0; n < turns && n < THREAD_PAGE && px < windowHeight; n++) px += heightFromEnd(n);
  return Math.max(2, Math.min(THREAD_PAGE, n + 1, turns));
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

/** Turns kept drawn behind a reader who scrolled on: coming back over them is then only style and layout (they skip
 * both while out of view, `content-visibility`), not drawing them again. About what the thread mounted before 0.23.10. */
export const KEEP_DRAWN = 40;

/**
 * The turns to draw next. The drawn range stays while it still holds the view with three quarters of the margin to
 * spare, so a scroll draws a turn or two at a time (a frame each), not a half screen at once nor every frame. When it
 * falls short it grows toward the view and lets go of the turns farthest behind once it holds more than `KEEP_DRAWN`;
 * a jump elsewhere starts afresh. `keep` (a focused turn) stays drawn when it is near, so keyboard focus is not dropped.
 */
export function nextRange(cur: Range | null, sizes: number[], top: number, height: number, over: number, keep = -1): Range {
  const need = rangeIn(sizes, top, height, (over * 3) / 4);
  const want = rangeIn(sizes, top, height, over);
  const most = Math.max(KEEP_DRAWN, 2 * (need.end - need.start) + 8);
  let next: Range;
  if (cur && cur.start <= need.start && cur.end >= need.end && cur.end - cur.start <= most) next = cur;
  else if (cur && cur.start <= want.end && want.start <= cur.end) {
    let start = Math.min(cur.start, want.start), end = Math.max(cur.end, want.end);
    const limit = Math.max(KEEP_DRAWN, want.end - want.start);
    // The farther side goes first: behind a reader scrolling up, the turns below; scrolling down, those above.
    for (let cut = end - start - limit; cut > 0; cut--) {
      if (want.start - start >= end - want.end) start++;
      else end--;
    }
    next = { start, end };
  } else next = want;
  if (keep >= 0 && keep < sizes.length && (keep < next.start || keep >= next.end) && Math.abs(keep - need.start) <= 60) {
    next = { start: Math.min(next.start, keep), end: Math.max(next.end, keep + 1) };
  }
  return cur && cur.start === next.start && cur.end === next.end ? cur : next;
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
