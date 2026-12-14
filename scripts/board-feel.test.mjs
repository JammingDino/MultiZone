// The original Workings app's feel numbers (`src/lib/boardFeel.ts`): reach by pointer, double taps, turning, Shift moves.
import test from "node:test";
import assert from "node:assert/strict";
import { axisLock, dragSlop, endPx, handlePx, hitPx, isDoubleTap, settleTurn, tapSlop, turnPx } from "../src/lib/boardFeel.ts";
import { fitView, turnHandleAt } from "../src/lib/board.ts";

test("a finger reaches further than a pen, a pen further than a mouse", () => {
  for (const f of [hitPx, handlePx, turnPx, endPx, tapSlop, dragSlop]) {
    assert.ok(f("touch") > f("pen") && f("pen") > f("mouse"), f.name);
    assert.equal(f("anything else"), f("mouse"), "an unknown pointer is a mouse");
  }
  assert.deepEqual([hitPx("touch"), hitPx("pen"), hitPx("mouse")], [16, 10, 8]);
  assert.deepEqual([dragSlop("touch"), dragSlop("pen"), dragSlop("mouse")], [16, 10, 5]);
});

test("a double tap: same pointer, the second within 380 ms and near, never a mouse", () => {
  const a = { kind: "pen", x: 100, y: 100, t0: 0, t1: 80 };
  assert.ok(isDoubleTap(a, { kind: "pen", x: 105, y: 104, t0: 300, t1: 360 }));
  assert.ok(!isDoubleTap(a, { kind: "pen", x: 105, y: 104, t0: 470, t1: 520 }), "too late");
  assert.ok(!isDoubleTap(a, { kind: "pen", x: 120, y: 100, t0: 300, t1: 360 }), "a pen's two taps 20 px apart are two dots");
  assert.ok(isDoubleTap({ ...a, kind: "touch" }, { kind: "touch", x: 120, y: 100, t0: 300, t1: 360 }), "a finger is allowed 28");
  assert.ok(!isDoubleTap(a, { kind: "touch", x: 100, y: 100, t0: 300, t1: 360 }), "a pen then a finger");
  assert.ok(!isDoubleTap({ ...a, kind: "mouse" }, { kind: "mouse", x: 100, y: 100, t0: 300, t1: 360 }), "the browser has the mouse");
  assert.ok(!isDoubleTap(null, { kind: "pen", x: 0, y: 0, t0: 0, t1: 10 }));
});

test("turning settles near 15 degree steps, and always with Shift", () => {
  const deg = (r) => (r * 180) / Math.PI, rad = (d) => (d * Math.PI) / 180;
  assert.equal(Math.round(deg(settleTurn(rad(46.5), false))), 45, "1.5 degrees off settles");
  assert.equal(Math.round(deg(settleTurn(rad(52), false))), 52, "7 off does not");
  assert.equal(Math.round(deg(settleTurn(rad(52), true))), 45, "Shift does");
});

test("Shift keeps a move to its main axis", () => {
  assert.deepEqual(axisLock(30, -4), [30, 0]);
  assert.deepEqual(axisLock(3, -40), [0, -40]);
});

test("fit: 90 px clear and at most 200%, as the original's Shift+1", () => {
  const box = [{ t: "shape", k: "rect", c: "ink", w: 2, x1: 0, y1: 0, x2: 100, y2: 50 }];
  assert.equal(fitView(box, 1000, 800, 90, 2).z, 2, "a small drawing stops at 200%");
  const big = [{ ...box[0], x2: 2000, y2: 100 }];
  assert.equal(fitView(big, 1000, 800, 90, 2).z, (1000 - 180) / 2002, "the 2000 wide box and its line fill all but 90 each side");
});

test("the turn handle stands further up after a pen or finger", () => {
  assert.ok(turnHandleAt([0, 100, 50, 200], 1, true)[1] < turnHandleAt([0, 100, 50, 200], 1)[1]);
});

test("a resized box, dimension or angle keeps its line weight; ink grows with it (as the original)", async () => {
  const { scaleItem } = await import("../src/lib/board.ts");
  assert.equal(scaleItem({ t: "shape", k: "rect", c: "ink", w: 3, x1: 0, y1: 0, x2: 10, y2: 10 }, 2, 2, 0, 0).w, 3);
  assert.equal(scaleItem({ t: "shape", k: "rect", c: "ink", w: 3, x1: 0, y1: 0, x2: 10, y2: 10, rot: 0.5 }, 2, 2, 0, 0).w, 3);
  assert.equal(scaleItem({ t: "dim", c: "ink", w: 1.5, off: 10, x1: 0, y1: 0, x2: 10, y2: 0 }, 2, 2, 0, 0).w, 1.5);
  assert.equal(scaleItem({ t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5] }, 2, 2, 0, 0).w, 4);
});
