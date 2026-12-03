// A panned diagram's frame edges (src/lib/edgeSegments.ts): each side shows a
// border only along the stretch where hidden content lies past it.

import test from "node:test";
import assert from "node:assert/strict";
import { edgeSegments, edgeStroke, itemBoxes, segmentPath } from "../src/lib/edgeSegments.ts";

const view = { left: 100, top: 50, right: 500, bottom: 350 }; // 400 × 300
const box = (left, top, right, bottom) => ({ left, top, right, bottom });
const none = { left: [], right: [], top: [], bottom: [] };

test("everything on screen lights nothing", () => {
  assert.deepEqual(edgeSegments(view, [box(120, 60, 480, 340)]), none);
  // Within the slack of an edge still counts as on screen.
  assert.deepEqual(edgeSegments(view, [box(97, 47, 503, 353)]), none);
});

test("content to the right lights the right edge over its height only", () => {
  // Two nodes in the next column, starting a little apart, are one front.
  const s = edgeSegments(view, [box(600, 150, 700, 200), box(620, 220, 650, 260)]);
  assert.deepEqual(s, { ...none, right: [[100, 150], [170, 210]] });
});

test("only the item just out of view lights, not everything further beyond (3 Dec review)", () => {
  // The edge cuts a node at 150-200; far to the right there are things high and low that would light the whole side.
  const cut = box(450, 150, 700, 200);
  const far = [box(900, -40, 1100, 20), box(1000, 320, 1200, 420)];
  assert.deepEqual(edgeSegments(view, [cut, ...far]), { ...none, top: [[388, 400]], right: [[100, 150]], bottom: [[388, 400]] });
  // With nothing cut by the edge, the nearest thing past it is the front; the far ones still wait their turn.
  assert.deepEqual(edgeSegments(view, [box(560, 150, 700, 200), ...far]).right, [[100, 150]]);
});

test("a frame round other boxes gives way to what it holds", () => {
  const label = box(610, 160, 680, 180);
  const node = box(600, 150, 700, 200);
  const node2 = box(800, 250, 900, 300);
  const subgraph = box(580, 0, 1200, 400);
  const line = box(560, 100, 600, 100); // a connector's box holds nothing
  // The subgraph holds three boxes and goes; the node holds only its label and stays.
  assert.deepEqual(itemBoxes([subgraph, node, label, node2, line]), [node, label, node2, line]);
  // So a subgraph past the right edge lights its nearest node, not its whole height.
  assert.deepEqual(edgeSegments(view, itemBoxes([subgraph, node, label, node2])).right, [[100, 150]]);
  // The same box twice is kept, and so is a lone frame.
  assert.deepEqual(itemBoxes([node, { ...node }]).length, 2);
  assert.deepEqual(itemBoxes([subgraph]), [subgraph]);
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
  // Inset by half the 1.5 px stroke, so the line sits inside the frame.
  assert.equal(segmentPath("right", [100, 150], 400, 300, 8), "M 399.25 100 L 399.25 150");
  assert.equal(segmentPath("right", [0, 12], 400, 300, 8), "M 392 0.75 A 7.25 7.25 0 0 1 399.25 8 L 399.25 12");
  assert.equal(segmentPath("top", [388, 400], 400, 300, 8), "M 388 0.75 L 392 0.75 A 7.25 7.25 0 0 1 399.25 8");
  assert.equal(segmentPath("bottom", [0, 50], 400, 300, 0), "M 0 299.25 L 50 299.25");
});

test("something off to the side doesn't hide what is straight past an edge", () => {
  // A node straight above the view, 60px up, and another up and off to the right, only 10px up.
  const above = box(250, -60, 350, -10);
  const side = box(600, 0, 700, 40);
  // The top edge faces the node above (and still shows the corner towards the other).
  assert.deepEqual(edgeSegments(view, [above, side]).top, [[150, 250], [388, 400]]);
});

test("the edge's stroke is whole device pixels: 2 px at 1x, 1.5 at 2x", () => {
  assert.equal(edgeStroke(1), 2);
  assert.equal(edgeStroke(2), 1.5);
  assert.equal(edgeStroke(1.25), 1.6);
  assert.equal(edgeStroke(0.5), 2, "never under one device pixel");
  assert.equal(segmentPath("right", [100, 150], 400, 300, 8, 2), "M 399 100 L 399 150");
});
