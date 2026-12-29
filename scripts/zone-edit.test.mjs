// What the outside review found in the zone editor and beside it (T477): the rules in src/lib/zoneEdit.ts, and their use.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { modelOnProvider, readOnlyAccess } from "../src/lib/zoneEdit.ts";

const read = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
const form = read("components/Zones/ZoneForm.tsx");

test("a model's name stays with the provider it was picked for", () => {
  const held = {};
  assert.deepEqual(modelOnProvider(held, "openai", "ollama", "gpt-x"), { model: "", carry: "gpt-x" }, "kept only if the new one lists it");
  assert.deepEqual(modelOnProvider(held, "ollama", null, "llama"), { model: "", carry: "" }, "follow the chat keeps none");
  assert.deepEqual(modelOnProvider(held, null, "openai", ""), { model: "gpt-x", carry: "" }, "and going back undoes it");
  assert.match(form, /onChange=\{\(e\) => pickProvider\(e\.target\.value \|\| null\)\}/);
  assert.match(form, /if \(list\.includes\(kept\)\) setModel\(\(m\) => m \|\| kept\)/);
});

test("read-only: what a tool gives the model, and a changing one turned on by hand ends it", () => {
  const fns = [{ toolId: "file_system", readOk: true }, { toolId: "file_system", readOk: false }, { toolId: "shell_exec", readOk: false }, { toolId: "date_time", readOk: true }];
  const preset = (id) => ["file_system", "date_time"].includes(id);
  const of = (id, f = fns) => readOnlyAccess(id, f, preset);
  assert.deepEqual(["date_time", "file_system", "shell_exec", "mcp__a__b"].map((id) => of(id)), ["all", "some", "none", "all"]);
  assert.deepEqual(["file_system", "shell_exec"].map((id) => of(id, [{ toolId: id }])), ["all", "none"], "an older computer says nothing");
  // By hand: one tool, a group, all of them, a template's.
  assert.match(form, /if \(!tools\.includes\(id\)\) turnedOn\(\[id\]\)/);
  assert.match(form, /if \(enabled\) turnedOn\(ids\.filter/);
  assert.match(form, /onToggle=\{\(\) => setGroupEnabled\(allToolIds, !everyToolEnabled\)\}/);
  assert.match(form, /turnedOn\(tpl\.suggestedTools\.filter/);
  assert.match(form, /given\.length \? `\$\{given\.length\} on: /, "the summary lists what is given");
  assert.match(form, /Read-only is off: you turned on a tool that changes things\./);
});

test("automations that wait come first in a project, like its chats and goals", () => {
  assert.match(read("components/Projects/ProjectOverview.tsx"), /const autoRows = needFirst\(/);
});

test("the zone's cost asks the app's one check for a local address", async () => {
  const { isLocalAddress } = await import("../src/lib/unreachable.ts");
  for (const url of ["http://localhost:1/v1", "http://100.101.1.2:8080", "http://mac.local:1234", "http://box:11434", "http://nas.lan", "http://[fd00::1]:80", "http://169.254.1.1", "https://pc.tail1.ts.net"]) assert.ok(isLocalAddress(url), url);
  for (const url of ["https://api.openai.com/v1", "http://100.200.1.1", "codex-cli://", "", undefined]) assert.ok(!isLocalAddress(url), String(url));
  assert.match(form, /local=\{isLocalAddress\(run\.provider\?\.baseUrl\)\}/);
  assert.doesNotMatch(form, /isLocalUrl/);
});

test("a command that waits for approval is not said to connect on saving", () => {
  assert.match(read("components/Settings/tabs/McpTab.tsx"), /transport !== "stdio" \? "Once saved and on, it connects and lists its tools\."/);
});
