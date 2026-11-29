// Long press opens the right-click menus on a touch screen (0.22): the gesture, apart from the DOM.

import test from "node:test";
import assert from "node:assert/strict";
import { LongPress, HOLD_MS, SLOP_PX } from "../src/lib/longPress.ts";

/** Timers the test moves by hand. */
function clock() {
  let now = 0;
  const due = new Map();
  let next = 1;
  return {
    timers: { set: (f, ms) => { due.set(next, [now + ms, f]); return next++; }, clear: (h) => due.delete(h) },
    advance(ms) {
      now += ms;
      for (const [h, [at, f]] of [...due]) if (at <= now) { due.delete(h); f(); }
    },
  };
}

function setup() {
  const c = clock();
  const fired = [];
  const press = new LongPress((x, y) => fired.push([x, y]), c.timers);
  return { c, fired, press };
}

test("held still for the hold time, it fires once, where the finger went down", () => {
  const { c, fired, press } = setup();
  press.start(40, 60);
  c.advance(HOLD_MS - 1);
  assert.deepEqual(fired, []);
  assert.equal(press.pending, true);
  c.advance(1);
  assert.deepEqual(fired, [[40, 60]]);
  assert.equal(press.fired, true, "so its lift and click are not a tap");
  c.advance(HOLD_MS * 3);
  assert.equal(fired.length, 1);
});

test("a lift before the hold time is a tap, not a press", () => {
  const { c, fired, press } = setup();
  press.start(0, 0);
  c.advance(300);
  press.cancel();
  c.advance(HOLD_MS);
  assert.deepEqual(fired, []);
  assert.equal(press.fired, false);
});

test("a drift within the slop still holds; past it, a scroll cancels the press", () => {
  const { c, fired, press } = setup();
  press.start(100, 100);
  press.move(100 + SLOP_PX * 0.6, 100 + SLOP_PX * 0.6);
  c.advance(HOLD_MS);
  assert.equal(fired.length, 1);

  press.start(100, 100);
  press.move(100, 100 + SLOP_PX + 1);
  c.advance(HOLD_MS);
  assert.equal(fired.length, 1, "the scroll did not open a menu");
  assert.equal(press.fired, false);
});

test("a new press starts clean: the last one's fired flag and timer are gone", () => {
  const { c, fired, press } = setup();
  press.start(0, 0);
  c.advance(HOLD_MS);
  press.start(5, 5);
  assert.equal(press.fired, false);
  press.start(9, 9);
  c.advance(HOLD_MS);
  assert.deepEqual(fired, [[0, 0], [9, 9]], "the restarted press fires once, at its own spot");
});
