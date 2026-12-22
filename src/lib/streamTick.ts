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
 *
 * It is also the clock of what moves beside the text. New words fade in steps,
 * the spinner and the dots turn in steps, and each step draws a frame. Started
 * whenever they happened to, their steps fell in different frames, and a 240 Hz
 * screen drew 140 to 190 a second for motion that has 60. So the tick runs in a
 * frame, a whole number of steps apart, and brings the others into step with it.
 */

import { flushSync } from "react-dom";
import { appActivity, onAppActivity } from "./appActivity.ts";

/** Repaint interval with a single stream running. */
let BASE_MS = 50;
/** Added per additional concurrent stream. */
const PER_STREAM_MS = 40;
/** Coarsest we will ever get, however many zones are answering. */
const MAX_MS = 200;

/** While the window is behind another: the same text, in fewer and larger steps. */
const BEHIND_MS = 1000 / 12;
/** With nobody able to see it. WebView2 is not told of a window that others cover, and would go on drawing it. */
const UNSEEN_MS = 500;

/** One step of all that moves while text streams: 60 a second, 24 behind another window. styles.css turns the spinner and the dots at these. */
export const motionStep = (): number => 1000 / (appActivity().focused ? 60 : 24);
/** A step falls this long before a frame, so that a frame a little early still has it. styles.css starts the words' fade as much earlier. */
const AHEAD_MS = 2;

type Tick = () => void;

const subscribers = new Set<Tick>();
const once = new Set<Tick>();
let timer: number | undefined, frame = 0;
let currentMs = 0, last = 0, aligned = 0;

function intervalFor(count: number): number {
  const a = appActivity();
  if (a.hidden) return UNSEEN_MS;
  const step = motionStep(), ms = Math.max(Math.min(BASE_MS + (count - 1) * PER_STREAM_MS, MAX_MS), a.focused ? 0 : BEHIND_MS);
  return Math.max(1, Math.round(ms / step)) * step;
}

function beat(t: number) {
  last = t;
  if (t - aligned > 1000) { aligned = t; inStep(t); }
  try {
    // Drawn in this very frame: left to React, it would come a frame later.
    flushSync(() => {
      for (const fn of [...once]) { once.delete(fn); fn(); }
      // Copied because a subscriber may unsubscribe from inside its own tick.
      for (const fn of [...subscribers]) fn();
    });
  } finally {
    // Also after a failed draw, which flushSync throws here: the other chats' text goes on.
    if (currentMs && timer === undefined && !frame) arm();
  }
}

/** Moves the start of the spinners and dots on the page by less than a step, so that theirs fall in the frames the text's do. */
function inStep(t: number) {
  const step = motionStep();
  for (const a of document.getAnimations()) {
    const name = (a as CSSAnimation).animationName, start = a.startTime;
    if ((name !== "spin" && name !== "mz-pulse") || typeof start !== "number") continue;
    const off = (t - AHEAD_MS - start) % step, by = off > step / 2 ? off - step : off;
    if (Math.abs(by) > 0.5) a.startTime = start + by;
  }
}

function onFrame(t: number) {
  if (t < last + currentMs - 0.5) { frame = requestAnimationFrame(onFrame); return; }
  frame = 0;
  beat(t);
}

/** The next tick: a timer to just before it, then the frame it falls in. A page nobody can see gets no frames. */
function arm() {
  const unseen = appActivity().hidden;
  timer = window.setTimeout(() => {
    timer = undefined;
    if (unseen) beat(performance.now()); else frame = requestAnimationFrame(onFrame);
  }, unseen ? currentMs : Math.max(0, last + currentMs - performance.now() - 4));
}

function reschedule() {
  const wanted = subscribers.size === 0 ? 0 : intervalFor(subscribers.size);
  if (wanted === currentMs) return;
  window.clearTimeout(timer);
  if (frame) cancelAnimationFrame(frame);
  timer = undefined; frame = 0;
  if (!currentMs) aligned = 0;
  currentMs = wanted;
  if (wanted) arm();
}

onAppActivity(reschedule);

/**
 * Set the single-stream interval. Paced text (streamReveal) wants ~30fps to
 * read as a flow rather than steps; unpaced text gains nothing from it.
 */
export function setStreamTickBase(ms: number) {
  if (ms === BASE_MS) return;
  BASE_MS = ms;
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
  if (currentMs) once.add(fn);
  return currentMs > 0;
}
