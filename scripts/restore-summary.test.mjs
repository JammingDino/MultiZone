import test from "node:test";
import assert from "node:assert/strict";
import { restoreSummary } from "../src/lib/restoreSummary.ts";
import { filesAndFolders } from "../src/lib/filesAndFolders.ts";

test("a file changed over two turns is one file, not two", () => {
  const r = (path, outcome) => ({ files: [{ path, outcome }] });
  assert.equal(restoreSummary([r("a", "restored"), r("a", "restored")]), "1 restored");
  assert.equal(restoreSummary([r("a", "restored"), r("a", "deleted")]), "1 deleted");
  assert.equal(restoreSummary([r("a", "conflict"), r("a", "unchanged"), r("b", "restored")]), "1 conflict, 1 restored");
  assert.equal(restoreSummary([]), "Nothing to change.");
});

test("a folder is counted as one", () => {
  const of = (...paths) => filesAndFolders(paths.map((displayPath) => ({ displayPath })));
  assert.deepEqual([of("a"), of("a", "b/c"), of("b/"), of("a", "b/", "b/c/"), of()], ["1 file", "2 files", "1 folder", "1 file and 2 folders", "0 files"]);
});
