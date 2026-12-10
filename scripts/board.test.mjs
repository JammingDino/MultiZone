// A board's maths (`src/lib/board.ts`): zooming about a point, erasing, and what loads.
import test from "node:test";
import assert from "node:assert/strict";
import { MAX_ZOOM, cleanItems, eraseAt, toBoard, zoomAt } from "../src/lib/board.ts";

test("zooming keeps the point under the cursor still, within the limits", () => {
  const v = { x: 40, y: -20, z: 1.5 };
  const before = toBoard(v, 300, 200);
  const after = toBoard(zoomAt(v, 300, 200, 2), 300, 200);
  assert.ok(Math.abs(before[0] - after[0]) < 1e-9 && Math.abs(before[1] - after[1]) < 1e-9);
  assert.equal(zoomAt(v, 0, 0, 1000).z, MAX_ZOOM);
});

test("the eraser takes the strokes it touches, width included, and nothing else", () => {
  const line = { t: "stroke", c: "ink", w: 4, p: [0, 0, 0.5, 100, 0, 0.5] };
  const dot = { t: "stroke", c: "red", w: 2, p: [50, 50, 0.5] };
  const all = [line, dot];
  assert.deepEqual(eraseAt(all, 50, 3, 1), [dot], "3 from the line: 2 of half-width plus 1 of eraser reaches it");
  assert.equal(eraseAt(all, 50, 3.5, 1), all, "3.5 does not");
  assert.deepEqual(eraseAt(all, 50, 51, 0.5), [line], "a one-point stroke is a dot");
  assert.equal(eraseAt(all, 50, 25, 1), all, "nothing touched: the same array, so nothing saves");
});

test("items the canvas cannot draw are left out on load", () => {
  const ok = { t: "stroke", c: "#000", w: 2, p: [0, 0, 0.5] };
  const note = { t: "note", x: 0, y: 0, w: 10, h: 10, s: "", bg: "#fde68a" };
  assert.deepEqual(cleanItems([ok, note, { t: "stroke", c: "#000", w: 2, p: [0, 0] }, { c: "#000", w: 2, p: [0, 0, 1] }, null, { t: "stroke", c: "#000", w: 2, p: [0, "x", 1] }, { t: "blob" }, { t: "image", x: 0, y: 0, w: 1, h: 1 }]), [ok, note]);
  assert.deepEqual(cleanItems({}), []);
});

test("the desk puts the board in a pane right of its source, even when they shared one", async () => {
  const { allGroups, deskLayout, groupOf, initialLayout, openTab } = await import("../src/lib/tabLayout.ts");
  const src = "/p/notes.pdf", board = "board:b1";
  const shared = openTab(openTab(initialLayout(), board), src);
  const l = deskLayout(shared, src, board);
  assert.notEqual(groupOf(l, src).id, groupOf(l, board).id, "split out of the source's pane");
  assert.equal(groupOf(l, src).active, src);
  assert.equal(groupOf(l, board).active, board);
  const fresh = deskLayout(initialLayout(), src, board);
  assert.notEqual(groupOf(fresh, src).id, groupOf(fresh, board).id, "not open yet: opened beside");
  assert.equal(allGroups(deskLayout(l, src, board)).length, allGroups(l).length, "already a desk: nothing moves");
});
