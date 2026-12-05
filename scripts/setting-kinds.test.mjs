// Sweep 27: a stored setting of the wrong kind reads as its default.
import test from "node:test";
import assert from "node:assert/strict";
import { sameKindAsDefault } from "../src/lib/settingKinds.ts";

test("a value of the wrong kind, or null over a default, is dropped so the default shows; unknown keys are kept", () => {
  const d = { fontSize: 14, sendKey: "enter", autoTitle: true, list: [], obj: {}, baseZoneId: null };
  const got = sameKindAsDefault(d, { fontSize: "huge", sendKey: 42, autoTitle: "yes", list: "x", obj: [], baseZoneId: "z1", extra: 5, fontSize2: "a" });
  assert.deepEqual(sameKindAsDefault(d, { fontSize: null, baseZoneId: null }), { baseZoneId: null });
  assert.deepEqual(got, { baseZoneId: "z1", extra: 5, fontSize2: "a" });
  assert.deepEqual(sameKindAsDefault(d, { fontSize: null, baseZoneId: null }), { baseZoneId: null });
  assert.deepEqual(sameKindAsDefault(d, { fontSize: 18, sendKey: "ctrl_enter", autoTitle: false, list: ["a"], obj: { a: 1 }, sendKey2: null }), { fontSize: 18, sendKey: "ctrl_enter", autoTitle: false, list: ["a"], obj: { a: 1 }, sendKey2: null });
});

test("the backend's table of setting kinds matches DEFAULT_APP_SETTINGS", async () => {
  const { readFileSync } = await import("node:fs");
  const { DEFAULT_APP_SETTINGS: d } = await import("../src/lib/types.ts");
  const { kindOf } = await import("../src/lib/settingKinds.ts");
  const want = Object.fromEntries(Object.keys(d).sort().filter((k) => d[k] !== null).map((k) => [k, kindOf(d[k])]));
  const have = JSON.parse(readFileSync(new URL("../src-tauri/src/commands/setting_kinds.json", import.meta.url), "utf8"));
  assert.deepEqual(have, want, "update src-tauri/src/commands/setting_kinds.json to this object (the API refuses writes of the wrong kind by it)");
});
