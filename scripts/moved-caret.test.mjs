import test from "node:test";
import assert from "node:assert/strict";
import { movedCaret } from "../src/lib/movedCaret.ts";

test("the cursor stays by its words when the file is written around it", () => {
  assert.equal(movedCaret("one two", "one two three", 3), 3, "written after it");
  assert.equal(movedCaret("one two", "zero one two", 4), 9, "written before it");
  assert.equal(movedCaret("one two", "", 5), 0);
});
