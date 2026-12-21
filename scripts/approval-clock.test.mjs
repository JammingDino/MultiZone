// The chat card's wait line (Q23): the bar's words, and no claim until the time is known.
import test from "node:test";
import assert from "node:assert/strict";
import { waitText, formatRemaining } from "../src/lib/approvalClock.ts";

test("unknown says nothing; no limit says it waits; a limit counts down in the bar's words", () => {
  assert.equal(waitText(undefined, 0), "");
  assert.equal(waitText(null, 0), "It waits until you answer.");
  assert.equal(waitText(178_000, 0), "2m 58s left");
  assert.equal(waitText(178_000, 178_000), "expiring");
  assert.equal(waitText(30_000, 0), formatRemaining(30));
});
