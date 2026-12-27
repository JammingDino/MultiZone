import test from "node:test";
import assert from "node:assert/strict";
import { restoreSummary } from "../src/lib/restoreSummary.ts";

test("a file changed over two turns is one file, not two", () => {
  const r = (path, outcome) => ({ files: [{ path, outcome }] });
  assert.equal(restoreSummary([r("a", "restored"), r("a", "restored")]), "1 restored");
  assert.equal(restoreSummary([r("a", "restored"), r("a", "deleted")]), "1 deleted");
  assert.equal(restoreSummary([r("a", "conflict"), r("a", "unchanged"), r("b", "restored")]), "1 conflict, 1 restored");
  assert.equal(restoreSummary([]), "Nothing to change.");
});
