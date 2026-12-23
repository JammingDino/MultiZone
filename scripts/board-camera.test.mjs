import test from "node:test";
import assert from "node:assert/strict";
import { Camera, letGoSpeed, notched, keepTrail } from "../src/lib/boardCamera.ts";
import { toBoard, zoomAt } from "../src/lib/board.ts";

const run = (c, ms = 4) => { const at = []; let t = 1000; while (c.step((t += ms)) && at.length < 2000) at.push({ ...c.current }); return at; };

test("a zoom glide keeps the point under the pointer still, only ever goes one way, and lands exactly", () => {
  const c = new Camera();
  c.current = { x: 37, y: -210, z: 0.8 };
  const on = toBoard(c.current, 900, 400);
  c.glide(zoomAt(c.end, 900, 400, 1.42));
  c.glide(zoomAt(c.end, 900, 400, 1.42)); // a second notch before the first has landed
  const end = c.end, seen = run(c);
  let z = 0.8;
  for (const v of seen) {
    const [x, y] = toBoard(v, 900, 400);
    assert.ok(Math.hypot(x - on[0], y - on[1]) < 1e-6);
    assert.ok(v.z >= z);
    z = v.z;
  }
  assert.deepEqual(c.current, end);
  assert.ok(seen.length * 4 < 500);
  assert.ok(Math.abs(seen[Math.round(100 / 4)].z / end.z - 1) < 0.08, "nearly there in a tenth of a second");
});

test("the same glide at 60 and 240 frames a second", () => {
  const at = (ms) => { const c = new Camera(); c.glide({ x: 300, y: 0, z: 2 }); let t = 1000; c.step(t); for (let i = 0; i < 96 / ms; i++) c.step((t += ms)); return c.current; };
  const a = at(4), b = at(16);
  assert.ok(Math.abs(a.z - b.z) < 1e-9 && Math.abs(a.x - b.x) < 1e-6);
});

test("a direct move ends a glide and a fling; calm lands at once", () => {
  const c = new Camera();
  c.glide({ x: 0, y: 0, z: 3 });
  c.step(1000);
  c.current = { x: 5, y: 5, z: 1 };
  assert.equal(c.step(1010), false);
  assert.deepEqual(c.current, { x: 5, y: 5, z: 1 });
  c.fling(1, 0);
  run(c);
  assert.ok(c.current.x > 180 && c.current.x < 225);
  c.calm = true;
  c.glide({ x: 1, y: 2, z: 3 });
  assert.deepEqual(c.current, { x: 1, y: 2, z: 3 });
  c.fling(2, 2);
  assert.equal(c.step(2000), false);
});

test("a mouse's notches are told from a trackpad", () => {
  assert.equal(notched({ deltaMode: 0, wheelDeltaY: -120 }), true);
  assert.equal(notched({ deltaMode: 1, wheelDeltaY: 0 }), true);
  assert.equal(notched({ deltaMode: 0, wheelDeltaY: 12 }), false);
  assert.equal(notched({ deltaMode: 0, wheelDeltaY: 0, wheelDeltaX: 240 }), true);
});

test("a pinch let go at speed stays under the hand; a pan goes on", () => {
  const way0 = [], fingers = [[100, 100], [300, 200]];
  for (let i = 0; i < 5; i++) for (const k of [0, 1]) { // each finger's report, one after the other, 12 px further apart
    fingers[k] = [fingers[k][0] + (k ? 12 : -12), fingers[k][1] + (k ? 6 : -6)];
    keepTrail(way0, (fingers[0][0] + fingers[1][0]) / 2, (fingers[0][1] + fingers[1][1]) / 2, 1000 + i * 8);
  }
  assert.deepEqual(letGoSpeed(way0, 1036), [0, 0]);
  const way = [];
  for (let i = 0; i < 12; i++) keepTrail(way, i * 8, i * 4, 1000 + i * 8);
  assert.deepEqual(letGoSpeed(way, 1092), [1, 0.5]);
  assert.deepEqual(letGoSpeed(way, 1200), [0, 0]); // it had stopped first
});
