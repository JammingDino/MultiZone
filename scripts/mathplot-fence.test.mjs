// A ```mathplot block with no ranges is drawn fitted to itself, as the tool's plot is (src/lib/mathplotSpec.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { parseSpec } from "../src/lib/mathplotSpec.ts";

test("ranges left out stay out, to be fitted", () => {
  const spec = parseSpec("functions:\n  - fn: x^2");
  assert.equal(spec.error, undefined);
  assert.equal(spec.xRange, undefined);
  assert.equal(spec.yRange, undefined);
  assert.equal(spec.functions[0].fn, "x^2");
});

test("no function is still refused", () => {
  assert.match(parseSpec("xRange: [0, 1]").error, /at least one function/);
});
