// Sweeps 27 and 31: a stored setting of the wrong kind, or outside its choices, reads as its default.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { sameKindAsDefault } from "../src/lib/settingKinds.ts";
import { DEFAULT_APP_SETTINGS } from "../src/lib/types.ts";
import { OUTPUT, generate } from "./gen-setting-kinds.mjs";

test("a value of the wrong kind, or null over a default, is dropped so the default shows; unknown keys are kept", () => {
  const d = { fontSize: 14, sendKey: "enter", autoTitle: true, list: [], obj: {}, baseZoneId: null };
  const got = sameKindAsDefault(d, { fontSize: "huge", sendKey: 42, autoTitle: "yes", list: "x", obj: [], baseZoneId: "z1", extra: 5, fontSize2: "a" });
  assert.deepEqual(got, { baseZoneId: "z1", extra: 5, fontSize2: "a" });
  assert.deepEqual(sameKindAsDefault(d, { fontSize: null, baseZoneId: null }), { baseZoneId: null });
  assert.deepEqual(sameKindAsDefault(d, { fontSize: 18, sendKey: "ctrl_enter", autoTitle: false, list: ["a"], obj: { a: 1 }, sendKey2: null }), { fontSize: 18, sendKey: "ctrl_enter", autoTitle: false, list: ["a"], obj: { a: 1 }, sendKey2: null });
});

test("a value outside a setting's choices is dropped so the default shows", () => {
  const table = { sendKey: ["enter", "ctrl_enter"], fontSize: "number" };
  assert.deepEqual(sameKindAsDefault({ sendKey: "enter", fontSize: 14 }, { sendKey: "s27", fontSize: 18 }, table), { fontSize: 18 });
  assert.deepEqual(sameKindAsDefault({ sendKey: "enter" }, { sendKey: "ctrl_enter" }, table), { sendKey: "ctrl_enter" });
  const nullDefault = { planUsagePauseAt: null }, kinds = { planUsagePauseAt: "number" };
  assert.deepEqual(sameKindAsDefault(nullDefault, { planUsagePauseAt: "x" }, kinds), {});
  assert.deepEqual(sameKindAsDefault(nullDefault, { planUsagePauseAt: 80 }, kinds), { planUsagePauseAt: 80 });
  assert.deepEqual(sameKindAsDefault(nullDefault, { planUsagePauseAt: null }, kinds), { planUsagePauseAt: null });
});

test("the backend's table of setting kinds and choices is generated from types.ts", async () => {
  assert.equal(readFileSync(OUTPUT, "utf8"), await generate(), "stale — run: node scripts/gen-setting-kinds.mjs");
});

test("every default is one of its own setting's choices", () => {
  const table = JSON.parse(readFileSync(OUTPUT, "utf8"));
  const choiceFields = Object.entries(table).filter(([, v]) => Array.isArray(v));
  assert.ok(choiceFields.length >= 20, `only ${choiceFields.length} settings with choices — has AppSettings changed shape?`);
  for (const k of ["planUsagePauseAt", "baseZoneId", "sttProviderId", "sttInputDevice", "ttsProviderId"]) assert.ok(typeof table[k] === "string", `${k} has no kind`);
  for (const [k, choices] of choiceFields) assert.ok(choices.includes(DEFAULT_APP_SETTINGS[k]), `${k}: default ${DEFAULT_APP_SETTINGS[k]} is not among ${choices}`);
});
