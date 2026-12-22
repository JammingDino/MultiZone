// A recording kept in this browser is dropped only when the computer its notebook is on says the notebook is gone (T164).
import test from "node:test";
import assert from "node:assert/strict";
import { partPlan } from "../src/lib/recStore.ts";

test("only the computer a recording's notebook is on can say it was deleted", () => {
  assert.equal(partPlan("a", "a", ["a", "b"]), "ours");
  assert.equal(partPlan("own", "own", ["a"]), "ours");
  assert.equal(partPlan("a", "b", ["a", "b"]), "leave");
  assert.equal(partPlan("a", "own", ["a"]), "leave");
  assert.equal(partPlan("own", "a", ["a"]), "leave", "made by the phone on its own, now connected to a computer");
});

test("a recording from an older version, or whose computer was paired again, is offered where its notebook is and never dropped", () => {
  assert.equal(partPlan(undefined, "a", ["a"]), "if found");
  assert.equal(partPlan("a-before", "a", ["a"]), "if found");
});
