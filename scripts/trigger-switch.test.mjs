import test from "node:test";
import assert from "node:assert/strict";
import { newCatchUp, switchSource, whileClosed } from "../src/lib/triggerSwitch.ts";

const fresh = { name: "", prompt: "NEW EXAMPLE", config: { q: 1 }, steps: [], enabled: true, maxPerHour: 20 };
test("a prompt and zone the user filled in survive a click on another source", () => {
  const d = { name: "Reply to emails", prompt: "my own words", zoneId: "z1", config: {}, steps: [{ a: 1 }], enabled: false, maxPerHour: 5 };
  const r = switchSource(d, fresh, "OLD EXAMPLE");
  assert.deepEqual([r.name, r.prompt, r.zoneId, r.config, r.steps.length, r.enabled, r.maxPerHour], ["Reply to emails", "my own words", "z1", { q: 1 }, 1, false, 5]);
});
test("an untouched example is replaced by the new source's example", () => {
  const r = switchSource({ name: "x", prompt: "OLD EXAMPLE", zoneId: null, config: {}, steps: [], enabled: true, maxPerHour: 20 }, fresh, "OLD EXAMPLE");
  assert.equal(r.prompt, "NEW EXAMPLE");
});
test("what an automation does about MultiZone closing survives a click on another source", () => {
  const r = switchSource({ name: "x", prompt: "p", zoneId: null, config: {}, steps: [], enabled: true, maxPerHour: 20, carryOn: true, catchUp: 7 }, fresh, "OLD EXAMPLE");
  assert.deepEqual([r.carryOn, r.catchUp], [true, 7]);
});
test("the project, the retries and the daily limit survive a click on another source", () => {
  const r = switchSource({ name: "x", prompt: "p", projectId: "p1", retries: 2, backoffSeconds: 60, dailyCapUsd: 5 }, { ...fresh, projectId: null, retries: 0, backoffSeconds: 30, dailyCapUsd: null }, "OLD EXAMPLE");
  assert.deepEqual([r.projectId, r.retries, r.backoffSeconds, r.dailyCapUsd], ["p1", 2, 60, 5]);
});
test("only sources that can look back offer to catch up", () => {
  for (const k of ["folder", "imap", "gmail", "github"]) assert.ok("catchUp" in whileClosed(k, {}), k);
  assert.ok("catchUp" in whileClosed("calendar", { mode: "new" }));
  for (const [k, c] of [["webhook", {}], ["schedule", {}], ["calendar", { mode: "soon" }]]) assert.ok("note" in whileClosed(k, c), k);
});

test("a new automation catches up where the source can look back, and nowhere else", () => {
  for (const k of ["folder", "imap", "gmail", "github"]) assert.equal(newCatchUp(k), 5, k);
  for (const k of ["webhook", "schedule", "calendar"]) assert.equal(newCatchUp(k), 0, k);
});
