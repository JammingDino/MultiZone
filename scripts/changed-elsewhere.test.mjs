// What a window missed (a phone asleep, the quick window hidden) is read again; a read that failed isn't "deleted".
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");

test("after a reconnect the settings, theme, goals, study and automation pages and open boards are read again", () => {
  const store = read("store/app.ts"), at = store.indexOf("async resyncAfterReconnect()");
  const body = store.slice(at, store.indexOf("\n  },", at));
  for (const what of ["s.loadThemeFromBackend)", "s.loadAppSettings)", "s.loadDefaultZone)", "tellMissed()"]) assert.ok(body.includes(what), what);
  assert.match(read("lib/remote/transport.ts"), /deliver\("goals-changed", \{ id: "" \}\);\s*deliver\("study-changed", null\);\s*deliver\("triggers-changed", \{\}\);\s*deliver\("boards-changed", \{ id: "",/);
  // An empty id is whichever goal: each listener for one goal must take it.
  for (const f of ["components/Goals/GoalTab.tsx", "components/Board/PhoneSheets.tsx"]) assert.match(read(f), /!e\.id \|\| e\.id === /, f);
  assert.match(read("components/Board/chatCards.ts"), /if \(!e\.id\) \{ goals\.forEach/);
  assert.match(read("components/Board/BoardTab.tsx"), /\(id && id !== boardId\) \|\| gone/);
});

test("the quick window hears of changes as the main one does", () => {
  assert.match(read("components/Quick/QuickApp.tsx"), /useChangesElsewhere\(\)/);
  const data = read("lib/useAppData.ts"), at = data.indexOf("export function useChangesElsewhere()");
  assert.match(data.slice(at), /onSettingsUpdated[\s\S]*onAppDataChanged/);
  assert.match(data.slice(0, at), /useChangesElsewhere\(\);/);
});

test("a goal page that couldn't be read isn't a deleted goal", () => {
  for (const f of ["components/Goals/GoalTab.tsx", "components/Board/PhoneSheets.tsx"]) {
    assert.match(read(f), /isNotFound\(e\) (\?|&&) set(Missing|Gone)\(true\)/, f);
    assert.doesNotMatch(read(f), /\(\) => set(Missing|Gone)\(true\)/, f);
  }
});

test("the New goal form shows what it will start: no more workers than allowed, no zone that is gone", () => {
  const src = read("components/Goals/GoalTab.tsx");
  assert.match(src, /value=\{atOnce\}/);
  assert.match(src, /maxWorkers: atOnce,\s*\n\s*finishLine/);
  assert.match(src, /leadZoneId: here\(leadZone\)/);
  assert.match(src, /value=\{here\(leadZone\)\}/);
});

test("a double press on Copy makes one template", () => {
  assert.match(read("components/Goals/GoalTemplates.tsx"), /one\(\(\) => api\.copyGoalTemplate/);
});

test("an answer edited, messages taken out and a chat's tags changed elsewhere are read again where they are held (T381)", () => {
  const data = read("lib/useAppData.ts");
  assert.match(data, /\(messages\\\/\|participant-messages\|tags\)/);
  assert.match(data, /s\.messagesByChat\[of\[1\]\] && !s\.streamingByChat\[of\[1\]\]\) void s\.loadMessages/);
});
