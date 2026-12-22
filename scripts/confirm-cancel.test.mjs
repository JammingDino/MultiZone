// A question about cancelling something can't offer "Cancel" twice, one of them meaning no (T206).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

test("Cancel this goal? is answered with Keep going or Cancel", () => {
  assert.match(readFileSync(new URL("../src/components/common/ConfirmDelete.tsx", import.meta.url), "utf8"), /action === "Cancel" \? "Keep going" : "Cancel"/);
});
