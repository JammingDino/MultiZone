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

test("a pen without pressure draws as the original's 0.35, a finger as its 0.6, both against its mouse", async () => {
  const { inkPressure } = await import("../src/lib/boardFeel.ts");
  const { widthAt } = await import("../src/lib/board.ts");
  const ease = (p) => p * p * (3 - 2 * p), orig = (p) => 0.4 + 0.6 * ease(p); // the original's radius factor (thinning 0.6)
  const same = (q, p) => Math.abs(widthAt(1, q) / widthAt(1, 0.5) - orig(p) / orig(0.55)) < 0.01;
  const curve = (p) => p;
  assert.ok(same(inkPressure("pen", 0, curve), 0.35), "a pen reporting none");
  assert.ok(same(inkPressure("touch", 0.5, curve), 0.6), "a finger with the browser's stand-in 0.5");
  assert.ok(same(inkPressure("touch", 0, curve), 0.6), "a finger with none");
  assert.equal(inkPressure("touch", 0.8, curve), 0.8, "a finger's own pressure is kept");
  assert.equal(inkPressure("pen", 0.5, (p) => p * p), 0.25, "a pen's own, through the hand's curve");
  assert.equal(inkPressure("mouse", 0, curve), 0.5);
});

test("a text box with a width wraps to it, and keeps it in proportion when resized", async () => {
  const { bounds, wrapText, scaleItem, cleanItems } = await import("../src/lib/board.ts");
  assert.deepEqual(wrapText("one two three", 8, (t) => t.length), ["one two", "three"]);
  const t = { t: "text", x: 0, y: 0, s: "one two three four", c: "ink", size: 10, w: 50 };
  const b = bounds(t);
  assert.equal(b[2], 50, "as wide as set");
  assert.ok(b[3] > 10 * 1.25, "more than one line tall");
  assert.equal(scaleItem(t, 2, 1, 0, 0).w, 100);
  assert.equal(cleanItems([{ ...t, w: -5 }]).length, 0, "a bad width is refused");
});

test("the laser trail is in board units: the same on the page at any zoom, 12 px thinning to 2 on screen at 100%", async () => {
  const { laserWidth } = await import("../src/lib/boardFeel.ts");
  assert.equal(laserWidth(1, 1), 12);
  assert.equal(laserWidth(0, 1), 2);
  assert.equal(laserWidth(1, 2) * 2, laserWidth(1, 1), "zoomed in 2x, half the board units");
  assert.equal(laserWidth(0.5, 4) * 4, laserWidth(0.5, 1));
});

test("the pen's eraser end is known by its button, pressed or hovering; a mouse's forward button is not it", async () => {
  const { isEraserEnd } = await import("../src/lib/boardFeel.ts");
  assert.equal(isEraserEnd({ pointerType: "pen", button: 5, buttons: 32 }), true);
  assert.equal(isEraserEnd({ pointerType: "pen", button: -1, buttons: 32 }), true);
  assert.equal(isEraserEnd({ pointerType: "pen", button: 0, buttons: 1 }), false);
  assert.equal(isEraserEnd({ pointerType: "mouse", button: 4, buttons: 32 }), false);
});

test("Pressure as an amount: the middle press always draws the pen's width, 0 one width, 0.6 what came in, and the original's thinning between", async () => {
  const { withAmount, widthAt } = await import("../src/lib/board.ts"), { pressureAmount, pressurePatch } = await import("../src/lib/boardFeel.ts");
  const near = (a, b, m) => assert.ok(Math.abs(a - b) < 1e-3, `${m}: ${a} and ${b}`);
  for (const t of [0, 0.2, 0.6, 0.8, 0.95]) for (const p of [0, 0.1, 0.3, 0.5, 0.75, 1]) {
    const ease = p * p * (3 - 2 * p), theirs = (q) => 1 - t + t * q; // freehand.js radius(), over its width at the middle press
    near(widthAt(4, withAmount(p, t)), (4 * theirs(ease)) / theirs(0.5), `amount ${t}, press ${p}`);
  }
  assert.equal(withAmount(0.37, 0.6), 0.37, "today's setting keeps a press as it came");
  near(widthAt(2, 5), widthAt(2, 1.6), "a wild pressure is held");
  assert.equal(pressureAmount({ boardPressure: false, boardPressureAmount: 0.6 }), 0, "off today is none");
  assert.equal(pressureAmount({ boardPressure: true }), 0.6, "on today is 60%");
  assert.deepEqual(pressurePatch(0), { boardPressure: false });
});

test("a highlighter's opacity can be set, and at its own 40% is left out", async () => {
  const { restyle } = await import("../src/lib/boardStyle.ts"), hl = [{ t: "stroke", c: "#ff0", w: 22, e: true, p: [0, 0, 0.5] }];
  assert.equal(restyle(hl, [0], { o: 1 })[0].o, 1);
  assert.ok(!("o" in restyle(restyle(hl, [0], { o: 0.8 }), [0], { o: 0.4 })[0]));
});

test("a note seen from far out: its words as big as is readable, all of them or as many as fit, and none cut in two", async () => {
  const { noteWords } = await import("../src/lib/board.ts"), m = (t) => t.length * 8, note = "Ask about the second chapter";
  assert.deepEqual(noteWords(note, 204, 132, 12, 16, m), { size: 16, lines: ["Ask about the second", "chapter"] }, "near enough: as it was written");
  const far = noteWords(note, 204, 132, 32, 16, m);
  assert.ok(far.size > 28 && far.lines.join(" ") === note && far.lines.length * far.size * 1.25 <= 132, JSON.stringify(far));
  const long = noteWords(`${note} `.repeat(8).trim(), 204, 132, 32, 16, m);
  assert.deepEqual([long.size, long.lines.length, long.lines.at(-1).endsWith("…")], [24, 4, true], "too much to fit: as much as can be read");
  assert.equal(noteWords("Incomprehensibilities", 170, 132, 32, 16, m).size, 16, "a word is not broken to be bigger");
  assert.equal(noteWords(note, 204, 132, 200, 16, m).lines.join(" "), note, "no room for two lines of it: all of it, as big as fits");
});
