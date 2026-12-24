// Settings pages: what is typed or chosen is what gets saved, and a refusal is said.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
const page = (f) => read(`components/Settings/${f}`);

test("a number box saves what is typed only once it is in range", () => {
  const src = page("controls.tsx");
  assert.match(src, /if \(n >= min && n <= max\) onCommit\(n\)/);
  // Every number box on the page is that one: a bare one put "2" up to 4 before the 5 of "25" was typed.
  assert.doesNotMatch(page("tabs/ChatTab.tsx"), /type="number"/);
});

test("a time is typed into the box, not into the setting coming back", () => {
  assert.doesNotMatch(page("tabs/ChatTab.tsx"), /<input type="time"/);
});

test("a slider's thumb stays where it was put while that is saved", () => {
  assert.match(page("controls.tsx"), /value=\{held \?\? value\}/);
});

test("two quick changes to one group or list are both kept", () => {
  assert.match(page("tabs/ChatTab.tsx"), /onChange=\{\(_, apply\) => setAppSettings\(\(s\) => \(\{ approvals: apply\(s\.approvals\) \}\)\)\}/);
  assert.doesNotMatch(page("tabs/AppearanceTab.tsx"), /webPictureSites: appSettings\.webPictureSites/);
  assert.doesNotMatch(page("tabs/SkillsTab.tsx"), /setAppSettings\(\{ (disabledSkillPacks|skillPackDirs)/);
  assert.match(page("tabs/UsageTab.tsx"), /setAppSettings\(\(\{ modelPrices \}\) =>/);
  assert.doesNotMatch(page("SandboxPlaces.tsx"), /setAppSettings\(\{ sandboxReadAllow/);
  assert.doesNotMatch(page("tabs/BoardsTab.tsx"), /set\(\{ boardPens/);
  for (const f of ["components/Renderers/Markdown.tsx", "components/Board/BoardTab.tsx"]) assert.doesNotMatch(read(f), /setAppSettings\(\{ webPictureSites/, f);
});

test("custom CSS follows every change made elsewhere, and its last words are saved on leaving", () => {
  const src = page("tabs/AppearanceTab.tsx");
  assert.match(src, /pending\.current = draft !== stored;/);
  assert.match(src, /useEffect\(\(\) => \(\) => \{ if \(pending\.current\) save\.current\(\); \}, \[\]\)/);
});

test("a form left for a look at another item is there again when its item is opened", () => {
  assert.match(read("lib/useEditForm.ts"), /aside\.find\(its\)\) \|\| \{ draft, was \}/);
});

test("news of the index doesn't undo an embedding model being chosen", () => {
  assert.match(page("tabs/KnowledgeTab.tsx"), /setProviderId\(\(p\) => \(p === \(was\?\.providerId \?\? null\) \? view\.providerId : p\)\)/);
});

test("a pack that can't be read doesn't leave the one before it up to install", () => {
  assert.match(page("PacksSection.tsx"), /setPending\(null\);[^\n]*\n\s*try \{\n\s*setPending\(\{ pack/);
});

test("a service is asked again once its form's last words are saved", () => {
  assert.match(page("tabs/ConnectionsTab.tsx"), /if \(key && !editing\) void test\(\); \}, \[test, key, editing\]/);
});

test("usage that couldn't be read isn't shown as none", () => {
  assert.doesNotMatch(page("tabs/UsageTab.tsx"), /catch\(\(\) => set(Trends|History)\(/);
});

test("a delete, a switch or an unpin that failed says so", () => {
  assert.match(page("tabs/ProvidersTab.tsx"), /reportError\("Couldn't delete the provider"\)/);
  assert.match(page("tabs/ProvidersTab.tsx"), /reportError\("Couldn't unpin every zone"\)/);
  assert.match(page("tabs/SkillsTab.tsx"), /toggle\(s\)\.catch\(reportError/);
});
