// Number boxes read "50,000" as 50000, and say nothing is saved for what they can't read (T480).
import test from "node:test";
import assert from "node:assert/strict";
import { wholeNumber } from "../src/lib/wholeNumber.ts";

test("thousands as written, and nothing guessed from the rest", () => {
  for (const [text, n] of [["50000", 50000], [" 50,000 ", 50000], ["1,000,000", 1000000], ["50 000", 50000], ["50\u202f000", 50000], ["0", 0]]) assert.equal(wholeNumber(text), n, text);
  for (const text of ["", "10abc", "50k", "5,0", "1.5", "50.000", "-3", "1e3", "50,00"]) assert.equal(wholeNumber(text), null, text);
});
