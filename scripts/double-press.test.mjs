// A double click on what starts a run is one run: each one really runs and spends (T206).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const at = (p) => readFileSync(new URL(`../src/components/${p}`, import.meta.url), "utf8");
test("the buttons that start an automation's run take the first press only", () => {
  assert.match(at("Board/flow/bar.tsx"), /fe-runbtn`\} onClick=\{\(e\) => \{ if \(e\.detail < 2\) run\(\)/);
  const settings = at("Settings/tabs/AutomationsTab.tsx");
  for (const call of ["fireTrigger", "retryTriggerRun"]) assert.match(settings, new RegExp(`\\(e\\) => e\\.detail < 2 && api\\.${call}\\(`), call);
});
