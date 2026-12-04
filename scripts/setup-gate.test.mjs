// First-run setup stays open through the model step (4 Dec, bug found in browser mode).
import test from "node:test";
import assert from "node:assert/strict";
import { setupOpen } from "../src/lib/setupGate.ts";

const saved = [{ defaultModel: null }];
const done = [{ defaultModel: "m" }];

test("setup opens with no provider, and Connect's provider does not close it", () => {
  assert.equal(setupOpen(false, true, [], false), true);
  assert.equal(setupOpen(true, true, saved, false), true, "mid-setup, before the model step");
  assert.equal(setupOpen(true, true, done, false), false, "Start chatting closes it");
  assert.equal(setupOpen(true, true, [], true), false, "skip closes it");
  // After a reload the latch is gone; onboardingStarted, saved at Connect, stands in for it.
  assert.equal(setupOpen(true, true, saved, false), true, "reloaded mid-setup");
});

test("an install that already has providers never sees it", () => {
  assert.equal(setupOpen(false, true, saved, false), false);
  assert.equal(setupOpen(false, true, done, false), false);
  assert.equal(setupOpen(false, false, [], false), false, "not before settings load");
});
