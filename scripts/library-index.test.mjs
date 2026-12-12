import test from "node:test";
import assert from "node:assert/strict";
import { buildIndex } from "./library-index.mjs";

const pack = (name) => JSON.stringify({ kind: "multizone.pack", version: 1, name, description: `${name} pack` });

test("a new pack starts at 1.0.0, versions are kept, bumped or set, and the hash follows the file", () => {
  const a = buildIndex({ "research-buddy.mzpack.json": pack("Research Buddy") }, null, { name: "Mine" });
  assert.equal(a.kind, "multizone.library");
  assert.deepEqual([a.packs[0].id, a.packs[0].version, a.packs[0].path], ["research-buddy", "1.0.0", "packs/research-buddy.mzpack.json"]);
  const kept = buildIndex({ "research-buddy.mzpack.json": pack("Research Buddy") }, a);
  assert.equal(kept.packs[0].version, "1.0.0");
  assert.equal(kept.name, "Mine");
  const bumped = buildIndex({ "research-buddy.mzpack.json": pack("Research Buddy v2") }, a, { bump: ["research-buddy"] });
  assert.equal(bumped.packs[0].version, "1.0.1");
  assert.notEqual(bumped.packs[0].sha256, a.packs[0].sha256);
  assert.equal(buildIndex({ "x.json": pack("X") }, null, { set: { x: "2.1.0" } }).packs[0].version, "2.1.0");
  assert.throws(() => buildIndex({ "x.json": "{\"kind\":\"other\"}" }, null), /not a MultiZone pack/);
});
