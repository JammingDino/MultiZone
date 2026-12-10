// Phone on its own: every tool group the editor hides names a real ALL_TOOLS id, and the
// groups that a phone can run (web, memory, plan) are not in the hidden set.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const phone = readFileSync(new URL("../src/lib/remote/phone.ts", import.meta.url), "utf8");
const types = readFileSync(new URL("../src/lib/types.ts", import.meta.url), "utf8");
const hidden = [...phone.match(/COMPUTER_TOOL_IDS = new Set\(\[([^\]]*)\]/)[1].matchAll(/"(\w+)"/g)].map((m) => m[1]);
const ids = [...types.matchAll(/^\s*\{ id: "(\w+)",\s+label:/gm)].map((m) => m[1]);

test("hidden groups exist, except those the editor never lists", () => {
  for (const id of hidden) if (id !== "compete") assert.ok(ids.includes(id), id);
});
test("web, memory and plan stay", () => {
  for (const id of ["smart_search", "smart_fetch", "memory", "plan", "skills"]) assert.ok(!hidden.includes(id) && ids.includes(id), id);
});

test("the library's tool chips and the editor's presets use the phone filter", () => {
  const lib = readFileSync(new URL("../src/components/Zones/ZoneLibrary.tsx", import.meta.url), "utf8");
  const form = readFileSync(new URL("../src/components/Zones/ZoneForm.tsx", import.meta.url), "utf8");
  assert.ok(lib.match(/parseTools\(entry\.toolsEnabled\)\.filter\(toolOnThisDevice\)/g).length === 2);
  assert.match(form, /phoneStandalone\(\) && p\.id === "code"/);
});

test("a standalone phone's library leaves out entries built around the shell", () => {
  const lib = readFileSync(new URL("../src/components/Zones/ZoneLibrary.tsx", import.meta.url), "utf8");
  assert.match(lib, /phoneStandalone\(\)\s*\?\s*all\.filter\(\(e\)\s*=>\s*!parseTools\(e\.toolsEnabled\)\.includes\("shell_exec"\)\s*&&\s*e\.team\s*!==\s*CODE_TEAM\)/);
});
