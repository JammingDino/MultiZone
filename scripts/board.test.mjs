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

// ── ink quality (src/lib/ink.ts) ──
const tri = (pts) => pts.flatMap(([x, y]) => [x, y, 0.5]);
const wobble = (i) => Math.sin(i * 7.3) * 1.2;

test("a held, nearly straight stroke snaps to a line, and onto 0 or 45 degrees when close", async () => {
  const { recognise } = await import("../src/lib/ink.ts");
  const pts = Array.from({ length: 30 }, (_, i) => [i * 10, 100 + wobble(i) + i * 0.4]);
  const r = recognise(tri(pts));
  assert.equal(r.k, "line");
  assert.ok(Math.abs(r.y2 - r.y1) < 1e-6, "a 2 degree slope is pulled flat");
  assert.equal(recognise(tri(Array.from({ length: 30 }, (_, i) => [i * 10, Math.sin(i / 3) * 60]))), null, "a wave stays a stroke");
});

test("a closed square snaps to a rectangle and a round loop to an ellipse", async () => {
  const { recognise } = await import("../src/lib/ink.ts");
  const side = (a, b) => Array.from({ length: 12 }, (_, i) => [a[0] + ((b[0] - a[0]) * i) / 12 + wobble(i), a[1] + ((b[1] - a[1]) * i) / 12 + wobble(i + 3)]);
  const sq = [...side([0, 0], [200, 0]), ...side([200, 0], [200, 120]), ...side([200, 120], [0, 120]), ...side([0, 120], [2, 2])];
  const r = recognise(tri(sq));
  assert.equal(r.k, "rect");
  assert.ok(r.x2 - r.x1 > 190 && r.y2 - r.y1 > 110);
  const circle = Array.from({ length: 60 }, (_, i) => [100 + 80 * Math.cos((i / 58) * 2 * Math.PI) + wobble(i), 100 + 50 * Math.sin((i / 58) * 2 * Math.PI)]);
  assert.equal(recognise(tri(circle)).k, "ellipse");
});

test("a long line with a barb doubling back at its end is an arrow", async () => {
  const { recognise } = await import("../src/lib/ink.ts");
  const shaft = Array.from({ length: 20 }, (_, i) => [i * 10, 0]);
  const barb = [[190, 0], [175, 14], [190, 0], [175, -14]];
  assert.equal(recognise(tri([...shaft, ...barb])).k, "arrow");
});

test("a scrub is a scribble; a plain curve, a line and a dot are not", async () => {
  const { isScribble } = await import("../src/lib/ink.ts");
  const zig = Array.from({ length: 40 }, (_, i) => [(i % 2 ? 60 : 0) + (i % 5), i * 2]);
  assert.equal(isScribble(tri(zig)), true);
  assert.equal(isScribble(tri(Array.from({ length: 40 }, (_, i) => [i * 5, Math.sin(i / 6) * 30]))), false);
  assert.equal(isScribble(tri([[0, 0], [100, 0]])), false);
});

test("smoothing trails the pen but ends near it; pressure curves keep 0 and 1", async () => {
  const { smoothStep, pressureCurve } = await import("../src/lib/ink.ts");
  const raw = [], sm = [];
  for (let i = 0; i < 30; i++) { raw.push(i * 10, i % 2 ? 6 : -6, 0.5); smoothStep(raw, sm); }
  const ys = sm.filter((_, i) => i % 3 === 1);
  assert.ok(Math.max(...ys.slice(5).map(Math.abs)) < 4, "a 6-unit zig-zag is halved or better");
  assert.ok(sm.at(-3) > 270, "and it keeps up along the line");
  for (const f of ["light", "normal", "firm"]) assert.deepEqual([pressureCurve(0, f), pressureCurve(1, f)], [0, 1]);
  assert.ok(pressureCurve(0.5, "light") > 0.5 && pressureCurve(0.5, "firm") < 0.5);
});

test("paper colours: a light one asks for dark ink, a dark one for light, a name for the theme's", async () => {
  const { isLight } = await import("../src/lib/ink.ts");
  assert.deepEqual([isLight("#fffbe6"), isLight("#1e293b"), isLight("#fff"), isLight("tomato"), isLight("")], [true, false, true, null, null]);
});
