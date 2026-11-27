// The edit tool's result diff (0.22.1): Rust writes it as unified text, the tool card draws it.
import { test } from "node:test";
import assert from "node:assert/strict";
import { parseUnified } from "../src/lib/unifiedDiff.ts";

test("hunks keep the file's real line numbers", () => {
  const d = parseUnified("/p/b.txt", "@@ -1,4 +1,4 @@\n-alpha\n+ALPHA\n beta\n gamma\n-beta\n+BETA");
  assert.equal(d.displayPath, "b.txt");
  assert.equal(d.hunks.length, 1);
  assert.deepEqual([d.added, d.removed], [2, 2]);
  const lines = d.hunks[0].lines.map((l) => [l.kind, l.oldLine, l.newLine, l.text]);
  assert.deepEqual(lines, [
    ["remove", 1, null, "alpha"],
    ["add", null, 1, "ALPHA"],
    ["context", 2, 2, "beta"],
    ["context", 3, 3, "gamma"],
    ["remove", 4, null, "beta"],
    ["add", null, 4, "BETA"],
  ]);
});

test("a second hunk starts its own numbering; the cap note and blank context survive", () => {
  const d = parseUnified("x", "@@ -10,2 +10,3 @@\n a\n+b\n \n@@ -40,1 +41,1 @@\n-c\n+d\n… 7 more diff lines");
  assert.equal(d.hunks.length, 2);
  assert.deepEqual(d.hunks[0].lines.map((l) => l.newLine), [10, 11, 12]);
  assert.equal(d.hunks[0].lines[2].text, "");
  assert.deepEqual([d.hunks[1].lines[0].oldLine, d.hunks[1].lines[1].newLine], [40, 41]);
});

test("text with no hunk header is not a diff", () => {
  assert.equal(parseUnified("x", "no change"), null);
});
