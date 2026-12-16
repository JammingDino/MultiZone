/**
 * One timer drives every live view in the app that repaints on a stream.
 *
 * Each streaming text block used to own its own `setInterval`, so two zones
 * answering at once produced two independent, staggered flushes: twice the
 * render passes, none of them batched, and no way for either to know the other
 * existed. A single shared tick means every subscriber updates inside the same
 * task — which React coalesces into one render pass — and lets the interval
 * widen as more streams pile on, so the cost of an extra participant is a
 * slightly coarser repaint rather than a proportional drop in frame rate.
 */

import { appActivity, onAppActivity } from "./appActivity.ts";

/** Repaint interval with a single stream running. */
let BASE_MS = 60;
/** Added per additional concurrent stream. */
const PER_STREAM_MS = 40;
/** Coarsest we will ever get, however many zones are answering. */
const MAX_MS = 200;

/** While the window is behind another: the same text, in fewer and larger steps. */
const BEHIND_MS = 99;
/** With nobody able to see it. WebView2 is not told of a window that others cover, and would go on drawing it. */
const UNSEEN_MS = 500;

type Tick = () => void;

const subscribers = new Set<Tick>();
const once = new Set<Tick>();
let timer: number | undefined;
let currentMs = 0;

function intervalFor(count: number): number {
  return Math.max(Math.min(BASE_MS + (count - 1) * PER_STREAM_MS, MAX_MS), appActivity().hidden ? UNSEEN_MS : appActivity().focused ? 0 : BEHIND_MS);
}

function reschedule() {
  const wanted = subscribers.size === 0 ? 0 : intervalFor(subscribers.size);
  if (wanted === currentMs) return;
  if (timer !== undefined) {
    window.clearInterval(timer);
    timer = undefined;
  }
  currentMs = wanted;
  if (wanted === 0) return;
  timer = window.setInterval(() => {
    for (const fn of [...once]) { once.delete(fn); fn(); }
    // Copied because a subscriber may unsubscribe from inside its own tick.
    for (const fn of [...subscribers]) fn();
  }, wanted);
}

onAppActivity(reschedule);

/**
 * Set the single-stream interval. Paced text (streamReveal) wants ~30fps to
 * read as a flow rather than steps; unpaced text gains nothing from it.
 */
export function setStreamTickBase(ms: number) {
  if (ms === BASE_MS) return;
  BASE_MS = ms;
  currentMs = -1; // force the running timer onto the new interval
  reschedule();
}

/** Subscribe to the shared repaint tick. Returns the unsubscribe function. */
export function subscribeStreamTick(fn: Tick): () => void {
  subscribers.add(fn);
  reschedule();
  return () => {
    subscribers.delete(fn);
    reschedule();
  };
}

/** Run `fn` at the start of the next tick, so what it changes is drawn with the text and not in a frame of its own. False when nothing ticks. */
export function onNextTick(fn: Tick): boolean {
  if (timer !== undefined) once.add(fn);
  return timer !== undefined;
}
