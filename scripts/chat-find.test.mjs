// Find in a chat: every occurrence in every turn, in order, and stepping round the ends.
import test from "node:test";
import assert from "node:assert/strict";
import { findHits, stepHit } from "../src/lib/chatFind.ts";

test("finds each occurrence, case aside, turn by turn", () => {
  assert.deepEqual(findHits(["The fox", "no", "fox FOX foxfox"], "Fox"), [
    { unit: 0, k: 0 }, { unit: 2, k: 0 }, { unit: 2, k: 1 }, { unit: 2, k: 2 }, { unit: 2, k: 3 },
  ]);
  assert.deepEqual(findHits(["aaaa"], "aa"), [{ unit: 0, k: 0 }, { unit: 0, k: 1 }], "occurrences do not overlap");
  assert.deepEqual(findHits(["x"], "  "), []);
});

test("Enter and Shift+Enter go round at the ends", () => {
  assert.equal(stepHit(4, 1, 5), 0);
  assert.equal(stepHit(0, -1, 5), 4);
  assert.equal(stepHit(0, 1, 0), 0);
});

test("words on both sides of a blank line are not a phrase: nothing on screen holds them as one", () => {
  assert.deepEqual(findHits(["the red\n\nfox", "the red \n fox", "red  fox"], "red fox"), [{ unit: 1, k: 0 }, { unit: 2, k: 0 }]);
});

test("a long run of spaces doesn't hold up a key press", () => {
  const start = performance.now();
  assert.deepEqual(findHits([`red${" ".repeat(50_000)}cat`], "red fox"), []);
  assert.ok(performance.now() - start < 300);
});
