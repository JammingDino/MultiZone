import test from "node:test";
import assert from "node:assert/strict";
import { whatsNewDecision as d } from "../src/lib/whatsNew.ts";

const base = { enabled: true, seen: "0.23.2", current: "0.23.3", freshInstall: false, hasNotes: true };

test("shows once on a new version, then never again", () => {
  assert.deepEqual(d(base), { show: true, record: false });
  assert.deepEqual(d({ ...base, seen: "0.23.3" }), { show: false, record: false });
});
test("off, no notes, and fresh installs stay silent but record the version", () => {
  assert.deepEqual(d({ ...base, enabled: false }), { show: false, record: true });
  assert.deepEqual(d({ ...base, hasNotes: false }), { show: false, record: true });
  assert.deepEqual(d({ ...base, seen: "", freshInstall: true }), { show: false, record: true });
});
test("an upgrade from a build that recorded nothing still shows", () => {
  assert.deepEqual(d({ ...base, seen: "" }), { show: true, record: false });
});

import { tryItems } from "../src/lib/whatsNewTry.ts";
test("0.23.8 offers each Try it once, including Join a shared board", () => {
  const ids = tryItems("0.23.8").map((t) => t.id);
  assert.equal(new Set(ids).size, ids.length);
  assert.ok(ids.includes("join"));
  assert.deepEqual(tryItems("0.0.0"), []);
});

test("0.23.9 offers Secrets and MCP approval", () => {
  assert.deepEqual(tryItems("0.23.9").map((t) => t.id), ["secrets", "mcp"]);
});
