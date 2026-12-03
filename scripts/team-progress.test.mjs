// The research card's one merged bar for a team run (src/lib/teamProgress.ts).

import test from "node:test";
import assert from "node:assert/strict";
import { teamProgress } from "../src/lib/teamProgress.ts";

const part = (status, searches, fetches, maxSearches = 3, maxFetches = 3) => ({ status, searches, fetches, maxSearches, maxFetches });

test("no parts is no progress", () => assert.equal(teamProgress([]), 0));

test("a done part counts whole, a live one by the budget it has spent", () => {
  assert.equal(teamProgress([part("done", 1, 2), part("running", 0, 0)]), 0.5);
  assert.equal(teamProgress([part("running", 3, 0), part("queued", 0, 0)]), 0.25);
  // Overspending never passes full.
  assert.equal(teamProgress([part("done", 0, 0), part("running", 9, 9)]), 1);
  assert.equal(teamProgress([part("running", 0, 0, 0, 0)]), 0);
});

test("a stopped run shows where its parts got to, not 100%", () => {
  // Stopped (interrupted, ended, cancelled) is not done: it counts by the budget it spent.
  assert.equal(teamProgress([part("stopped", 0, 0), part("stopped", 3, 0)]), 0.25);
  assert.equal(teamProgress([part("done", 3, 3), part("stopped", 0, 0)]), 0.5);
});
