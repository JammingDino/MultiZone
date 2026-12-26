// What was typed and not sent outlives the box, a reload and a restart (T158).
import { readFileSync } from "node:fs";
import test, { mock } from "node:test";
import assert from "node:assert/strict";
const disk = new Map();
globalThis.localStorage = {
  getItem: (k) => disk.get(k) ?? null, setItem: (k, v) => void disk.set(k, v), removeItem: (k) => void disk.delete(k),
  key: (i) => [...disk.keys()][i] ?? null, get length() { return disk.size; },
};
let heard, hide = () => {};
globalThis.addEventListener = (type, f) => { if (type === "pagehide") hide = f; else heard = f; };
globalThis.removeEventListener = () => { heard = undefined; };
const { draftOf, giveToBox, holdDraft, keepDraft, pruneDrafts, returnDraft, watchDraft } = await import("../src/lib/drafts.ts");
// The clock is the test's own: the hold passes at once, and exactly.
mock.timers.enable({ apis: ["setTimeout", "Date"], now: Date.now() });
const later = async () => mock.timers.tick(450);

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

test("a big file's words are only put together when they are stored", async () => {
  let made = 0;
  for (const n of [1, 2, 3]) keepDraft("file:a", () => { made++; return `v${n}`; });
  assert.equal(made, 0);
  await later();
  assert.deepEqual([made, draftOf("file:a")], [1, "v3"]);
  keepDraft("file:a", "");
});

test("typing without a pause is stored as it goes, and a reload stores the last keys", async () => {
  for (let i = 0; i < 12; i++) {
    keepDraft("fast", "w".repeat(i + 1));
    mock.timers.tick(100);
  }
  assert.ok(disk.has("ui.draft.fast"), "a second of typing with no gap of 400 ms is on disk");
  keepDraft("quick", "last keys");
  hide();
  assert.equal(JSON.parse(disk.get("ui.draft.quick") ?? '""'), "last keys");
  keepDraft("fast", "");
  keepDraft("quick", "");
});

test("another window's typing or sending is read from the disk, not from what this window remembers", async () => {
  keepDraft("two", "mine");
  assert.equal(draftOf("two"), "mine", "a box put back at once has the last keys");
  await later();
  disk.set("ui.draft.two", JSON.stringify("mine, and more"));
  assert.equal(draftOf("two"), "mine, and more");
  disk.delete("ui.draft.two"); // sent there
  assert.equal(draftOf("two"), "");
});

test("the same words open in two windows follow each other", () => {
  let box = "hello";
  const off = watchDraft("c", (was, now) => { if (box === was) box = now; });
  heard({ key: "ui.draft.other", oldValue: '"hello"', newValue: null });
  assert.equal(box, "hello");
  heard({ key: "ui.draft.c", oldValue: '"hello"', newValue: '"hello you"' });
  assert.equal(box, "hello you");
  heard({ key: "ui.draft.c", oldValue: '"hello you"', newValue: null });
  assert.equal(box, "", "sent there: gone here");
  box = "words of its own";
  heard({ key: "ui.draft.c", oldValue: '"x"', newValue: '"xy"' });
  assert.equal(box, "words of its own");
  off();
  assert.equal(heard, undefined);
});

test("with the storage full, the words stay in this window", async () => {
  const { setItem } = localStorage;
  localStorage.setItem = () => { throw new Error("full"); };
  keepDraft("full", "words");
  await later();
  localStorage.setItem = setItem;
  assert.equal(draftOf("full"), "words");
  keepDraft("full", "");
  assert.equal(draftOf("full"), "");
});

test("a deleted or locked chat keeps no draft; the new-chat screen's stays", async () => {
  for (const id of ["gone", "here", "home"]) keepDraft(id, "words");
  await later();
  keepDraft("gone2", "words"); // still waiting
  pruneDrafts((id) => id.startsWith("gone"));
  await later();
  assert.deepEqual([...disk.keys()].sort(), ["ui.draft.here", "ui.draft.home"]);
});

test("what is typed in an open chat with a lock outlives its box, never on disk, and goes when it locks", async () => {
  keepDraft("open", "before the lock");
  await later();
  holdDraft("open", "half a thought");
  holdDraft("shut", "words");
  await later();
  assert.deepEqual([draftOf("open"), disk.has("ui.draft.open")], ["half a thought", false]);
  pruneDrafts(() => true, (id) => id === "shut"); // every chat under a lock leaves the disk, only a shut one the memory
  assert.deepEqual([draftOf("open"), draftOf("shut")], ["half a thought", ""]);
  keepDraft("open", "half a thought"); // the lock was taken off
  await later();
  assert.ok(disk.has("ui.draft.open"));
  holdDraft("open", "");
  assert.equal(draftOf("open"), "");
  const box = readFileSync(new URL("../src/components/Chat/InputBar.tsx", import.meta.url), "utf8");
  assert.match(box, /\(mayKeep \? keepDraft : holdDraft\)\(chatId, text\)/);
});

test("switching computers keeps what was typed in the other one's chats", () => {
  // The list of chats is the open computer's: one that is not in it was never deleted, only one that was in it before.
  assert.match(readFileSync(new URL("../src/store/app.ts", import.meta.url), "utf8"), /pruneDrafts\(\(id\) => gone\.has\(id\) \|\| !!lockRoot\(chats, id\), \(id\) => gone\.has\(id\) \|\| isLockedNow\(/);
});

test("an editor in Settings with a Save button keeps what was typed when Settings closes", () => {
  const src = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
  assert.equal(src("Settings/SettingsModal.tsx").match(/\{KEPT\(<SettingsBody/g)?.length, 2); // the dialog and the tab
  for (const [f, draft] of [["AutomationsTab", "TriggerInput"], ["SavedRunsTab", "RunInput"]])
    assert.match(src(`Settings/tabs/${f}.tsx`), new RegExp(`useEditForm<${draft}>`), f);
  assert.match(readFileSync(new URL("../src/lib/automationRows.ts", import.meta.url), "utf8"), /const asInput = .*updatedAt: t\.updatedAt/); // or a save is never refused as stale
  assert.match(src("Settings/tabs/SkillsTab.tsx"), /useKept<\(SkillSeed & \{ makes\?: Makes \}\) \| null>/);
  assert.match(src("Settings/tabs/MemoryTab.tsx"), /useEditForm<.*>\("memory"\)/);
  assert.match(src("Zones/ZoneForm.tsx"), /useKept<.*>\("zone\.new"/);
});

test("a message that was refused is back in its chat, also when the box was closed meanwhile, never over newer words", async () => {
  keepDraft("refused", "my message");
  keepDraft("refused", ""); // sent
  returnDraft("refused", "my message");
  assert.equal(draftOf("refused"), "my message");
  await later();
  assert.equal(JSON.parse(disk.get("ui.draft.refused")), "my message");
  keepDraft("refused", "newer words");
  returnDraft("refused", "my message");
  assert.equal(draftOf("refused"), "newer words");
  // The box does so when a send fails; for a chat under a lock in memory only.
  assert.match(readFileSync(new URL("../src/components/Chat/InputBar.tsx", import.meta.url), "utf8"), /cur : savedText\)\);\s+returnDraft\(chatId, savedText, keepable\(useApp\.getState\(\)\.chats, chatId\) \? keepDraft : holdDraft\)/);
});

test("a box that opens with a draft has its caret after the draft", async () => {
  const { readFileSync } = await import("node:fs");
  const src = readFileSync(new URL("../src/components/Chat/PromptHighlight.tsx", import.meta.url), "utf8");
  assert.match(src, /useEffect\(\(\) => \{ const el = taRef\.current; el\?\.setSelectionRange\(el\.value\.length, el\.value\.length\); \}, \[\]\)/);
});

test("words said into the box are in it before anything can stop the send", () => {
  const box = readFileSync(new URL("../src/components/Chat/InputBar.tsx", import.meta.url), "utf8");
  // Both Send and Queue: the recording is gone by then, so a mode that won't switch would lose them.
  assert.equal(box.match(/await dictation\.finishForSend\(\).*;\n\s*if \(dictated === false\) return;\n\s*if \(dictated !== null\) setText\(dictated\);/g)?.length, 2);
});

test("words that lost their place go to the box after what is written there, on screen as well as kept", async () => {
  const box = { text: "half a" };
  keepDraft("g", box.text);
  const off = watchDraft("g", (was, now) => { if (box.text === was) box.text = now; });
  giveToBox("g", "edited words");
  assert.deepEqual([box.text, draftOf("g")], ["half a\n\nedited words", "half a\n\nedited words"]);
  off();
  keepDraft("g", "");
  giveToBox("g", "alone");
  assert.equal(draftOf("g"), "alone");
  assert.equal(box.text, "half a\n\nedited words", "a box that is gone hears nothing");
  keepDraft("g", "");
});
