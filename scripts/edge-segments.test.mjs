// A panned diagram's frame edges (src/lib/edgeSegments.ts): each side shows a
// border only along the stretch where hidden content lies past it.

import test from "node:test";
import assert from "node:assert/strict";
import { edgeSegments, segmentPath } from "../src/lib/edgeSegments.ts";

const view = { left: 100, top: 50, right: 500, bottom: 350 }; // 400 × 300
const box = (left, top, right, bottom) => ({ left, top, right, bottom });
const none = { left: [], right: [], top: [], bottom: [] };

test("everything on screen lights nothing", () => {
  assert.deepEqual(edgeSegments(view, [box(120, 60, 480, 340)]), none);
  // Within the slack of an edge still counts as on screen.
  assert.deepEqual(edgeSegments(view, [box(97, 47, 503, 353)]), none);
});

test("content to the right lights the right edge over its height only", () => {
  const s = edgeSegments(view, [box(450, 150, 700, 200), box(600, 220, 650, 260)]);
  assert.deepEqual(s, { ...none, right: [[100, 150], [170, 210]] });
});

test("nearby spans merge and long ones clip to the edge", () => {
  const s = edgeSegments(view, [box(600, 0, 700, 120), box(600, 72, 700, 500)]);
  assert.deepEqual(s.right, [[0, 300]]);
});

test("a small thing past the upper right shows as the corner of both edges", () => {
  const s = edgeSegments(view, [box(520, 10, 540, 30)]);
  assert.deepEqual(s, { ...none, top: [[388, 400]], right: [[0, 12]] });
});

test("a big thing up and to the right lights each edge as far as it reaches", () => {
  const s = edgeSegments(view, [box(300, -100, 900, 150)]);
  assert.deepEqual(s, { ...none, top: [[200, 400]], right: [[0, 100]] });
});

test("content on every side lights all four", () => {
  const s = edgeSegments(view, [box(0, 100, 50, 140), box(600, 100, 650, 140), box(200, 0, 260, 20), box(200, 400, 260, 420)]);
  assert.deepEqual(s, { left: [[50, 90]], right: [[50, 90]], top: [[100, 160]], bottom: [[100, 160]] });
});

test("a span reaching a corner carries on round it; one in the middle is a straight line", () => {
  assert.equal(segmentPath("right", [100, 150], 400, 300, 8), "M 399.5 100 L 399.5 150");
  assert.equal(segmentPath("right", [0, 12], 400, 300, 8), "M 392 0.5 A 7.5 7.5 0 0 1 399.5 8 L 399.5 12");
  assert.equal(segmentPath("top", [388, 400], 400, 300, 8), "M 388 0.5 L 392 0.5 A 7.5 7.5 0 0 1 399.5 8");
  assert.equal(segmentPath("bottom", [0, 50], 400, 300, 0), "M 0 299.5 L 50 299.5");
});
