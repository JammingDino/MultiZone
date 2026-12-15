// A long chat mounts only its latest turns (0.22): every mounted turn keeps its
// DOM, layout and layers alive even when `content-visibility` skips painting
// it, and a 500-message chat cost ~225 MB of WebContent memory that way.

/** Turns mounted when a thread opens, and how many more each time the reader nears the top. */
export const THREAD_PAGE = 40;

/** Turns drawn in a thread's first frame, enough to fill a window this tall (a question and a short answer are about 300 px); the rest of the page follows behind them. */
export const firstTurns = (windowHeight: number) => Math.min(THREAD_PAGE, Math.max(6, Math.ceil(windowHeight / 150)));

/**
 * Index of the first mounted unit. `first` is where the window was frozen (null
 * before the messages load); new turns extend the window instead of sliding it,
 * so nothing above a reader who scrolled up unmounts under them. A thread that
 * shrank (revert, compaction) still mounts at least a page.
 */
export function mountStart(total: number, first: number | null, page = THREAD_PAGE): number {
  return Math.min(first ?? Number.POSITIVE_INFINITY, Math.max(0, total - page));
}

/** Where the window must start so unit `idx` is mounted with a little context above it. */
export function startToReach(start: number, idx: number, context = 5): number {
  return idx < start ? Math.max(0, idx - context) : start;
}

/**
 * A reader following the latest turn lets go of the oldest ones. The frozen
 * window otherwise keeps every turn that arrived while the chat was open, so a
 * chat left streaming for hours mounts all of it (~1 MB of WebContent a turn).
 * Slides only past two pages, so it re-renders once per page, not per turn.
 * Only when turns arrived (`total` above `before`): a window opened downward on
 * purpose — a search jump to an old message, "Show earlier" — stays open, or
 * the jump's target would be unmounted again before it could be shown.
 */
export function slideWhileFollowing(total: number, before: number, start: number, following: boolean, page = THREAD_PAGE): number {
  return following && total > before && total - start > 2 * page ? total - page : start;
}
