// A large text attachment warns on its chip, with the estimate the API reports (round 12).
import test from "node:test";
import assert from "node:assert/strict";
import { largeTextWarning, estimateTokens, LARGE_TEXT_TOKENS } from "../src/lib/largeDrop.ts";

test("up to 100k estimated tokens says nothing; above it, the estimate and the size", () => {
  assert.equal(estimateTokens(10), 3);
  assert.equal(largeTextWarning(LARGE_TEXT_TOKENS * 4), null);
  assert.equal(largeTextWarning(LARGE_TEXT_TOKENS * 4 + 1), "~100k tokens (400k characters)");
  assert.equal(largeTextWarning(2_000_000), "~500k tokens (2.0M characters)");
});
