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

test("a key typed in a panel's field is the field's before any of the board's shortcuts is tried", () => {
  const src = readFileSync(new URL("../src/components/Board/BoardTab.tsx", import.meta.url), "utf8");
  const onKey = src.slice(src.indexOf("const onKey = "));
  const guard = onKey.indexOf('if (e.key !== "Escape" && inField(e)) return;');
  assert.ok(guard > 0 && guard < onKey.indexOf("presenting.current") && guard < onKey.indexOf("deleteSelection()"));
});
