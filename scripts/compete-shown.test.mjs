import test from "node:test";
import assert from "node:assert/strict";
import { competeShown } from "../src/lib/competeShown.ts";

test("after a reload a stopped run with candidates is still there, unless it was shut or never ran", () => {
  const run = (status, n) => ({ status, candidates: Array(n).fill({}) });
  assert.equal(competeShown(run("stopped", 2), false, false), true);
  assert.equal(competeShown(run("failed", 1), false, false), true);
  assert.equal(competeShown(run("stopped", 2), false, true), false, "shut by the user");
  assert.equal(competeShown(run("stopped", 0), false, false), false, "cancelled before it started");
  assert.equal(competeShown(run("applied", 2), false, true), true, "an applied run is as it was");
});
