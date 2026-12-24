// Zones, files, exports and the home page (T308). Source checks where the code is a component:
// the behaviour itself was checked in a browser, old code against new.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { indentGuides } from "../src/lib/indentGuides.ts";
import { parse } from "../src/lib/zoneGuestSandbox.ts";

const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
const form = src("components/Zones/ZoneForm.tsx");
const library = src("components/Zones/ZoneLibrary.tsx");

test("tool settings typed as text reach the zone only once they read as settings", () => {
  for (const half of ['{"read_only": tr', "null", "5", "[1]", "{"]) assert.equal(parse(half), null, half);
  assert.deepEqual(parse('{"read_only": true}'), { read_only: true });
  assert.match(form, /setRawText\(e\.target\.value\); if \(parseToolConfig\(e\.target\.value\)\) takeToolConfig\(e\.target\.value\);/);
  assert.match(form, /rawOpen && rawBad && \(\s*<p role="status"/);
});

test("an editor whose name was cleared gets it back, or nothing else typed there would be saved", () => {
  assert.match(form, /if \(zone && !name\.trim\(\)\) setName\(zone\.name\)/);
  const projects = src("components/Projects/ProjectsPanel.tsx");
  assert.match(projects, /if \(project && !name\.trim\(\)\) setName\(project\.name\)/);
  assert.match(projects, /if \(tag && !name\.trim\(\)\) setName\(tag\.name\)/);
  assert.match(src("components/Settings/tabs/SkillsTab.tsx"), /if \(skill && !name\.trim\(\)\) setName\(skill\.name\)/);
});

test("a new zone being filled in is not reset when the providers are read again, and a slow model list is dropped", () => {
  assert.match(form, /\}, \[zone\?\.id, zone\?\.updatedAt\]\);/);
  assert.match(form, /\.then\(\(list\) => \{ if \(live\) \{ setModels\(list\)/);
});

test("written instructions are not replaced without asking, by a template or by the library", () => {
  assert.match(form, /await askTemplate\([\s\S]{0,200}\)\)\) return;\s*setSystemPrompt\(tpl\.prompt\)/);
  assert.match(library, /await ask\(\{ name: z\.name, action: "Update"[\s\S]{0,200}\)\)\) return;/);
  assert.match(library, /toolsEnabled: JSON\.stringify\(\[\.\.\.parseTools\(e\.toolsEnabled\), \.\.\.mcpTools\(z\)\]\)/);
});

const viewer = src("components/Workspace/FileViewer.tsx");

test("indent guides: a blank run takes the shallower side, and a long one is quick", () => {
  assert.equal(indentGuides("a\n    b\n\n\n  c\n\n"), "\n│ │ \n│ \n│ \n│ \n\n");
  const from = performance.now();
  indentGuides("a" + "\n".repeat(200_000) + "b");
  assert.ok(performance.now() - from < 1000);
});

test("the file editor: Tab keeps undo and works on Windows line ends, and reading again reloads a preview", () => {
  assert.match(viewer, /execCommand\("insertText", false, " "\.repeat\(INDENT\)\)/);
  assert.match(viewer, /\.then\(asTyped\)/);
  assert.match(viewer, /setVersion\(\(v\) => v \+ 1\);\s*load\(\);/);
});

test("a PDF page far from the view gives its memory back", () => {
  assert.match(viewer, /if \(!near\) \{ canvas\.width = canvas\.height = 0; return; \}/);
});
