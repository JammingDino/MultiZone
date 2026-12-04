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

test("zones from a file written before the library link match the library by name; a 074+ file's are kept", () => {
  const zones = [{ id: "a", name: "Data Analyst" }, { id: "b", name: "Mine", libraryEntryId: null }, { id: "c", name: "Coder", libraryEntryId: "curated-coder" }];
  const b = parseSettingsBundle(JSON.stringify({ kind: "multizone.settings", version: 2, zones }));
  assert.deepEqual(b.zones.map((z) => z.libraryEntryId), ["by-name", null, "curated-coder"]);
});

import { riskyImportChanges, changesApi } from "../src/lib/settingsBundleFile.ts";

test("an import that opens the API to the network says so, change by change", () => {
  const current = { apiEnabled: false, apiLan: false, apiBindAddress: "", apiDiscovery: false, apiToken: "a" };
  const { network } = riskyImportChanges({ apiEnabled: true, apiLan: true, apiBindAddress: "10.0.0.5", apiDiscovery: true }, current);
  assert.equal(network.length, 4);
  assert.match(network.join(" "), /Turns on/);
  assert.match(network.join(" "), /on your network/);
  assert.match(network.join(" "), /10\.0\.0\.5/);
  assert.match(network.join(" "), /Announces/);
  // The same values as now, or keys the file leaves out, are not changes.
  assert.deepEqual(riskyImportChanges({ apiEnabled: false }, current).network, []);
  assert.deepEqual(riskyImportChanges({}, { ...current, apiEnabled: true }).network, []);
  assert.equal(changesApi({ apiToken: "b" }, current), true);
  assert.equal(changesApi({ apiToken: "a", zoneLibraryPageSize: 9 }, current), false);
});

test("an import that loosens approvals lists what it loosens, and tightening is quiet", () => {
  const current = {
    autoApproveLevel: "safe",
    protectGit: true,
    planEntry: "ask",
    approvals: { categories: { shell: false }, shellAllow: ["git status"], shellDeny: ["git push"], editAllow: [], editDeny: ["/etc"] },
  };
  const loose = riskyImportChanges({
    autoApproveLevel: "all",
    protectGit: false,
    planEntry: "auto",
    approvals: { categories: { edit: true }, shellAllow: ["git status", "rm"], shellDeny: [], editAllow: ["/"] },
  }, current).approvals.join("\n");
  for (const re of [/approve every tool/, /edit tools without asking/, /Stops always asking about shell/, /`rm`/, /Stops refusing these commands: `git push`/, /Edits these paths without asking: `\/`/, /Stops refusing edits in: `\/etc`/, /\.git/, /plan mode/]) {
    assert.match(loose, re);
  }
  assert.doesNotMatch(loose, /git status/);
  const tight = riskyImportChanges({ autoApproveLevel: "none", protectGit: true, approvals: { ...current.approvals, shellDeny: ["git push", "curl"] } }, current);
  assert.deepEqual(tight.approvals, []);
});

import { blankValues, keepLocalValues } from "../src/lib/settingsBundleFile.ts";

test("a file without secrets keeps MCP env and header names but no values, and importing it keeps this install's", () => {
  const headers = JSON.stringify({ Authorization: "Bearer sk-live", "X-Team": "core" });
  const blank = blankValues(headers);
  assert.deepEqual(JSON.parse(blank), { Authorization: "", "X-Team": "" });
  assert.equal(blankValues(null), null);
  assert.equal(blankValues("not json"), null);
  // Over a row this install has: blanks take the local value, a value the file does carry wins.
  const merged = JSON.parse(keepLocalValues(JSON.stringify({ Authorization: "", "X-Team": "ops", New: "" }), headers));
  assert.deepEqual(merged, { Authorization: "Bearer sk-live", "X-Team": "ops", New: "" });
  assert.equal(keepLocalValues(null, headers), null);
  assert.equal(keepLocalValues(blank, null), blank);
});

import { readFileSync } from "node:fs";

test("the Rust export leaves out the same machine-local settings the window's file parser drops", () => {
  const rs = readFileSync(new URL("../src-tauri/src/commands/settings_bundle.rs", import.meta.url), "utf8");
  const list = rs.match(/LOCAL_ONLY_SETTINGS: \[&str; \d+\] = \[([^\]]*)\]/)[1];
  assert.deepEqual([...list.matchAll(/"([^"]+)"/g)].map((m) => m[1]).sort(), [...LOCAL_ONLY_SETTINGS].sort());
});
