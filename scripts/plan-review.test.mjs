// Plan review (4 Dec evening review, BU): one approve label everywhere.

import test from "node:test";
import assert from "node:assert/strict";
import { approveLabel } from "../src/lib/planReview.ts";

test("one approve label: Approve, or Approve my version once the user has edited the plan", () => {
  assert.equal(approveLabel(false), "Approve");
  assert.equal(approveLabel(true), "Approve my version");
});
