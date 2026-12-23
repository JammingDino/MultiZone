// A board's maths (`src/lib/board.ts`): zooming about a point, erasing, and what loads.
import test from "node:test";
import assert from "node:assert/strict";
import { MAX_ZOOM, cleanItems, eraseAt, erasePart, taperAt, toBoard, widthAt, zoomAt } from "../src/lib/board.ts";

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

// ── selection and objects (src/lib/board.ts) ──
const B = await import("../src/lib/board.ts");
const stroke = { t: "stroke", c: "ink", w: 2, p: [10, 10, 0.5, 50, 10, 0.5] };
const rect = { t: "shape", k: "rect", c: "ink", w: 2, x1: 100, y1: 100, x2: 200, y2: 160 };
const note = { t: "note", x: 300, y: 300, w: 160, h: 120, s: "hi", bg: "#fde68a" };
const text = { t: "text", x: 0, y: 200, s: "ab\ncd", c: "ink", size: 20 };

test("the eraser takes a shape by its outline, and a note or text anywhere on it", () => {
  assert.equal(B.hits(rect, 150, 130, 1), false, "inside a rectangle is not touching it");
  assert.equal(B.hits(rect, 150, 101, 1), true, "its edge is");
  assert.equal(B.hits(note, 350, 350, 1), true);
  assert.equal(B.hits(text, 5, 205, 1), true);
  assert.equal(B.eraseAt([stroke, rect, note], 350, 350, 1).length, 2);
});

test("a line moved, turned, scaled or half rubbed out takes no more room in the save than it did", async () => {
  const { turnItems, rotateAbout } = await import("../src/lib/boardStyle.ts");
  const line = { t: "stroke", c: "ink", w: 2, p: Array.from({ length: 60 }, (_, i) => [+(i * 1.237).toFixed(3), +(Math.sin(i) * 9).toFixed(3), 0.52]).flat() }, size = JSON.stringify(line).length;
  let far = line;
  for (let i = 0; i < 200; i++) far = B.moveItem(far, 1 / 3, -1 / 7);
  far.p.forEach((n, i) => i % 3 < 2 && assert.ok(Math.abs(n - line.p[i] - (i % 3 ? -200 / 7 : 200 / 3)) < 0.002, "and 200 small moves don't drift"));
  for (const it of [far, B.scaleItem(line, 1.37, 1.37, 3, 4), rotateAbout(line, 1, 2, 0.3), turnItems([line], [0])[0], ...B.erasePart([line], 30, 0, 12)]) assert.ok(JSON.stringify(it).length < size * 1.25, `${JSON.stringify(it).length} from ${size}`);
});

test("moving and resizing a selection: strokes, shapes, notes and text all follow", () => {
  const m = B.moveItem(stroke, 5, -5);
  assert.deepEqual(m.p, [15, 5, 0.5, 55, 5, 0.5]);
  assert.deepEqual([B.moveItem(rect, 1, 2).x1, B.moveItem(note, 1, 2).y, B.moveItem(text, 1, 2).x], [101, 302, 1]);
  const big = B.scaleItem(note, 2, 2, 300, 300);
  assert.deepEqual([big.x, big.y, big.w, big.h], [300, 300, 320, 240]);
  assert.equal(B.scaleItem(text, 2, 2, 0, 0).size, 40, "a text box scales its font");
  assert.equal(B.scaleItem(stroke, 2, 2, 0, 0).w, 4);
  const box = B.unionBox([rect, note]);
  const r = B.resizeBy(box, 2, 460 + 40, 420 + 30);
  assert.deepEqual([r.ox, r.oy], [box[0] - 0, box[1] - 0], "the opposite corner stays put");
  assert.ok(r.sx > 1 && r.sy > 1);
  assert.equal(B.resizeBy(box, 2, 0, 0).sx, 0.05, "a box does not flip");
  assert.equal(B.cornerAt(box, box[2] + 3, box[3] - 3, 5), 2);
  assert.equal(B.cornerAt(box, 200, 200, 5), -1);
});

test("box select takes what it touches; lasso takes what has a point inside", () => {
  const all = [stroke, rect, note, text];
  assert.deepEqual(B.inBox(all, [0, 0, 120, 120]), [stroke, rect]);
  const lasso = [[290, 290], [480, 290], [480, 440], [290, 440]];
  assert.deepEqual(B.inLasso(all, lasso), [note]);
  assert.deepEqual(B.inLasso(all, lasso.slice(0, 2)), [], "two points are not a loop");
});

test("shapes, text, notes and pictures survive loading; broken ones do not", () => {
  const img = { t: "image", x: 0, y: 0, w: 10, h: 10, src: "data:image/png;base64,AAAA" };
  assert.deepEqual(B.cleanItems([stroke, rect, note, text, img]).length, 5);
  const g = { t: "graph", c: "ink", x: 0, y: 0, w: 100, h: 80, x0: -1, x1: 1, fns: ["x"] };
  assert.equal(B.cleanItems([g]).length, 1);
  assert.equal(B.cleanItems([{ ...g, fns: Array(7).fill("x") }, { ...g, fns: ["x".repeat(201)] }]).length, 0, "a graph is 1 to 6 curves, so a patched board cannot freeze the canvas");
  assert.deepEqual(B.cleanItems([{ ...rect, k: "star" }, { ...text, size: "big" }, { ...note, bg: 3 }]), []);
});

test("fit-to-content centres the items and never zooms in past 100%", () => {
  const items = [{ t: "note", x: 100, y: 100, w: 200, h: 100, s: "a", bg: "#fff" }];
  const v = B.fitView(items, 800, 600);
  assert.equal(v.z, 1);
  const [cx, cy] = [(100 + 100) * v.z + v.x, (100 + 50) * v.z + v.y];
  assert.ok(Math.abs(cx - 400) < 1e-6 && Math.abs(cy - 300) < 1e-6, "the box middle is the screen middle");
  assert.ok(B.fitView([{ ...items[0], w: 4000 }], 800, 600).z < 0.25, "a wide board zooms out to fit");
  assert.deepEqual(B.fitView([], 800, 600), { x: 0, y: 0, z: 1 });
});

test("a board's words become lines for the chat, and Mermaid is told from other text", () => {
  const lines = B.itemsText([
    { t: "note", x: 10, y: 20, w: 100, h: 80, s: "Buy milk\nand eggs", bg: "#fff" },
    { t: "shape", k: "arrow", c: "ink", w: 2, x1: 0, y1: 0, x2: 50, y2: 5 },
    { t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5, 1, 1, 0.5] },
  ]);
  assert.equal(lines, "- note at 10,20: Buy milk / and eggs\n- arrow from 0,0 to 50,5\n- 1 pen stroke");
  assert.ok(B.isFlowchart("flowchart TD\nA-->B") && B.isFlowchart("  graph LR;\nA-->B") && !B.isFlowchart("graph of the week"));
});

import { bindEnds, cloneItems, connectorPath, edgePoint, ensureId, hits, relink, moveItem } from "../src/lib/board.ts";

const box = (id, x, y, k = "rect") => ({ t: "shape", k, id, c: "ink", w: 2, x1: x, y1: y, x2: x + 100, y2: y + 60 });

test("a connector drawn between two items attaches to both and follows them", () => {
  const items = [box("a", 0, 0), box("b", 300, 0, "diamond"), { t: "shape", k: "arrow", c: "ink", w: 2, x1: 98, y1: 30, x2: 303, y2: 30 }];
  const bound = bindEnds(items, 2, 8);
  assert.deepEqual([bound[2].a, bound[2].b], ["a", "b"]);
  assert.equal(bound[2].x1, 100, "it leaves the box's edge");
  assert.equal(bound[2].x2, 300, "and meets the diamond's left point");
  // Move the diamond down: the connector's far end follows, its near end re-aims.
  const moved = relink(bound.map((it, i) => (i === 1 ? moveItem(it, 0, 200) : it)));
  assert.equal(moved[2].y2 > 100, true);
  assert.ok(moved[2].x1 > 0 && moved[2].y1 > 30, "the near end slides along the box toward the diamond");
  assert.equal(relink(moved), moved, "nothing moved: the same array, so nothing saves");
  // A deleted end lets go and stays where it was.
  const cut = relink(moved.filter((it) => it.id !== "b"));
  assert.equal(cut[1].b, undefined);
  assert.equal(cut[1].a, "a");
});

test("an end put on a box's edge stays at that place as the box moves; one inside faces the other end", () => {
  const on = bindEnds([box("a", 0, 0), { t: "shape", k: "arrow", c: "ink", w: 2, x1: 30, y1: 200, x2: 30, y2: 0 }], 1, 8);
  assert.deepEqual([on[1].b, on[1].bf, on[1].x2, on[1].y2], ["a", [0.3, 0], 30, 0], "held on the top edge, not swung to the bottom");
  const moved = relink(on.map((it, i) => (i === 0 ? moveItem(it, 50, 10) : it)));
  assert.deepEqual([moved[1].x2, moved[1].y2], [80, 10]);
  const inside = bindEnds([box("a", 0, 0), { t: "shape", k: "arrow", c: "ink", w: 2, x1: 50, y1: 200, x2: 50, y2: 30 }], 1, 8);
  assert.deepEqual([inside[1].bf, inside[1].y2], [undefined, 60], "inside: to the edge facing the other end");
});

test("a diamond's outline is where a connector meets it; a click inside a closed shape is not on its outline", () => {
  const d = box("d", 0, 0, "diamond");
  const [x, y] = edgePoint(d, 500, 30);
  assert.ok(Math.abs(x - 100) < 1e-6 && Math.abs(y - 30) < 1e-6);
  const [dx, dy] = edgePoint(d, 150, -200);
  assert.ok(Math.abs(Math.abs(dx - 50) / 50 + Math.abs(dy - 30) / 30 - 1) < 1e-6, "on the diamond");
  assert.equal(hits(d, 50, 30, 2), false);
  assert.equal(hits(d, 50, 0, 2), true, "its top corner");
});

test("an elbow routes with right angles and a pasted copy gets its own ids", () => {
  const e = { t: "shape", k: "arrow", c: "ink", w: 2, x1: 0, y1: 0, x2: 100, y2: 40, r: "elbow" };
  assert.deepEqual(connectorPath(e), [0, 0, 50, 0, 50, 40, 100, 40]);
  assert.equal(hits(e, 50, 20, 2), true);
  const items = [box("a", 0, 0), box("b", 300, 0), { t: "shape", k: "arrow", c: "ink", w: 2, x1: 100, y1: 30, x2: 300, y2: 30, a: "a", b: "b" }];
  const copy = cloneItems(items, items);
  assert.ok(copy[0].id !== "a" && copy[1].id !== "b");
  assert.deepEqual([copy[2].a, copy[2].b], [copy[0].id, copy[1].id]);
  const half = cloneItems([items[0], items[2]], items);
  assert.equal(half[1].b, undefined, "the end that was not copied is let go");
  const [withId, id] = ensureId([{ t: "text", x: 0, y: 0, s: "x", c: "ink", size: 10 }], 0);
  assert.equal(withId[0].id, id);
});

import { angleDeg, dimGeometry, fmtLen, itemsText, rulerGeometry, tickStep, unionBox } from "../src/lib/board.ts";

test("a dimension reads its length in the board's unit; an angle in degrees", () => {
  const mm = { unit: "mm", scale: 0.25 };
  assert.equal(fmtLen(200, mm), "50.0 mm");
  assert.equal(fmtLen(200, { unit: "px", scale: 1 }), "200 px");
  assert.equal(fmtLen(96, { unit: "in", scale: 1 / 96 }), "1.000 in");
  const dim = { t: "dim", c: "ink", w: 2, x1: 0, y1: 0, x2: 200, y2: 0, off: -28 };
  assert.match(itemsText([dim], mm), /dimension 50\.0 mm from 0,0 to 200,0/);
  assert.match(itemsText([{ ...dim, s: "Ø12" }], mm), /dimension Ø12/);
  const g = dimGeometry(dim);
  assert.deepEqual([g.len, g.p, g.q], [200, [0, -28], [200, -28]], "above a left-to-right line");
  assert.ok(Math.abs(angleDeg([0, 0], [10, 0], [0, 10]) - 90) < 1e-9);
  assert.ok(Math.abs(angleDeg([0, 0], [10, 0], [-10, 1e-9]) - 180) < 1e-6);
  assert.equal(angleDeg([0, 0], [0, 0], [1, 1]), 0, "a zero-length arm is not NaN");
  assert.match(itemsText([{ t: "angle", c: "ink", w: 2, x: 0, y: 0, x1: 10, y1: 0, x2: 0, y2: 10 }]), /angle 90\.0°/);
});

test("ruler ticks are 1, 2 or 5 of a power of ten and keep their gap; measuring items have a box and survive loading", () => {
  assert.equal(tickStep({ unit: "mm", scale: 0.2646 }), 5, "8 board units is 2.1 mm: the next step up is 5");
  assert.equal(tickStep({ unit: "px", scale: 1 }), 10);
  assert.equal(tickStep({ unit: "cm", scale: 0.02646 }), 0.5);
  const ruler = { t: "ruler", c: "ink", x1: 0, y1: 0, x2: 100, y2: 0 };
  assert.deepEqual(unionBox([ruler]), [0, 0, 100, 36]);
  const items = [ruler, { t: "dim", c: "ink", w: 2, x1: 0, y1: 0, x2: 5, y2: 5, off: 3 }, { t: "angle", c: "ink", w: 2, x: 0, y: 0, x1: 1, y1: 0, x2: 0, y2: 1 },
    { t: "symbol", kind: "resistor", c: "ink", x: 0, y: 0, w: 80, h: 40 }, { t: "symbol", kind: "nope", c: "ink", x: 0, y: 0, w: 80, h: 40 }, { t: "dim", c: "ink", w: 2, x1: 0 }];
  assert.equal(cleanItems(items).length, 4, "an unknown symbol and a half dimension are left out");
});

import { arcThrough3, parseArc, fitY, niceTicks, sampleGraph } from "../src/lib/graph.ts";
import { bounds, mathKey, mathSizes } from "../src/lib/board.ts";

test("a graph samples its functions over x and fits y to the curves, not the asymptotes", () => {
  assert.deepEqual(niceTicks(-10, 10, 5), [-10, -5, 0, 5, 10]);
  assert.deepEqual(niceTicks(0, 1, 5), [0, 0.2, 0.4, 0.6, 0.8, 1]);
  assert.deepEqual(niceTicks(1, 1), []);
  const g = { fns: ["x^2", "sqrt(x)"], x0: -2, x1: 2 };
  const s = sampleGraph(g);
  assert.equal(s.curves.length, 2);
  assert.equal(s.curves[0].length, 2 * 401);
  assert.equal(s.curves[0][1], 4, "x^2 at -2");
  assert.ok(Number.isNaN(s.curves[1][1]), "sqrt is not a number below 0");
  assert.deepEqual(sampleGraph({ ...g, y0: -1, y1: 9 }).y0, -1, "a set y range is kept");
  const [lo, hi] = sampleGraph({ fns: ["tan(x)"], x0: -3, x1: 3 }).curves.length ? fitY(Array.from({ length: 200 }, (_, i) => Math.tan(-3 + i * 0.03))) : [0, 0];
  assert.ok(hi < 1e4 && lo > -1e4 === true, "an asymptote does not set the range");
  assert.deepEqual(sampleGraph({ fns: ["x"], x0: 0, x1: 1, y0: 5, y1: 2 }).y0 !== 5, true, "an upside-down range is ignored");
});

test("an arc is a graph line: parsed, sampled as a circle, and built from three points", () => {
  assert.deepEqual(parseArc("arc(1, 2, 3, 0, pi*0+180)"), [1, 2, 3, 0, 180]);
  assert.equal(parseArc("arc(0,0,-1,0,90)"), null, "a radius must be above 0");
  assert.equal(parseArc("sin(x)"), null);
  const { curves } = sampleGraph({ fns: ["arc(0,0,2,0,180)"], x0: -3, x1: 3 });
  assert.equal(curves[0].length, 2 * 121);
  assert.ok(Math.abs(curves[0][0] - 2) < 1e-9 && Math.abs(curves[0][240] + 2) < 1e-9 && Math.abs(curves[0][121]) > 0.5, "from (2,0) up over the top to (-2,0)");
  const top = arcThrough3([2, 0], [0, 2], [-2, 0]);
  assert.deepEqual(parseArc(top), [0, 0, 2, 0, 180], "through the top, going the counter-clockwise way");
  assert.deepEqual(parseArc(arcThrough3([2, 0], [0, -2], [-2, 0])), [0, 0, 2, 180, 360], "through the bottom: the same ends, the other half");
  assert.equal(arcThrough3([0, 0], [1, 1], [2, 2]), null, "three points in a line have no arc");
});

test("typeset maths has the size the page measured, else an estimate; graphs and maths load and are targets for connectors", () => {
  const m = { t: "math", c: "ink", x: 10, y: 20, s: "x^2", size: 20 };
  assert.deepEqual(bounds(m), [10, 20, 10 + 3 * 20 * 0.6, 20 + 25]);
  mathSizes.set(mathKey(m), [48, 30]);
  assert.deepEqual(bounds(m), [10, 20, 58, 50]);
  const graph = { t: "graph", c: "ink", x: 0, y: 0, w: 300, h: 200, fns: ["sin(x)"], x0: -5, x1: 5 };
  assert.equal(cleanItems([graph, m, { ...graph, fns: [] }, { ...graph, y0: "a" }, { ...m, s: 4 }]).length, 2);
  const [bound] = [bindEnds([graph, { t: "shape", k: "arrow", c: "ink", w: 2, x1: 305, y1: 100, x2: 400, y2: 100 }], 1, 8)];
  assert.ok(bound[0].id && bound[1].a === bound[0].id, "a graph is something a connector can attach to");
});

test("pages split the items by `pg` and join back with the first page's items untagged", async () => {
  const { splitPages, joinPages, normPages, replayAt } = await import("../src/lib/boardPages.ts");
  const pages = [{ id: "a", name: "" }, { id: "b", name: "Two" }];
  const t = (s, pg) => ({ t: "text", x: 0, y: 0, s, c: "ink", size: 16, ...(pg ? { pg } : {}) });
  const lists = splitPages([t("1"), t("2", "b"), t("3", "gone"), t("4", "a")], pages);
  assert.deepEqual(lists.map((l) => l.map((i) => i.s)), [["1", "3", "4"], ["2"]], "an unknown page falls to the first");
  const all = joinPages(lists, pages);
  assert.deepEqual(all.map((i) => [i.s, i.pg]), [["1", undefined], ["3", undefined], ["4", undefined], ["2", "b"]]);
  assert.equal(normPages([]).length, 1);
  const s = { t: "stroke", c: "ink", w: 2, p: [0, 0, 1, 1, 1, 1, 2, 2, 1, 3, 3, 1], at: 1000, d: 400 };
  assert.deepEqual(replayAt([s], 900), []);
  assert.equal(replayAt([s], 1200)[0].p.length, 6, "halfway through, half the points");
  assert.equal(replayAt([s], 1500)[0], s, "after it, the stroke whole");
  assert.equal(replayAt([t("x")], 0).length, 1, "an item with no time is always there");
});

test("a replay follows page changes and brings an erased item back until it was erased", async () => {
  const { replayFrame } = await import("../src/lib/boardPages.ts");
  const pages = [{ id: "a", name: "" }, { id: "b", name: "" }];
  const t = (s, at) => ({ t: "text", x: 0, y: 0, s, c: "ink", size: 16, ...(at === undefined ? {} : { at }) });
  const lists = [[t("keep", 100)], [t("on b", 3000)]];
  const events = [{ at: 0, k: "page", id: "a" }, { at: 2500, k: "page", id: "b" }, { at: 1500, k: "erase", page: "a", item: t("erased", 200) }];
  const at = (ms) => { const f = replayFrame(lists, pages, events, ms, 0); return [f.page, f.items.map((i) => i.s)]; };
  assert.deepEqual(at(1000), [0, ["keep", "erased"]], "not erased yet");
  assert.deepEqual(at(1600), [0, ["keep"]], "erased");
  assert.deepEqual(at(2600), [1, []], "page two, its item not drawn yet");
  assert.deepEqual(at(3100), [1, ["on b"]]);
  assert.equal(replayFrame(lists, pages, [], 500, 1).page, 1, "no page events: the page the board is on");
});

test("the part eraser cuts a stroke in two where it touches, and takes other items whole", () => {
  const line = { t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5, 100, 0, 0.5] };
  const out = erasePart([line], 50, 0, 5);
  assert.equal(out.length, 2);
  assert.ok(out[0].p[out[0].p.length - 3] < 50 && out[1].p[0] > 50, "a gap in the middle, the ends kept");
  assert.equal(erasePart([line], 50, 40, 5)[0], line, "untouched: the same item");
  assert.equal(erasePart([{ t: "note", x: 0, y: 0, w: 10, h: 10, s: "", bg: "#fff" }], 5, 5, 3).length, 0);
});

test("pressure draws the original's curve, middle pressure at the set width, and the ends taper", () => {
  assert.ok(Math.abs(widthAt(4, 0.5) - 4) < 1e-9);
  assert.ok(widthAt(4, 0) < widthAt(4, 0.5) && widthAt(4, 1) > widthAt(4, 0.5));
  assert.ok(Math.abs(taperAt(0, 100, 4) - 0.6 * 1) < 1e-9 && taperAt(50, 100, 4) === 1);
});

// ── arranging a selection (src/lib/boardArrange.ts) ──
const noteAt = (x, y, w, h) => ({ t: "note", x, y, w, h, s: "", bg: "#fff" });

test("a drag is drawn onto another item's edge or middle, with a line to show it", async () => {
  const { snapMove, guideTargets } = await import("../src/lib/boardArrange.ts");
  const items = [noteAt(0, 0, 100, 50), noteAt(300, 200, 100, 50), { t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5, 9, 9, 0.5] }];
  const targets = guideTargets(items, new Set([1]), [-1000, -1000, 1000, 1000]);
  assert.equal(targets.length, 1, "loose ink is not something to line up with, and the moving item is not its own target");
  const r = snapMove([300, 200, 400, 250], targets, -2, -148, 6);
  assert.equal(r.dx, -2, "nothing to line up with near x 298: unchanged");
});

test("a drag within range snaps and names the line it lined up on", async () => {
  const { snapMove } = await import("../src/lib/boardArrange.ts");
  const r = snapMove([0, 100, 100, 150], [[0, 0, 100, 50]], 3, 0, 6);
  assert.equal(r.dx, 0, "3 to the right of the left edges meeting: back to 0");
  assert.equal(r.dy, 0, "100 is far from 50, 25, 0");
  assert.ok(r.guides.some((g) => g.axis === "x" && g.v === 0 && g.lo === 0 && g.hi === 150), "a vertical line from the target's top to the moved box's bottom");
  assert.equal(snapMove([0, 100, 100, 150], [[0, 0, 100, 50]], 30, 0, 6).dx, 30, "out of range: free");
});

test("snap to grid puts the corner on a grid point", async () => {
  const { snapGrid } = await import("../src/lib/boardArrange.ts");
  assert.deepEqual(snapGrid([10, 10, 50, 50], 20, 7, 32), { dx: 22, dy: 22 }, "30 -> 32 and 17 -> 32");
});

test("flip mirrors in the middle of the box; twice is the same", async () => {
  const { flipItems } = await import("../src/lib/boardArrange.ts");
  const line = { t: "shape", k: "line", c: "ink", w: 2, x1: 0, y1: 0, x2: 10, y2: 4 };
  const b = [0, 0, 100, 50];
  const f = flipItems([line, noteAt(0, 0, 20, 10), { t: "image", x: 0, y: 0, w: 10, h: 10, src: "x" }], "x", b);
  assert.deepEqual([f[0].x1, f[0].x2, f[0].y2], [100, 90, 4]);
  assert.equal(f[1].x, 80, "a note is carried across, not mirrored");
  assert.equal(f[2].fx, true);
  assert.deepEqual(flipItems(flipItems([line], "y", b), "y", b), [line]);
  const d = flipItems([{ t: "dim", c: "ink", w: 2, x1: 0, y1: 0, x2: 10, y2: 0, off: 5 }], "y", b)[0];
  assert.equal(d.off, -5, "mirrored: the line stays on the same side of what it measures");
});

test("front and back keep the order of what moves; groups select together and copy as groups", async () => {
  const { reorder, withGroups, toggleGroup } = await import("../src/lib/boardArrange.ts");
  const { cloneItems } = await import("../src/lib/board.ts");
  const a = noteAt(0, 0, 1, 1), b = noteAt(1, 0, 1, 1), c = noteAt(2, 0, 1, 1), d = noteAt(3, 0, 1, 1);
  const front = reorder([a, b, c, d], [0, 2], "front");
  assert.deepEqual(front.items, [b, d, a, c]);
  assert.deepEqual(front.sel, [2, 3]);
  assert.deepEqual(reorder([a, b, c, d], [1, 3], "back").items, [b, d, a, c]);
  const grouped = toggleGroup([a, b, c], [0, 2], "G");
  assert.deepEqual(withGroups(grouped, [2]), [0, 2], "picking one picks the group");
  assert.equal(toggleGroup(grouped, [0, 2], "H")[2].g, undefined, "any grouped: all let go");
  const mixed = toggleGroup(grouped, [0, 1, 2], "M");
  assert.ok(mixed.every((i) => i.g === "M"), "a group plus a free item becomes one group, not let go");
  const two = toggleGroup(toggleGroup(mixed.map(({ g: _g, ...r }) => r), [0, 1], "P"), [2], "Q");
  assert.ok(toggleGroup(two, [0, 1, 2], "R").every((i) => i.g === "R"), "two groups merge");
  const copies = cloneItems([grouped[0], grouped[2], b], grouped);
  assert.equal(copies[0].g, copies[1].g);
  assert.notEqual(copies[0].g, "G", "a copy is a group of its own");
  assert.equal(copies[2].g, undefined);
});

test("a frame is hit by its edge or name, and holds what lies inside", async () => {
  const { hits, cleanItems } = await import("../src/lib/board.ts");
  const { insideFrames, framesOf } = await import("../src/lib/boardArrange.ts");
  const f = { t: "frame", x: 0, y: 100, w: 400, h: 300, s: "Intro" };
  assert.ok(hits(f, 200, 100, 3), "its top edge");
  assert.ok(hits(f, 10, 90, 3), "its name");
  assert.ok(!hits(f, 200, 250, 3), "inside is for what is written there");
  assert.equal(cleanItems([f, { t: "frame", x: 0, y: 0, w: 0, h: 5 }]).length, 1);
  const { inBox } = await import("../src/lib/board.ts");
  assert.deepEqual(inBox([f, noteAt(50, 150, 40, 40)], [40, 140, 100, 200]).map((i) => i.t), ["note"], "a box inside a frame picks what is in it, not the frame");
  assert.equal(inBox([f], [-10, 60, 500, 500]).length, 1, "boxed whole, the frame is picked");
  const inner = noteAt(50, 150, 40, 40), outer = noteAt(500, 150, 40, 40);
  assert.deepEqual(insideFrames([f, inner, outer], [0]), [1]);
  const g = { ...f, y: 600 };
  assert.deepEqual(framesOf([g, f]), [f, g], "down the board");
});

test("a locked item is not erased", () => {
  const a = { t: "stroke", c: "ink", w: 4, p: [0, 0, 0.5, 100, 0, 0.5], lk: true };
  const all = [a];
  assert.equal(eraseAt(all, 50, 0, 3), all);
  assert.equal(erasePart(all, 50, 0, 3), all);
});

test("Shift keeps a line to 15 degrees and a box square; Alt draws a box from its centre", async () => {
  const { constrainDrag } = await import("../src/lib/board.ts");
  const [, e] = constrainDrag([0, 0], [100, 12], true, true, false);
  assert.ok(Math.abs(e[1]) < 1e-9 && Math.abs(e[0] - Math.hypot(100, 12)) < 1e-9, "7 degrees is pulled flat, length kept");
  assert.deepEqual(constrainDrag([0, 0], [40, -90], false, true, false), [[0, 0], [90, -90]], "square, the way it was dragged");
  assert.deepEqual(constrainDrag([10, 10], [30, 50], false, false, true), [[-10, -30], [30, 50]], "from the centre");
  assert.deepEqual(constrainDrag([10, 10], [30, 50], true, false, true), [[10, 10], [30, 50]], "a line ignores Alt");
});

test("a held triangle snaps to a 3-sided polygon and a held diamond to a diamond", async () => {
  const { recognise } = await import("../src/lib/ink.ts");
  const side = (a, b, n = 14) => Array.from({ length: n }, (_, i) => [a[0] + ((b[0] - a[0]) * i) / n + wobble(i), a[1] + ((b[1] - a[1]) * i) / n + wobble(i + 3)]);
  const t = recognise(tri([...side([100, 0], [200, 170]), ...side([200, 170], [0, 170]), ...side([0, 170], [99, 2])]));
  assert.equal(t?.k, "poly"); assert.equal(t?.n, 3);
  const d = recognise(tri([...side([100, 0], [200, 80]), ...side([200, 80], [100, 160]), ...side([100, 160], [0, 80]), ...side([0, 80], [98, 2])]));
  assert.equal(d?.k, "diamond");
});

test("Tab grows a child under a box, joined by an elbow; Enter a sibling beside it under the same parent", async () => {
  const { growTree } = await import("../src/lib/boardArrange.ts");
  const root = { t: "shape", k: "rect", c: "ink", w: 3, x1: 0, y1: 0, x2: 120, y2: 60, s: "Start", rr: 10 };
  const a = growTree([root], 0, "child");
  const kid = a.items[a.index], edge = a.items.at(-1);
  assert.equal(kid.k, "rect"); assert.equal(kid.s, undefined, "the label is not copied");
  assert.ok(kid.y1 > 60, "below"); assert.equal(kid.x2 - kid.x1, 120, "same size");
  assert.equal(edge.r, "elbow"); assert.equal(edge.a, a.items[0].id); assert.equal(edge.b, kid.id);
  const b = growTree(a.items, a.index, "sibling");
  const sib = b.items[b.index];
  assert.equal(sib.y1, kid.y1, "on the same row"); assert.ok(sib.x1 > kid.x2, "to the right, in free space");
  assert.equal(b.items.at(-1).a, a.items[0].id, "the same parent");
  assert.equal(growTree([{ t: "stroke", c: "ink", w: 2, p: [] }], 0, "child").index, -1, "not a box: nothing");
});

test("fill, line style, opacity and corners go only where they mean something, and copy with the style", async () => {
  const { restyle, lookOf, paintLook } = await import("../src/lib/boardStyle.ts");
  const items = [
    { t: "shape", k: "rect", c: "ink", w: 3, x1: 0, y1: 0, x2: 10, y2: 10 },
    { t: "shape", k: "line", c: "ink", w: 3, x1: 0, y1: 0, x2: 10, y2: 10 },
    { t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5] },
    { t: "stroke", c: "#ff0", w: 22, p: [0, 0, 0.5], e: true },
  ];
  const out = restyle(items, [0, 1, 2, 3], { f: "#eef1ff", dash: 3, o: 0.5, rr: 12 });
  assert.deepEqual([out[0].f, out[0].dash, out[0].o, out[0].rr], ["#eef1ff", 3, 0.5, 12]);
  assert.equal(out[1].f, undefined, "a line has no fill"); assert.equal(out[1].dash, 3); assert.equal(out[1].rr, undefined);
  assert.equal(out[2].o, 0.5, "a pen stroke takes opacity"); assert.equal(out[2].dash, undefined);
  assert.equal(out[3].o, 0.5, "and so does a highlighter"); assert.equal(out[3].f, undefined);
  const off = restyle(out, [0], { f: "", dash: 0, o: 1 });
  assert.deepEqual([off[0].f, off[0].dash, off[0].o], [undefined, undefined, undefined], "none, solid and 1 take them off");
  const pasted = paintLook(items, [1], lookOf(out[0]));
  assert.equal(pasted[1].dash, 3, "paste style carries the line style"); assert.equal(pasted[1].f, undefined);
});

test("the middles of a selection's sides are handles that stretch it one way", async () => {
  const { cornerAt, resizeBy } = await import("../src/lib/board.ts");
  const b = [0, 0, 100, 50];
  assert.equal(cornerAt(b, 50, 0, 4), 4); assert.equal(cornerAt(b, 100, 25, 4), 5); assert.equal(cornerAt(b, 50, 50, 4), 6); assert.equal(cornerAt(b, 0, 25, 4), 7);
  assert.equal(cornerAt(b, 100, 50, 4), 2, "corners still win where they are");
  assert.deepEqual(resizeBy(b, 5, 150, 999), { sx: 1.5, sy: 1, ox: 0, oy: 0 }, "right side: across only, the left stays");
  assert.deepEqual(resizeBy(b, 4, 999, -50), { sx: 1, sy: 2, ox: 0, oy: 50 }, "top side: up only, the bottom stays");
});

import { rotateAbout } from "../src/lib/boardStyle.ts";
import { flipItems } from "../src/lib/boardArrange.ts";
import { turnHandleAt } from "../src/lib/board.ts";
test("free turning: a box turns about a point and is hit, bounded and flipped as turned", () => {
  const rect = { t: "shape", k: "rect", c: "ink", w: 0, x1: -20, y1: -5, x2: 20, y2: 5 };
  const q = rotateAbout(rect, 0, 0, Math.PI / 2);
  assert.ok(Math.abs(q.rot - Math.PI / 2) < 1e-9);
  const b = bounds(q); // a 40 x 10 box turned upright is 10 x 40
  assert.ok(Math.abs(b[2] - b[0] - 10) < 1e-9 && Math.abs(b[3] - b[1] - 40) < 1e-9);
  assert.ok(hits(q, 5, 15, 1), "on the turned long side");
  assert.ok(!hits(q, 15, 5, 1), "where the side was before turning");
  const off = rotateAbout(rect, 100, 0, Math.PI); // about another point: the middle goes round
  assert.deepEqual([off.x1 + off.x2, off.y1 + off.y2].map((v) => Math.round(v / 2) + 0), [200, 0]);
  assert.equal(rotateAbout(q, 0, 0, -Math.PI / 2).rot, undefined, "turned back: no rot left");
  const line = rotateAbout({ t: "shape", k: "line", c: "ink", w: 1, x1: 0, y1: 0, x2: 10, y2: 0 }, 0, 0, Math.PI / 2);
  assert.equal(line.rot, undefined);
  assert.ok(Math.abs(line.x2) < 1e-9 && Math.abs(line.y2 - 10) < 1e-9);
  assert.equal(flipItems([{ ...rect, rot: 0.5 }], "x", [-20, -5, 20, 5])[0].rot, -0.5);
  assert.deepEqual(turnHandleAt([0, 100, 40, 140], 2), [20, 85]);
});
test("a box turned a quarter stretches along what is seen", async () => {
  const { scaleItem } = await import("../src/lib/board.ts");
  const q = { t: "shape", k: "rect", c: "ink", w: 0, x1: -20, y1: -5, x2: 20, y2: 5, rot: Math.PI / 2 }; // seen as 10 wide, 40 tall
  const b = bounds(scaleItem(q, 1, 2, 0, -20)); // twice as tall about its top
  assert.ok(Math.abs(b[3] - b[1] - 80) < 1e-6 && Math.abs(b[2] - b[0] - 10) < 1e-6 && Math.abs(b[1] + 20) < 1e-6);
});

import { followEdge, snapTurn, stencilHit, RULER_W, PROT_R, knobAt, toScreen } from "../src/lib/stencil.ts";
test("stencils: hits, following an edge or the protractor's curve, and the knob's steps", () => {
  const v = { x: 0, y: 0, z: 2 }, ruler = { kind: "ruler", x: 100, y: 100, ang: 0 }; // centre on screen at (200, 200)
  assert.deepEqual(stencilHit(ruler, v, 200, 200 + RULER_W / 2 + 3), { what: "edge", kind: "edge", side: 1 });
  assert.deepEqual(stencilHit(ruler, v, 200, 200), { what: "body" });
  const [kx, ky] = toScreen(ruler, v, ...knobAt(ruler));
  assert.deepEqual(stencilHit(ruler, v, kx, ky), { what: "knob" });
  assert.equal(stencilHit(ruler, v, 200, 400), null);
  const along = followEdge(ruler, v, { what: "edge", kind: "edge", side: 1 }, 2, 260, 260); // a wobble off the edge is put back on it
  assert.deepEqual(along.p.map(Math.round), [260, 200 + RULER_W / 2 + 2]);
  const turned = { ...ruler, ang: Math.PI / 2 }; // upright: the edge on the screen's left side
  assert.deepEqual(followEdge(turned, v, { what: "edge", kind: "edge", side: 1 }, 0, 100, 230).p.map(Math.round), [200 - RULER_W / 2, 230]);
  const prot = { kind: "protractor", x: 100, y: 100, ang: 0 };
  const top = followEdge(prot, v, { what: "edge", kind: "arc", side: 1 }, 0, 200, 50); // straight up from the centre reads 90 degrees
  assert.deepEqual(top.p.map(Math.round), [200, 200 - PROT_R]);
  assert.equal(Math.round(top.deg), 90);
  assert.ok(Math.abs(snapTurn(-(14 * Math.PI) / 180) + (15 * Math.PI) / 180) < 1e-9, "within 2 degrees of 15: 15");
  assert.equal(Math.round((-snapTurn(-(22.4 * Math.PI) / 180) * 180) / Math.PI), 22);
});

test("an arrow tied to a turned box meets its turned edge", () => {
  const box = { t: "shape", k: "rect", c: "ink", w: 2, x1: -100, y1: -20, x2: 100, y2: 20, rot: Math.PI / 2 }; // a tall box now
  const [x, y] = edgePoint(box, 0, -500); // straight up: the turned box reaches 100 up, not 20
  assert.ok(Math.abs(x) < 1e-6 && Math.abs(y + 100) < 1e-6, `${x}, ${y}`);
  const [x2, y2] = edgePoint(box, 500, 0); // across: only 20 wide now
  assert.ok(Math.abs(x2 - 20) < 1e-6 && Math.abs(y2) < 1e-6, `${x2}, ${y2}`);
});

test("a box drawn over a PDF page picks the ink on it, not the page", async () => {
  const { inBox } = await import("../src/lib/board.ts");
  const page = { t: "image", x: 0, y: 0, w: 600, h: 800, src: "x" }, ink = { t: "stroke", c: "ink", w: 2, p: [100, 100, 0.5, 120, 110, 0.5] };
  assert.deepEqual(inBox([page, ink], [50, 50, 200, 200]), [ink]);
  assert.deepEqual(inBox([page, ink], [-10, -10, 700, 900]), [page, ink], "boxed whole, the page comes too");
});

test("a moment arrow is three quarters of a circle ending at the drag's end; a polyline's points move, scale and flip with it", async () => {
  const { momentArrow } = await import("../src/lib/boardArc.ts");
  const { moveItem, scaleItem, bounds } = await import("../src/lib/board.ts");
  const { flipItems } = await import("../src/lib/boardArrange.ts");
  const m = momentArrow(0, 0, 50, 0, { c: "ink", w: 2 });
  assert.deepEqual([m.x2, m.y2], [50, 0], "the head lands where the drag ended");
  assert.ok(Math.abs(m.x1) < 1e-6 && Math.abs(m.y1 + 50) < 1e-6, "it starts a quarter turn on, at the top (anticlockwise on screen)");
  assert.deepEqual(bounds(m).map(Math.round), [-51, -51, 51, 51], "its box is the arc's, not its ends'");
  const p = { t: "shape", k: "arrow", c: "ink", w: 2, x1: 0, y1: 0, x2: 20, y2: 0, pts: [0, 0, 10, 10, 20, 0] };
  assert.deepEqual(moveItem(p, 5, 1).pts, [5, 1, 15, 11, 25, 1]);
  assert.deepEqual(scaleItem(p, 2, 2, 0, 0).pts, [0, 0, 20, 20, 40, 0]);
  assert.deepEqual(flipItems([p], "y", [0, 0, 20, 10])[0].pts, [0, 10, 10, 0, 20, 10]);
});

test("junction dots: three wire ends, two wires on a part's terminal, a wire ending on another's middle; and parts are named R1, R2", async () => {
  const { junctions } = await import("../src/lib/board.ts");
  const { nextName } = await import("../src/lib/symbols.ts");
  const w = (x1, y1, x2, y2, more = {}) => ({ t: "shape", k: "line", r: "elbow", c: "ink", w: 2, x1, y1, x2, y2, ...more });
  assert.deepEqual(junctions([w(0, 0, 100, 0), w(100, 0, 200, 0)]), [], "two wires end to end: no dot");
  assert.deepEqual(junctions([w(0, 0, 100, 0), w(100, 0, 200, 0), w(100, 0, 100, 100)]), [[100, 0]], "three ends");
  const part = { t: "symbol", id: "r", kind: "resistor", c: "ink", x: 100, y: -20, w: 80, h: 40 };
  assert.deepEqual(junctions([part, w(0, 0, 100, 0, { b: "r" }), w(100, 0, 100, 100, { a: "r" })]), [[100, 0]], "two wires on a terminal: the lead is the third");
  assert.deepEqual(junctions([w(0, 0, 200, 0), w(100, 0, 100, 100)]), [[100, 0]], "a T");
  assert.equal(nextName([{ t: "symbol", kind: "resistor", s: "R1" }, { t: "symbol", kind: "resistor", s: "R2 = 4.7k" }], "resistor"), "R3");
  assert.equal(nextName([], "ground"), "");
});

test("an attached dimension follows what it measures; path length and area", async () => {
  const { attachDim, relink, moveItem, scaleItem, polyArea, pathLen, fmtArea } = await import("../src/lib/board.ts");
  const box = { t: "shape", k: "rect", c: "ink", w: 2, x1: 0, y1: 0, x2: 100, y2: 50 };
  const dim = { t: "dim", c: "ink", w: 2, x1: 0, y1: 50, x2: 100, y2: 50, off: 20 };
  const tied = attachDim([box, dim], 1, 4);
  assert.ok(tied[0].id && tied[1].ar && tied[1].br, "both ends tied, the box named");
  const grown = relink([scaleItem(tied[0], 2, 1, 0, 0), tied[1]]);
  assert.deepEqual([grown[1].x1, grown[1].x2], [0, 200], "the box twice as wide: the dimension reads it");
  const moved = relink([moveItem(tied[0], 10, 5), tied[1]]);
  assert.deepEqual([moved[1].x1, moved[1].y1, moved[1].x2, moved[1].y2], [10, 55, 110, 55]);
  assert.equal(attachDim([dim], 0, 4)[0], dim, "on bare board: free");
  assert.equal(polyArea([0, 0, 10, 0, 10, 10, 0, 10]), 100);
  assert.equal(pathLen([0, 0, 3, 4, 3, 10]), 11);
  assert.equal(fmtArea(100, { unit: "cm", scale: 0.1 }), "1.00 cm²");
});

test("text with $…$ is typeset: words in sans, maths as TeX, a row a line", async () => {
  const { inlineTex } = await import("../src/lib/board.ts");
  const t = (s, more = {}) => ({ t: "text", x: 1, y: 2, s, c: "ink", size: 20, ...more });
  assert.equal(inlineTex(t("plain words")), null);
  assert.equal(inlineTex(t("costs $5 and $6")), null, "money, by Pandoc's rule");
  assert.equal(inlineTex(t("a \\$ sign and $x$")).s, "\\textsf{a \\$ sign and }x");
  assert.equal(inlineTex(t("so $E = mc^2$ holds")).s, "\\textsf{so }E = mc^2\\textsf{ holds}");
  assert.equal(inlineTex(t("$a$\n50% & more", { al: "c" })).s, "\\begin{array}{c}a\\\\\\textsf{50\\% \\& more}\\end{array}");
  assert.equal(inlineTex(t("$x$", { calc: true })), null, "a calc block stays a worksheet");
});

test("a part laid by a drag spans it: leads stretch, body keeps its size, turned along the drag; wires keep their terminal", async () => {
  const { spanning, pinsOf, squareUp, swapKind, mapper } = await import("../src/lib/symbols.ts");
  const { relink, bindEnds, moveItem, bounds } = await import("../src/lib/board.ts");
  const near = (a, b) => Math.abs(a - b) < 1e-6;
  const r = spanning("resistor", [0, 0], [200, 0]);
  assert.ok(near(r.w, 200) && !r.rot, "flat: no turn");
  const [a, b] = pinsOf(r);
  assert.ok(near(a.x, 0) && near(a.y, 0) && near(b.x, 200) && near(b.y, 0), "terminals on the drag's ends");
  assert.ok(near(mapper(r).k, 1), "the body keeps its own size");
  const v = spanning("resistor", [0, 0], [0, 120]);
  const [va, vb] = pinsOf(v);
  assert.ok(near(va.x, 0) && near(va.y, 0) && near(vb.x, 0) && near(vb.y, 120), "stood on end");
  assert.ok(near(bounds(v)[2] - bounds(v)[0], 24), "turned box: as wide as the part is tall");
  assert.deepEqual(squareUp([0, 0], [100, 5]).map(Math.round), [100, 0], "nearly flat lies flat");
  const c = swapKind({ ...r, s: "R1" }, "capacitor");
  assert.ok(near(c.w, 200) && c.s === undefined, "changed to another two-terminal part: same span, R1 dropped");
  const g = { t: "symbol", id: "g", kind: "and", c: "ink", x: 0, y: 0, w: 84, h: 50 };
  const wire = { t: "shape", k: "line", r: "elbow", c: "ink", w: 2, x1: -50, y1: 35, x2: 0, y2: 35 };
  const tied = bindEnds([g, wire], 1, 4);
  assert.equal(tied[1].bp, "b", "the wire is on the lower input");
  const moved = relink([moveItem(tied[0], 10, 20), tied[1]]);
  assert.deepEqual([moved[1].x2, moved[1].y2], [10, 55], "and stays on it as the gate moves");
});

test("a polyline's ends are tied to what they touch and follow it", async () => {
  const { bindEnds, relink, moveItem } = await import("../src/lib/board.ts");
  const box = { t: "shape", k: "rect", c: "ink", w: 2, x1: 100, y1: -20, x2: 140, y2: 20 };
  const pl = { t: "shape", k: "line", c: "ink", w: 2, x1: 0, y1: 0, x2: 100, y2: 0, pts: [0, 0, 50, 40, 100, 0] };
  const tied = bindEnds([box, pl], 1, 4);
  assert.ok(tied[1].b && !tied[1].a, "the end on the box is tied");
  const moved = relink([moveItem(tied[0], 30, 0), tied[1]]);
  const p = moved[1].pts;
  assert.deepEqual([p[0], p[1], p[2], p[3]], [0, 0, 50, 40], "the free end and the corner stay");
  assert.ok(Math.abs(p[4] - 130) < 1 && p[4] === moved[1].x2, "the tied end goes with the box");
});

test("a note's $…$ is typeset inside its paper", async () => {
  const { inlineTex } = await import("../src/lib/board.ts");
  const m = inlineTex({ t: "note", x: 10, y: 20, w: 200, h: 100, s: "so $E = mc^2$", bg: "#fde68a" });
  assert.deepEqual([m.x, m.y, m.size, m.s], [18, 28, 16, "\\textsf{so }E = mc^2"]);
  assert.equal(inlineTex({ t: "note", x: 0, y: 0, w: 1, h: 1, s: "$5 and $6", bg: "#fff" }), null);
});

import { calibrate } from "../src/lib/board.ts";
test("calibrate: a line of known length sets the scale, in the unit typed", () => {
  assert.deepEqual(calibrate(200, "50", { unit: "px", scale: 1 }), { unit: "mm", scale: 0.25 }, "a bare number on a px board is mm");
  assert.deepEqual(calibrate(200, "10 cm", { unit: "mm", scale: 1 }), { unit: "cm", scale: 0.05 });
  assert.deepEqual(calibrate(400, "2,5 m", { unit: "mm", scale: 1 }), { unit: "mm", scale: 6.25 });
  assert.equal(calibrate(200, "", { unit: "mm", scale: 1 }), null);
  assert.equal(calibrate(0, "5", { unit: "mm", scale: 1 }), null);
});

import { dropIndex } from "../src/lib/boardPages.ts";
test("a page dragged in the Pages list lands where it is let go", () => {
  const mids = [10, 30, 50, 70]; // four rows, 20 apart
  assert.equal(dropIndex(mids, 0, 55), 2, "the first, let go past the third's middle, is third");
  assert.equal(dropIndex(mids, 3, 5), 0, "the last, let go above everything, is first");
  assert.equal(dropIndex(mids, 1, 32), 1, "barely moved: stays");
  assert.equal(dropIndex(mids, 1, 999), 3);
});

import { bounds as bounds3, dimLeader } from "../src/lib/board.ts";
test("a radius reads off a leader past the circle, toward the side it leans, inside its box", () => {
  const r = { t: "dim", c: "ink", w: 1.5, x1: 100, y1: 100, x2: 135.36, y2: 64.64, off: 0, k: "r" }; // up and to the right, radius 50
  const l = dimLeader(r);
  assert.equal(l.side, 1);
  assert.ok(Math.hypot(l.t[0] - 100, l.t[1] - 100) > 50 + 10, "the leader runs on past the circle");
  assert.equal(l.s[1], l.t[1], "the shoulder is level");
  const b = bounds3(r);
  assert.ok(b[2] > l.s[0] + 20 && b[0] <= 100, "the box takes in the words beyond the shoulder");
  assert.equal(dimLeader({ ...r, x2: 64.64 }).side, -1, "leaning left, the words go left");
});

import { bendPoint, bendTo, bounds as bounds4, connectorPath as path4, scaleItem as scale4 } from "../src/lib/board.ts";
test("a line's middle bends it, as the original's handle: the curve runs through the bend, and back on the chord it is straight", () => {
  const l = { t: "shape", k: "line", c: "ink", w: 2, x1: 0, y1: 0, x2: 100, y2: 0 };
  const cv = bendTo(l, 50, 30, 10);
  assert.deepEqual(cv, [0.5, 0.3]);
  const b = { ...l, cv }, p = path4(b);
  assert.equal(p.length, 50, "24 steps");
  assert.deepEqual([p[24], p[25]].map(Math.round), [50, 30], "the curve's middle is where the handle was let go");
  assert.deepEqual(bendPoint(b), [50, 30]);
  assert.ok(bounds4(b)[3] >= 30, "its box takes in the bulge");
  assert.equal(bendTo(l, 52, 4, 10), undefined, "near the chord's middle: straight again");
  assert.deepEqual(bendPoint(scale4(b, 2, -1, 0, 0)), [100, -60], "a mirror bends it the other way; the bend is a share of the length, as the original's");
  assert.equal(cleanItems([{ ...b, cv: [1] }]).length, 0, "a bend of the wrong shape does not load");
  assert.equal(cleanItems([b]).length, 1);
});

test("a pasted copy of a notebook's item is not the notebook's to redraw", () => {
  const items = [{ t: "note", id: "nb1-0", nb: "nb1", x: 0, y: 0, w: 10, h: 10, s: "pH 7.2", bg: "#fff" }];
  const [copy] = cloneItems(items, items);
  assert.equal("nb" in copy, false);
  assert.notEqual(copy.id, "nb1-0");
  assert.equal(items[0].nb, "nb1", "the original stays the notebook's");
});

test("a connector on typeset maths stays where it was left until the maths has a size", async () => {
  const { relink, mathSizes, mathKey } = await import("../src/lib/board.ts");
  const maths = { t: "math", id: "m", c: "ink", x: 0, y: 0, size: 30, s: "\\frac{a}{b}" }, line = { t: "shape", k: "arrow", c: "ink", w: 2, a: "m", x1: 20, y1: 10, x2: 300, y2: 10 }, l = [maths, line];
  assert.equal(relink(l), l);
  assert.equal("a" in relink([line])[0], false, "and lets go of maths that is gone");
  mathSizes.set(mathKey(maths), [20, 40]);
  assert.ok(Math.abs(relink(l)[1].x1 - 20) < 8 && relink(l) !== l);
  mathSizes.clear();
});

test("Next in a board's search goes to the next match after the one shown is deleted, not to the one past it", async () => {
  const { findText, hitsNow, nextHit } = await import("../src/lib/boardSearch.ts");
  const n = (s) => ({ t: "note", x: 0, y: 0, w: 9, h: 9, s, bg: "#fff" }), pages = [[n("pear"), n("apple 1"), n("apple 2")], [n("apple 3")]];
  const was = findText(pages, "apple"), go = (after, at, d) => { const now = hitsNow(was, after, "apple"), k = nextHit(was, at, d, now); return k < 0 ? null : after[now[k].page][now[k].i].s; };
  assert.deepEqual([go(pages, 0, 1), go(pages, 2, 1), go(pages, 0, -1)], ["apple 2", "apple 1", "apple 3"]);
  const less = [[pages[0][0], pages[0][2]], pages[1]];
  assert.deepEqual([go(less, 0, 1), go(less, 0, -1)], ["apple 2", "apple 3"]);
  assert.equal(go([[n("pear")], []], 0, 1), null);
  const pdf = { page: 0, i: 0, rects: [[0, 0, 1, 1]] }, pic = [[{ t: "image", x: 0, y: 0, w: 9, h: 9, src: "x" }]];
  assert.equal(hitsNow([pdf], pic, "q").length, 1);
  assert.equal(hitsNow([pdf], [[n("a")]], "q").length, 0, "the picture is gone, and the words in it");
});
