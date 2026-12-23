// A double click on what starts a run is one run: each one really runs and spends (T206).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const at = (p) => readFileSync(new URL(`../src/components/${p}`, import.meta.url), "utf8");
test("the buttons that start an automation's run take the first press only", () => {
  assert.match(at("Board/flow/bar.tsx"), /fe-runbtn`\} onClick=\{\(e\) => \{ if \(e\.detail < 2\) run\(\)/);
  const settings = at("Settings/tabs/AutomationsTab.tsx");
  for (const call of ["fireTrigger", "retryTriggerRun"]) assert.match(settings, new RegExp(`\\(e\\) => e\\.detail < 2 && api\\.${call}\\(`), call);
  assert.match(at("Automations/WaitingRun.tsx"), /if \(e\.detail < 2\) void api\.answerTriggerApproval\(/);
  assert.match(at("Settings/tabs/MemoryTab.tsx"), /=> one\(add\)/); // by keyboard too (T282)
});

test("a double click on New board or New notebook makes one", async () => {
  const src = at("Sidebar/BoardList.tsx"), from = src.indexOf("export function onePress"), ts = await import("typescript");
  const js = ts.default.transpile(src.slice(from, src.indexOf("\n}\n", from) + 2), { target: "ES2022", module: "ESNext" });
  const { onePress } = await import("data:text/javascript," + encodeURIComponent(js));
  let made = 0;
  const make = onePress(async () => `b${++made}`);
  assert.deepEqual(await Promise.all([make(), make()]), ["b1", "b1"]);
  await new Promise((ok) => setTimeout(ok, 520));
  assert.equal(await make(), "b2", "another press later is another board");
  for (const f of ["newBoard", "newNotebook"]) assert.match(src, new RegExp(`export const ${f} = onePress\\(`));
});
