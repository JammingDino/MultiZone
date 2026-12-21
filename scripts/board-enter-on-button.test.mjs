// Enter on a focused toolbar button (Add, Undo…) must press it, not start editing the selected thing (found in sweep 62).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

test("the board's Enter-to-edit key leaves a focused button alone", () => {
  const src = readFileSync(new URL("../src/components/Board/BoardTab.tsx", import.meta.url), "utf8");
  const line = src.split("\n").find((l) => l.includes('e.key === "F2" ||'));
  assert.ok(line, "the F2/Enter handler is still there");
  assert.match(line, /closest\("button"\)/);
});
