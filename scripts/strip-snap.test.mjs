import test from "node:test";
import assert from "node:assert/strict";
import { ARROW, stripPlace } from "../src/lib/stripSnap.ts";

const row = (...widths) => widths.map((width, i) => ({ width, start: widths.slice(0, i).reduce((a, b) => a + b, 0) }));

test("a strip that fits does not move or grow", () => {
  assert.deepEqual(stripPlace(row(100, 100), 340, -140, 1), { scroll: 0, pad: 0 });
});

test("it rests where an item starts, the one in front whole, with room after the last", () => {
  const items = row(150, 170, 160); // 480 in 340: the far end, 140, would cut the first tab
  assert.deepEqual(stripPlace(items, 340, 140, 2), { scroll: 150, pad: 10 });
  assert.deepEqual(stripPlace(items, 340, 140, 0), { scroll: 0, pad: 10 });
});

test("whatever is in front, nothing is cut at the left and it is all in sight", () => {
  const items = row(110, 90, 80, 130, 100, 95, 120, 70), view = 342, max = 795 - view;
  items.forEach((a, i) => {
    const { scroll, pad } = stripPlace(items, view, max, i);
    assert.ok(items.some((x) => x.start === scroll), `${i} starts on an item`);
    assert.ok(scroll <= a.start && a.start + a.width <= scroll + view, `${i} is whole`);
    assert.ok(scroll <= max + pad, `${i} can be reached`);
  });
});

test("the one in front is never under the arrow that says there are more (T495)", () => {
  const items = row(139, 176, 161, 154); // the third would end exactly at the right edge from the second's start, and be hidden
  const { scroll } = stripPlace(items, 338, 630 - 338, 2);
  assert.ok(items[2].start + items[2].width <= scroll + 338 - ARROW, `at ${scroll}`);
});
