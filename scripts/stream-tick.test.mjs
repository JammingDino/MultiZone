// The one clock of streamed text, the spinner and the dots: a tick is a frame, whole steps apart, and the spinner is brought into step with it.
import { test } from "node:test";
import assert from "node:assert/strict";

let now = 0, focused = true, visible = "visible", frames = [], timers = [];
const heard = {};
const spin = { animationName: "spin", startTime: 1003 };
globalThis.document = {
  get visibilityState() { return visible; }, hasFocus: () => focused, documentElement: { toggleAttribute() {} },
  addEventListener: (n, f) => { heard[n] = f; }, getAnimations: () => [spin],
};
globalThis.window = {
  addEventListener: (n, f) => { heard[n] = f; },
  setTimeout: (fn, ms) => { const t = { fn, at: now + ms }; timers.push(t); return t; },
  clearTimeout: (t) => { timers = timers.filter((x) => x !== t); },
};
globalThis.setTimeout = window.setTimeout; globalThis.clearTimeout = window.clearTimeout;
globalThis.requestAnimationFrame = (f) => frames.push(f);
globalThis.cancelAnimationFrame = () => { frames = []; };
Object.defineProperty(performance, "now", { value: () => now });
const { subscribeStreamTick, setStreamTickBase, onNextTick, motionStep } = await import("../src/lib/streamTick.ts");

/** Runs the page for `ms` on a screen of `hz`, in quarters of a millisecond. */
function run(ms, hz) {
  const end = now + ms, f = 1000 / hz;
  for (; now < end; now += 0.25) {
    for (const t of timers.filter((t) => t.at <= now)) { timers = timers.filter((x) => x !== t); t.fn(); }
    if (visible === "visible" && Math.floor(now / f) !== Math.floor((now - 0.25) / f)) { const q = frames; frames = []; for (const fn of q) fn(Math.floor(now / f) * f); }
  }
}

test("ticks come every second step, in a frame, and take the spinner with them", () => {
  assert.equal(onNextTick(() => {}), false, "nothing ticks yet");
  setStreamTickBase(1000 / 30);
  const at = [], off = subscribeStreamTick(() => at.push(now));
  run(3000, 240);
  const gaps = at.slice(1).map((t, i) => t - at[i]);
  assert.ok(gaps.every((g) => Math.abs(g - 1000 / 30) < 1), `${gaps.slice(0, 8)}`);
  const phase = (at.at(-1) - 2 - spin.startTime) % motionStep();
  assert.ok(Math.min(phase, motionStep() - phase) < 1.5, `the spinner is ${phase} ms off the text`);
  let once = 0;
  assert.equal(onNextTick(() => once++), true);
  run(100, 240);
  assert.equal(once, 1);

  visible = "hidden"; heard.visibilitychange?.();
  at.length = 0; run(2000, 240);
  assert.ok(at.length >= 3 && at.length <= 5, `a page that gets no frames still ticks, twice a second (${at.length})`);
  visible = "visible"; heard.visibilitychange?.();
  at.length = 0; run(1000, 240);
  assert.ok(at.length > 25, `and is back at once (${at.length})`);
  onNextTick(() => { throw new Error("a draw that failed"); });
  assert.throws(() => run(100, 240), /failed/);
  frames = []; at.length = 0; run(1000, 240);
  assert.ok(at.length > 25, `one failed draw doesn't stop the text (${at.length})`);
  off(); at.length = 0; run(500, 240);
  assert.deepEqual([at.length, timers.length, frames.length], [0, 0, 0], "with nothing streaming nothing runs");
});
