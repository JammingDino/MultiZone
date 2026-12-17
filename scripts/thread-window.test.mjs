// A long thread draws only the turns on screen and a margin around them; the rest is padding of their height.
import test from "node:test";
import assert from "node:assert/strict";
import { firstTurns, nextRange, rangeIn, spacers, THREAD_PAGE } from "../src/lib/threadWindow.ts";

test("the first frame fills the window it opens in, and never more than a page", () => {
  const long = Array(100).fill(2000); // 560 px each
  assert.equal(firstTurns(2160, long), 5);
  assert.equal(firstTurns(1067, long), 3);
  assert.equal(firstTurns(300, [40, 40]), 2); // all there is
  assert.equal(firstTurns(2160, Array(100).fill(0)), 37); // 60 px each
  assert.equal(firstTurns(40000, long), THREAD_PAGE);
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

test("a small scroll keeps the drawn turns; a long one, a long stream or a jump replaces them", () => {
  const sizes = Array(2000).fill(100);
  const cur = nextRange(null, sizes, 50_000, 1000, 1000);
  assert.deepEqual(cur, { start: 490, end: 520 });
  assert.equal(nextRange(cur, sizes, 50_200, 1000, 1000), cur, "within a quarter of the margin: the same object, no render");
  assert.deepEqual(nextRange(cur, sizes, 50_300, 1000, 1000), { start: 493, end: 523 });
  assert.deepEqual(nextRange(cur, sizes, 51_000, 1000, 1000), { start: 500, end: 530 });
  const grown = { start: 100, end: 2000 }; // followed a stream for hours
  assert.deepEqual(nextRange(grown, sizes, 199_000, 1000, 1000), { start: 1980, end: 2000 });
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
