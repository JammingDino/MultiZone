// What was typed and not sent outlives the box, a reload and a restart (T158).
import { readFileSync } from "node:fs";
import test from "node:test";
import assert from "node:assert/strict";
const disk = new Map();
globalThis.localStorage = {
  getItem: (k) => disk.get(k) ?? null, setItem: (k, v) => void disk.set(k, v), removeItem: (k) => void disk.delete(k),
  key: (i) => [...disk.keys()][i] ?? null, get length() { return disk.size; },
};
const { draftOf, keepDraft, pruneDrafts } = await import("../src/lib/drafts.ts");
const later = () => new Promise((r) => setTimeout(r, 450));

test("a draft is on disk a moment after the last key, and gone the moment it is sent", async () => {
  keepDraft("a", "half a");
  keepDraft("a", "half a thought");
  await later();
  assert.equal(JSON.parse(disk.get("ui.draft.a")), "half a thought");
  assert.equal(draftOf("a"), "half a thought");
  keepDraft("a", "half a thought, more");
  keepDraft("a", "");
  assert.equal(disk.has("ui.draft.a"), false);
  await later();
  assert.equal(disk.has("ui.draft.a"), false, "a save still waiting does not bring back what was sent");
});

test("a deleted or locked chat keeps no draft; the new-chat screen's stays", async () => {
  for (const id of ["gone", "here", "home"]) keepDraft(id, "words");
  await later();
  keepDraft("gone2", "words"); // still waiting
  pruneDrafts((id) => id === "here");
  await later();
  assert.deepEqual([...disk.keys()].sort(), ["ui.draft.here", "ui.draft.home"]);
});

test("an editor in Settings with a Save button keeps what was typed when Settings closes", () => {
  const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  assert.equal(src("Settings/SettingsModal.tsx").match(/\{KEPT\(<SettingsBody/g)?.length, 2); // the dialog and the tab
  for (const [f, draft] of [["AutomationsTab", "TriggerInput"], ["SchedulesTab", "ScheduleInput"], ["SavedRunsTab", "RunInput"], ["SkillsTab", "SkillSeed"]])
    assert.match(src(`Settings/tabs/${f}.tsx`), new RegExp(`useKept<${draft} \\| null>`), f);
  assert.match(src("Settings/tabs/MemoryTab.tsx"), /useKept\("memory\.text"/);
  assert.match(src("Zones/ZoneForm.tsx"), /useKept<.*>\("zone\.new"/);
});
