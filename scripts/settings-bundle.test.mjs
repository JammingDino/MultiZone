// A settings export is a file someone else may have written: the import takes only what an export would write.
import test from "node:test";
import assert from "node:assert/strict";
import { parseSettingsBundle, LOCAL_ONLY_SETTINGS } from "../src/lib/settingsBundleFile.ts";

const file = (appSettings) => JSON.stringify({ kind: "multizone.settings", version: 2, appSettings });

test("an import drops the keys an export never writes, and keeps the rest", () => {
  const b = parseSettingsBundle(file({ apiToken: "known", markdownMirrorDir: "/tmp/x", defaultDirectory: "/tmp/y", zoneLibraryPageSize: 12 }));
  for (const k of LOCAL_ONLY_SETTINGS) assert.equal(k in b.appSettings, false, k);
  assert.equal(b.appSettings.zoneLibraryPageSize, 12);
  // The token travels (decided 30 Nov); this machine's folders don't.
  assert.equal(b.appSettings.apiToken, "known");
});

test("a settings blob that is not an object imports as no preferences", () => {
  assert.deepEqual(parseSettingsBundle(file("apiToken")).appSettings, {});
  assert.deepEqual(parseSettingsBundle(file(["x"])).appSettings, {});
});

test("a truncated, foreign or newer file is refused", () => {
  assert.throws(() => parseSettingsBundle(file({}).slice(0, 20)), /valid JSON/);
  assert.throws(() => parseSettingsBundle("{}"), /isn't a MultiZone settings export/);
  assert.throws(() => parseSettingsBundle(JSON.stringify({ kind: "multizone.settings", version: 99 })), /newer/);
});
