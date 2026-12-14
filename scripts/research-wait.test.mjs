// A research run with no search yet says what it waits on, not just "Researching".
import test from "node:test";
import assert from "node:assert/strict";
import { researchWait } from "../src/lib/researchLine.ts";

const run = { status: "running", searches: 0, fetches: 0, subQuestions: [], parts: undefined };

test("queue note, then first token, then planning; nothing once it searched", () => {
  assert.equal(researchWait(run, "Anthropic", true), "Waiting for Anthropic…");
  assert.equal(researchWait(run, undefined, true), "Waiting for the model…");
  assert.equal(researchWait(run, undefined, false), "Planning searches…");
  assert.equal(researchWait({ ...run, subQuestions: ["a"] }, undefined, false), null);
  assert.equal(researchWait({ ...run, searches: 1 }, undefined, false), null);
  assert.equal(researchWait({ ...run, status: "queued" }, undefined, false), null);
});
