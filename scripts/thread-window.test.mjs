// A long thread draws only the turns on screen and a margin around them; the rest is padding of their height.
import test from "node:test";
import assert from "node:assert/strict";
import { firstTurns, KEEP_DRAWN, nextRange, rangeIn, spacers, textHeight, THREAD_PAGE } from "../src/lib/threadWindow.ts";

test("the first frame fills the window it opens in, and never more than a page", () => {
  const long = () => 560;
  assert.equal(firstTurns(2160, 100, long), 5);
  assert.equal(firstTurns(1067, 100, long), 3);
  assert.equal(firstTurns(300, 2, () => 70), 2); // all there is
  assert.equal(firstTurns(2160, 100, () => 60), 37);
  assert.equal(firstTurns(40000, 100, long), THREAD_PAGE);
});

test("short lines of code, table rows and formulas count as the lines they draw", () => {
  const prose = "a".repeat(600);
  assert.equal(textHeight(prose), 60 + 6 * 22);
  assert.ok(textHeight(Array(50).fill("x = 1").join("\n")) > 1000); // 300 characters, a screen of code
  assert.ok(textHeight(Array(20).fill("| a | b |").join("\n")) > 700);
  assert.ok(textHeight("Given\n\n$$x^2$$\n\nthen") > 180);
});

test("only the turns in view and the margin are drawn", () => {
  const sizes = Array(2000).fill(100);
  assert.deepEqual(rangeIn(sizes, 0, 1000, 0), { start: 0, end: 10 });
  assert.deepEqual(rangeIn(sizes, 50_000, 1000, 1000), { start: 490, end: 520 });
  assert.deepEqual(rangeIn(sizes, 199_000, 1000, 1000), { start: 1980, end: 2000 }); // the bottom
  assert.deepEqual(rangeIn(sizes, 250_000, 1000, 0), { start: 1999, end: 2000 }); // past it: the last turn, never nothing
  assert.deepEqual(rangeIn([], 0, 1000, 0), { start: 0, end: 0 });
  assert.deepEqual(rangeIn([5000], 0, 1000, 0), { start: 0, end: 1 }); // one turn taller than the view
});

test("a small scroll keeps the drawn turns; a longer one keeps those just passed, up to KEEP_DRAWN", () => {
  const sizes = Array(2000).fill(100);
  const cur = nextRange(null, sizes, 50_000, 1000, 1000);
  assert.deepEqual(cur, { start: 490, end: 520 });
  assert.equal(nextRange(cur, sizes, 50_200, 1000, 1000), cur, "within a quarter of the margin: the same object, no render");
  assert.deepEqual(nextRange(cur, sizes, 51_000, 1000, 1000), { start: 490, end: 530 }, "on down: the turns above stay");
  assert.deepEqual(nextRange({ start: 490, end: 530 }, sizes, 52_000, 1000, 1000), { start: 500, end: 540 }, "past 40: the top goes");
  assert.deepEqual(nextRange({ start: 490, end: 530 }, sizes, 48_000, 1000, 1000), { start: 470, end: 510 }, "back up: the bottom goes");
  assert.deepEqual(nextRange(cur, sizes, 150_000, 1000, 1000), { start: 1490, end: 1520 }, "a jump starts afresh");
  const grown = { start: 100, end: 2000 }; // followed a stream for hours
  assert.deepEqual(nextRange(grown, sizes, 199_000, 1000, 1000), { start: 1960, end: 2000 });
});

test("never more than KEEP_DRAWN, unless the view itself needs more", () => {
  const tiny = Array(2000).fill(10); // 100 in a 1,000 px view
  const r = nextRange({ start: 0, end: 300 }, tiny, 10_000, 1000, 1000);
  assert.ok(r.end - r.start >= 300 && r.end - r.start <= 330, JSON.stringify(r));
  assert.equal(KEEP_DRAWN, 40);
});

test("a focused turn near the view stays drawn; one far away is let go", () => {
  const sizes = Array(2000).fill(100);
  assert.deepEqual(nextRange(null, sizes, 50_000, 1000, 1000, 470), { start: 470, end: 520 });
  assert.deepEqual(nextRange(null, sizes, 50_000, 1000, 1000, 100), { start: 490, end: 520 });
});

test("the padding is the height of the turns not drawn", () => {
  assert.deepEqual(spacers([10, 20, 30, 40], { start: 1, end: 3 }), { above: 10, below: 40 });
  assert.deepEqual(spacers([10, 20], { start: 0, end: 2 }), { above: 0, below: 0 });
});
