// The research card's budget line (src/lib/researchLine.ts).

import test from "node:test";
import assert from "node:assert/strict";
import { budgetLine } from "../src/lib/researchLine.ts";

const run = (stopReason, status = "done") => ({ status, searches: 4, fetches: 8, maxSearches: 20, maxFetches: 15, stopReason });

test("a run that answered again without spending reads as answered, not stopped (5 Dec call)", () => {
  assert.equal(budgetLine(run("stuck")), "answered without using the rest of its budget (searches 4/20 · pages 8/15)");
  assert.equal(budgetLine(run("dry")), "stopped at searches 4/20 · pages 8/15: searches stopped finding new pages");
  assert.equal(budgetLine(run("answered")), "used 4 searches · 8 pages");
  assert.equal(budgetLine(run(null, "running")), "searches 4/20 · pages 8/15");
});
