// What the zone library will import (round 11): a zone, not another MultiZone file or a bare object.
import test from "node:test";
import assert from "node:assert/strict";
import { notAZone } from "../src/lib/zoneFile.ts";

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
