import test from "node:test";
import assert from "node:assert/strict";
import { switchSource } from "../src/lib/triggerSwitch.ts";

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
