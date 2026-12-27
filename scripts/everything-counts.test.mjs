import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

test("Everything re-reads its counts when decisions and to-dos change, not only on a timer (T426)", () => {
  const src = readFileSync(new URL("../src/components/Everything/EverythingView.tsx", import.meta.url), "utf8");
  assert.match(src, /onRemindersChanged\(\(\) => reread\.current\(\)\), api\.onNotebooksChanged\(\(\) => reread\.current\(\)\)/);
  assert.match(src, /brainDeleteFact\(f\.id\)\.then\(\(\) => \{[^}]*\}?[^;]*;\s*loadStatus\(\)/);
});
