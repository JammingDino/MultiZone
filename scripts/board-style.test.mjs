// What the board's right-click menu does to a selection (`src/lib/boardStyle.ts`).
import test from "node:test";
import assert from "node:assert/strict";
import { alignItems, lockItems, lookOf, paintLook, recolour, scaleBy, sharedInk, sizeTo, thicken } from "../src/lib/boardStyle.ts";
import { bounds } from "../src/lib/board.ts";

const line = { t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5, 10, 0, 0.5] };
const box = (x, y, w, h, extra = {}) => ({ t: "note", x, y, w, h, s: "", bg: "#fde68a", ...extra });

test("recolour changes ink of the chosen items only; a note's paper only when asked", () => {
  const items = [line, box(0, 0, 10, 10), { ...line }];
  const out = recolour(items, [0, 1], "#e5484d");
  assert.equal(out[0].c, "#e5484d");
  assert.equal(out[1].bg, "#fde68a", "a note has paper, not ink");
  assert.equal(out[2], items[2], "the unchosen stays the same object");
  assert.equal(recolour(items, [1], "#2563eb", true)[1].bg, "#2563eb");
  assert.equal(sharedInk(items, [0, 2]), "ink");
  assert.equal(sharedInk(out, [0, 2]), undefined, "they differ");
});

test("thicker and a named size", () => {
  assert.equal(thicken([line], [0], 1.25)[0].w, 2.5);
  assert.equal(thicken([line], [0], 1e6)[0].w, 120, "never past the limit");
  assert.equal(sizeTo([line], [0], 2)[0].w, 4.2);
  assert.equal(sizeTo([{ ...line, e: true }], [0], 0)[0].w, 10, "a highlighter keeps its own widths");
  assert.equal(thicken([{ t: "text", x: 0, y: 0, s: "a", c: "ink", size: 20 }], [0], 2)[0].size, 40);
});

test("scale is about the selection's middle", () => {
  const a = box(0, 0, 10, 10), b = box(20, 0, 10, 10);
  const out = scaleBy([a, b], [0, 1], 2);
  const [x0, , x1] = [bounds(out[0])[0], 0, bounds(out[1])[2]];
  assert.equal(x1 - x0, 60);
  assert.equal((x0 + x1) / 2, 15, "the middle stays");
});

test("lock and unlock", () => {
  const l = lockItems([line], [0], true);
  assert.equal(l[0].lk, true);
  assert.equal("lk" in lockItems(l, [0], false)[0], false);
});

test("align lines up units; a group moves as one; space needs three", () => {
  const a = box(0, 0, 10, 10), b = box(30, 5, 20, 10), c = box(100, 20, 10, 10);
  const left = alignItems([a, b, c], [0, 1, 2], "left");
  assert.deepEqual(left.map((i) => i.x), [0, 0, 0]);
  const bottom = alignItems([a, b, c], [0, 1, 2], "bottom");
  assert.deepEqual(bottom.map((i) => i.y + i.h), [30, 30, 30]);
  const g1 = box(0, 0, 10, 10, { g: "g" }), g2 = box(20, 0, 10, 10, { g: "g" });
  assert.equal(alignItems([g1, g2, c], [0, 1, 2], "right").map((i) => i.x + i.w).join(), "90,110,110");
  const even = alignItems([a, b, c], [0, 1, 2], "hspace");
  const gaps = [even[1].x - (even[0].x + even[0].w), even[2].x - (even[1].x + even[1].w)];
  assert.ok(Math.abs(gaps[0] - gaps[1]) < 1e-9);
  assert.equal(alignItems([a, b], [0, 1], "hspace")[0], a, "two cannot be spaced");
  assert.equal(alignItems([a], [0], "left")[0], a);
});

import { findText } from "../src/lib/boardSearch.ts";
test("search finds words on every page, ignoring case, and skips ink", () => {
  const a = [{ t: "text", x: 0, y: 0, s: "Hello World", c: "ink", size: 20 }, { t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5] }];
  const b = [{ t: "note", x: 0, y: 0, w: 1, h: 1, s: "say hello", bg: "#fff" }, { t: "graph", c: "ink", x: 0, y: 0, w: 1, h: 1, fns: ["sin(x)"], x0: 0, x1: 1 }];
  assert.deepEqual(findText([a, b], "HELLO"), [{ page: 0, i: 0 }, { page: 1, i: 0 }]);
  assert.deepEqual(findText([a, b], "sin"), [{ page: 1, i: 1 }]);
  assert.deepEqual(findText([a, b], "  "), []);
});

test("a copied look goes only where it means something", () => {
  const look = lookOf({ t: "shape", k: "rect", c: "#e5484d", w: 5, x1: 0, y1: 0, x2: 1, y2: 1 });
  assert.deepEqual(look, { c: "#e5484d", w: 5 });
  const [a, n, t] = paintLook([line, box(0, 0, 5, 5), { t: "text", x: 0, y: 0, s: "a", c: "ink", size: 20 }], [0, 1, 2], look);
  assert.equal(a.c, "#e5484d"); assert.equal(a.w, 5);
  assert.equal(n.bg, "#fde68a", "a note has no ink");
  assert.equal(t.c, "#e5484d"); assert.equal(t.size, 20, "a font size is not a line width");
});

import { turnItems, repeatItems } from "../src/lib/boardStyle.ts";
import { equalGaps, snapMove } from "../src/lib/boardArrange.ts";
import { cloneItems } from "../src/lib/board.ts";
test("a quarter turn: points go clockwise about the middle; a note swaps its sides", () => {
  const a = { t: "shape", k: "line", c: "ink", w: 2, x1: 0, y1: 0, x2: 10, y2: 0 }, n = box(0, 20, 20, 10);
  const [l, m] = turnItems([a, n], [0, 1]);
  assert.deepEqual([l.x1, l.y1, l.x2, l.y2], [24, 5, 24, 15]);
  assert.equal(m.w, 10); assert.equal(m.h, 20);
  const four = turnItems(turnItems(turnItems(turnItems([a, n], [0, 1]), [0, 1]), [0, 1]), [0, 1]);
  assert.deepEqual([four[1].x, four[1].y, four[1].w], [0, 20, 20], "four turns come home");
});
test("repeat: steps, and a ring", () => {
  const a = box(0, 0, 10, 10);
  const r = repeatItems([a], [0], 3, { dx: 20, dy: 0 }, cloneItems);
  assert.deepEqual(r.map((i) => i.x), [0, 20, 40, 60]);
  assert.equal(repeatItems([a], [0], 0, { ringOf: 6 }, cloneItems).length, 6);
});
test("equal gaps: between two neighbours, and one more of the same", () => {
  const L = [0, 0, 10, 10], R = [50, 0, 60, 10];
  const g = equalGaps([22, 0, 32, 10], [L, R], "x", 5);
  assert.equal(Math.round(g.d), 3, "centred: gaps 12 and 18 become 15 and 15");
  assert.equal(equalGaps([40, 0, 50, 10], [L, R], "x", 2), null, "touching R, nothing equal");
  const s = equalGaps([38, 0, 48, 10], [[0, 0, 10, 10], [20, 0, 30, 10]], "x", 5);
  assert.equal(s.d, 2, "the same 10 gap as the two before it");
  assert.equal(snapMove([22, 0, 32, 10], [L, R], 0, 0, 5).gaps.length, 2);
});

import { pdfPages, pdfWithJpeg } from "../src/lib/pdfOnePage.ts";
test("a one-page PDF has a valid xref: every object starts where the table says", () => {
  const jpeg = new Uint8Array([0xff, 0xd8, 0xff, 0xd9]);
  const pdf = pdfWithJpeg(jpeg, 10, 20, 100, 200), text = Buffer.from(pdf).toString("latin1");
  assert.ok(text.startsWith("%PDF-1.4") && text.trimEnd().endsWith("%%EOF"));
  const table = [...text.matchAll(/(\d{10}) 00000 n /g)].map((m) => +m[1]);
  assert.equal(table.length, 5);
  table.forEach((o, i) => assert.ok(text.startsWith(`${i + 1} 0 obj`, o), `object ${i + 1} at ${o}`));
  assert.equal(+text.match(/startxref\n(\d+)/)[1], text.indexOf("xref\n0 6"));
});

import { cropImages, uncrop } from "../src/lib/boardStyle.ts";
test("crop trims a side and keeps the rest in place; uncrop puts it all back", () => {
  const im = { t: "image", x: 100, y: 50, w: 200, h: 100, src: "x" };
  const [a] = cropImages([im], [0], 0, 0.25), [b] = cropImages([a], [0], 2, 0.5);
  assert.deepEqual([a.x, a.w, a.cr[0]], [150, 150, 0.25]);
  assert.deepEqual([b.x, b.w], [150, 75]);
  assert.ok(Math.abs(b.cr[2] - (1 - 0.75 * 0.5)) < 1e-9);
  const [c] = uncrop([b], [0]);
  assert.deepEqual([c.x, c.y, c.w, c.h, "cr" in c], [100, 50, 200, 100, false]);
});

import { snapAt, snapPoint } from "../src/lib/boardArrange.ts";
test("a point snaps to a corner, an end or a middle within reach, and not beyond", () => {
  const r = { t: "shape", k: "rect", c: "ink", w: 2, x1: 0, y1: 0, x2: 100, y2: 50 }, l = { t: "shape", k: "line", c: "ink", w: 2, x1: 200, y1: 0, x2: 300, y2: 0 };
  assert.deepEqual(snapPoint([r, l], 103, 48, 8), [100, 50]);
  assert.deepEqual(snapPoint([r, l], 248, 3, 8), [250, 0], "the line's middle");
  assert.deepEqual(snapPoint([r, l], 150, 20, 8), [150, 20]);
  assert.deepEqual(snapPoint([{ t: "stroke", c: "ink", w: 2, p: [10, 10, 0.5] }], 10, 10, 8), [10, 10]);
});

test("a snap says what it caught: end, midpoint, centre, quadrant, or where two things cross", () => {
  const r = { t: "shape", k: "rect", c: "ink", w: 2, x1: 0, y1: 0, x2: 100, y2: 50 }, l = { t: "shape", k: "line", c: "ink", w: 2, x1: 30, y1: -40, x2: 30, y2: 200 };
  const e = { t: "shape", k: "ellipse", c: "ink", w: 2, x1: 200, y1: 0, x2: 300, y2: 100 };
  assert.equal(snapAt([r, l, e], 101, 49, 8).t, "end");
  assert.equal(snapAt([r, l, e], 30, 82, 8).t, "mid");
  assert.deepEqual(snapAt([r, l, e], 251, 49, 8), { x: 250, y: 50, t: "centre" });
  assert.equal(snapAt([r, l, e], 300, 52, 8).t, "quad");
  assert.equal(snapAt([r, l, e], 203, 3, 8), null, "nothing at an ellipse's box corner");
  assert.deepEqual(snapAt([r, l, e], 33, 52, 8), { x: 30, y: 50, t: "int" }, "the line crossing the box's bottom edge");
  assert.deepEqual(snapAt([r, l, e], 70, 3, 8), { x: 70, y: 0, t: "on" }, "anywhere along the box's top edge");
  assert.deepEqual(snapAt([r, l, e], 26, 130, 8), { x: 30, y: 130, t: "on" }, "anywhere along the line");
  const on = snapAt([r, l, e], 250 + 52 * Math.cos(0.5), 50 + 52 * Math.sin(0.5), 8);
  assert.equal(on.t, "on"); assert.ok(Math.abs(Math.hypot(on.x - 250, on.y - 50) - 50) < 1e-6, "on the ellipse");
  assert.equal(snapAt([r, l, e], 70, 7, 8), null, "too far from the edge for it (0.7 of the reach)");
});

test("a trimmed edge can be given back, but not past the whole picture", () => {
  const im = { t: "image", x: 100, y: 0, w: 100, h: 50, src: "x" };
  const [a] = cropImages([im], [0], 0, 0.5), [b] = cropImages([a], [0], 0, -1), [c] = cropImages([a], [0], 0, -3);
  assert.deepEqual([a.x, a.w, b.x, b.w], [150, 50, 100, 100]);
  assert.deepEqual([c.x, c.w], [100, 100]);
});

test("a PDF of three pages lists three, each object where the table says", () => {
  const j = new Uint8Array([0xff, 0xd8, 0xff, 0xd9]), pg = { jpeg: j, pxW: 2, pxH: 2, wPt: 50, hPt: 60 };
  const text = Buffer.from(pdfPages([pg, pg, pg])).toString("latin1");
  assert.match(text, /\/Count 3/);
  const table = [...text.matchAll(/(\d{10}) 00000 n /g)].map((m) => +m[1]);
  assert.equal(table.length, 11);
  table.forEach((o, i) => assert.ok(text.startsWith(`${i + 1} 0 obj`, o), `object ${i + 1}`));
});

import { arcPoints } from "../src/lib/boardArc.ts";
test("an arc runs from a to b through the bulge, to either side", () => {
  for (const sag of [30, -30, 80]) {
    const p = arcPoints([0, 0], [100, 0], sag, 20), mid = [p[30], p[31]];
    assert.deepEqual([p[0], p[1], p[60], p[61]].map((v) => v + 0), [0, 0, 100, 0]);
    assert.ok(Math.abs(mid[0] - 50) < 1 && Math.abs(mid[1] - -sag) < 0.1, `apex at ${mid} for ${sag}`);
  }
  assert.equal(arcPoints([0, 0], [100, 0], 0, 20).length, 6);
});

import { rectOnBoard } from "../src/lib/boardSearch.ts";
test("a PDF hit's box lands on the board where the page picture is, cropped or not", () => {
  const im = { x: 100, y: 200, w: 400, h: 800 };
  assert.deepEqual(rectOnBoard(im, { x: 0.25, y: 0.5, w: 0.5, h: 0.1 }), [200, 600, 200, 80]);
  const cropped = { x: 100, y: 200, w: 200, h: 800, cr: [0.5, 0, 1, 1] }; // the right half of the page
  assert.deepEqual(rectOnBoard(cropped, { x: 0.75, y: 0.5, w: 0.25, h: 0.1 }), [200, 600, 100, 80]);
});

test("cropping a mirrored picture cuts the side you see, and showing the whole picture puts the box back", async () => {
  const { cropImages, uncrop } = await import("../src/lib/boardStyle.ts");
  const img = { t: "image", x: 100, y: 50, w: 200, h: 100, src: "data:", fx: true };
  const [left] = cropImages([img], [0], 0, 0.1);
  assert.deepEqual(left.cr, [0, 0, 0.9, 1], "the visible left of a mirrored picture is the source's right");
  assert.ok(Math.abs(left.x - 120) < 1e-9 && Math.abs(left.w - 180) < 1e-9, "the box loses its left tenth");
  const [back] = uncrop([left], [0]);
  assert.ok(Math.abs(back.x - 100) < 1e-9 && Math.abs(back.w - 200) < 1e-9 && !back.cr, "uncrop restores the box");
  const [top] = cropImages([{ ...img, fx: undefined, fy: true }], [0], 1, 0.2);
  assert.deepEqual(top.cr, [0, 0, 1, 0.8]);
  assert.ok(Math.abs(top.y - 70) < 1e-9 && Math.abs(top.h - 80) < 1e-9);
  assert.ok(Math.abs(uncrop([top], [0])[0].y - 50) < 1e-9);
});

test("pen setups: never more than eight, the oldest goes, a repeat id replaces", async () => {
  const { savePen, MAX_PENS } = await import("../src/lib/boardPens.ts");
  let pens = [];
  for (let i = 0; i < 10; i++) pens = savePen(pens, { name: `P${i}`, tool: "pen", colour: "#000", size: 1, id: `id${i}` });
  assert.equal(pens.length, MAX_PENS);
  assert.equal(pens[0].name, "P2", "the two oldest went");
  assert.equal(savePen(pens, { ...pens[3], name: "renamed" })[3].name, "renamed");
  assert.equal(savePen(pens, { ...pens[3], name: "renamed" }).length, MAX_PENS);
});

import { restyle as restyle2 } from "../src/lib/boardStyle.ts";
test("hatching goes on closed shapes and head size on lines; the defaults take them off", () => {
  const box = { t: "shape", k: "rect", c: "ink", w: 2, x1: 0, y1: 0, x2: 10, y2: 10 }, arrow = { t: "shape", k: "arrow", c: "ink", w: 2, x1: 0, y1: 0, x2: 10, y2: 0 };
  const [b, a] = restyle2([box, arrow], [0, 1], { hatch: "cross", hz: 1.4 });
  assert.equal(b.hatch, "cross"); assert.equal(b.hz, undefined);
  assert.equal(a.hz, 1.4); assert.equal(a.hatch, undefined);
  const [b2, a2] = restyle2([b, a], [0, 1], { hatch: false, hz: 1 });
  assert.ok(!("hatch" in b2) && !("hz" in a2));
});
