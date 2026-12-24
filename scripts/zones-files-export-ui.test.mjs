// Zones, files, exports and the home page (T308). Source checks where the code is a component:
// the behaviour itself was checked in a browser, old code against new.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { seriesColor } from "../src/lib/chart.ts";
import { safeColour } from "../src/lib/color.ts";
import { closeFence, fileSlug, yamlValue } from "../src/lib/exportText.ts";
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

test("a colour put into a chart or an export is a colour and nothing else", () => {
  for (const c of ["#4f9cf9", "#abc", "tomato", "rgb(1, 2, 3)", "hsl(120 50% 40% / .5)".replace(" / .5", "")]) assert.equal(safeColour(c), c);
  for (const c of ['red" x="1', "red;top:0", "a<b", "url(//x)", "", null]) assert.equal(safeColour(c), null);
  const theme = { mode: "dark", accent: "#111111" };
  assert.equal(seriesColor(theme, 0, "tomato"), "tomato");
  assert.equal(seriesColor(theme, 0, 'red" x="1'), "#111111");
  assert.match(src("lib/export.ts"), /const accent = safeColour\(theme\.accent\)[\s\S]{0,300}accentColor: safeColour\(z\.accentColor\)/);
});

test("exported text: names in any script, tags with a comma, an answer stopped inside a code block", () => {
  assert.equal(fileSlug("  Release notes: v2! ", "chat"), "release-notes-v2");
  assert.equal(fileSlug("東京の天気", "chat"), "東京の天気");
  assert.equal(fileSlug("???", "chat"), "chat");
  assert.equal(yamlValue("Trip plan"), "Trip plan");
  for (const v of ["a, b", "two\nlines", "- x", "true", "2026", " x", "x "]) assert.equal(yamlValue(v), JSON.stringify(v));
  assert.equal(closeFence("a\n```js\nlet x"), "a\n```js\nlet x\n```");
  assert.equal(closeFence("````\n```\n"), "````\n```\n\n````");
  for (const whole of ["```js\nx\n```", "plain", "~~~\n```\n~~~", "```one line```"]) assert.equal(closeFence(whole), whole);
});

test("exported steps: 119.7 s is two minutes, and a terminal step names the terminal only", () => {
  const trace = src("lib/exportTrace.ts");
  assert.match(trace, /const total = Math\.round\(ms \/ 1000\);[^\n]*\n\s*const mins = Math\.floor\(total \/ 60\);\s*const secs = total % 60;/);
  assert.match(trace, /if \(!desc\.subject && !name\.startsWith\("terminal_"\)\) desc\.subject = genericSubject\(args\);/);
});

test("the context pane is one chat's own, and its token limit follows what is stored", () => {
  assert.match(src("components/Workspace/WorkspacePanel.tsx"), /<ContextPanel key=\{chatId\}/);
  assert.match(src("components/Workspace/CompactControls.tsx"), /key=\{own\}[^\n]*\n\s*type="number"/);
});

test("a chat that could not be started leaves no empty project or chat, and one on a deleted zone waits for another", () => {
  const home = src("components/Chat/HomeScreen.tsx");
  assert.equal(home.match(/made\.unshift\(\(\) => api\.deleteProject\(project\.id, false\)\);/g)?.length, 2);
  assert.match(home, /made\.unshift\(\(\) => api\.deleteChat\(chat\.id\)\);/);
  assert.match(home, /await setActiveChat\(chat\.id\);\s*made\.length = 0;/);
  assert.match(home, /!zoneGone && !multizoneSelectedButUnavailable\)/);
});
