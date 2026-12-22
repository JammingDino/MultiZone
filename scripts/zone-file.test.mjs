// What the zone library will import (round 11): a zone, not another MultiZone file or a bare object.
import test from "node:test";
import assert from "node:assert/strict";
import { importedFrom, notAZone } from "../src/lib/zoneFile.ts";

test("a zone file passes, by any one zone field", () => {
  assert.equal(notAZone({ name: "Critic", systemPrompt: "Be blunt." }), null);
  assert.equal(notAZone({ model: "sonnet" }), null);
  assert.equal(notAZone({ tools: ["date_time"] }), null);
});

test("other MultiZone files are named", () => {
  assert.equal(notAZone({ kind: "multizone.settings", version: 1, zones: [] }), "That's a settings export, not a zone");
  assert.equal(notAZone({ kind: "multizone.saved-run", name: "x", template: "y" }), "That's a saved run, not a zone");
});

test("anything else is not a zone", () => {
  for (const raw of [null, [1, 2], 3, "s", { name: "only a name", icon: "Box" }, { kind: "toString" }]) {
    assert.match(notAZone(raw), /^Not a zone file/, JSON.stringify(raw));
  }
});

// CN, CH 1: an exported zone carries its approval rules; old files have none.
import { importedApprovals } from "../src/lib/approvals.ts";
test("a zone file's approval rules are read as an object or a string, and junk is dropped", () => {
  const rules = { categories: { shell: false }, shellDeny: ["git push"], planEntry: "ask", competeAutoPick: true, extra: 1 };
  const got = JSON.parse(importedApprovals(rules));
  assert.deepEqual(got.categories, { shell: false });
  assert.deepEqual(got.shellDeny, ["git push"]);
  assert.equal(got.competeAutoPick, true);
  assert.equal(got.extra, undefined, "unknown keys are not stored");
  assert.deepEqual(JSON.parse(importedApprovals(JSON.stringify(rules))), got);
  assert.equal(importedApprovals(undefined), null, "a file from before 0.23.3");
  assert.equal(importedApprovals({}), null, "overrides nothing");
  assert.equal(importedApprovals("not json"), null);
  assert.equal(importedApprovals([1]), null);
});

import { updatedToolConfig } from "../src/lib/zoneFile.ts";

test("updating a zone from its preset keeps the zone's own sandbox and folders", () => {
  const mine = JSON.stringify({ shell_sandbox: "always", file_system: { allowed_roots: ["/in"] }, research: "auto" });
  assert.deepEqual(JSON.parse(updatedToolConfig(mine, '{"research":"always"}')), { shell_sandbox: "always", file_system: { allowed_roots: ["/in"] }, research: "always" });
  assert.equal(updatedToolConfig("not json", "{}"), "{}");
});

test("an imported zone says it came from a file, whoever the file says saved it", () => {
  const from = "From a file or a link";
  assert.deepEqual(importedFrom({ author: "You", source: "Saved by you" }), { author: "Imported", source: from });
  assert.deepEqual(importedFrom({ author: "MultiZone Team", source: "Curated" }), { author: "Imported", source: from });
  assert.deepEqual(importedFrom({ author: "Ann" }), { author: "Ann", source: from });
  assert.deepEqual(importedFrom({}), { author: "Imported", source: from });
});
