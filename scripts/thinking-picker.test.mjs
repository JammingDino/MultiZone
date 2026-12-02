// The zone editor's reasoning picker (0.24).

import test from "node:test";
import assert from "node:assert/strict";
import { applyPick, asEffort, pickerOptions, pickerValue } from "../src/lib/thinkingPicker.ts";

test("options follow the detected profile", () => {
  assert.equal(pickerOptions({ control: "none", levels: [], canDisable: true }), null);
  assert.deepEqual(pickerOptions({ control: "effort", levels: ["low", "medium", "high", "xhigh", "max"], canDisable: true }),
    ["off", "low", "medium", "high", "xhigh", "max"]);
  assert.deepEqual(pickerOptions({ control: "effort", levels: ["low", "medium", "high"], canDisable: false }), ["low", "medium", "high"]);
  assert.deepEqual(pickerOptions({ control: "toggle", levels: [], canDisable: true }), ["off", "on"]);
  assert.deepEqual(pickerOptions({ control: "always", levels: [], canDisable: false }), ["off", "on"]);
});

test("the shown value matches what is sent", () => {
  const five = ["off", "low", "medium", "high", "xhigh", "max"];
  assert.equal(pickerValue(false, "high", five), "off");
  assert.equal(pickerValue(true, "xhigh", five), "xhigh");
  assert.equal(pickerValue(true, "max", ["off", "low", "medium", "high"]), "high");
  assert.equal(pickerValue(true, "medium", ["low", "high"]), "high", "a tie goes up");
  assert.equal(pickerValue(true, "medium", ["off", "on"]), "on");
  assert.equal(pickerValue(false, "low", ["low", "medium", "high"]), "low", "a model that cannot stop shows its level");
});

test("a pick sets the zone's switch and level", () => {
  assert.deepEqual(applyPick("off", "high"), { enabled: false, effort: "high" });
  assert.deepEqual(applyPick("on", "high"), { enabled: true, effort: "high" });
  assert.deepEqual(applyPick("max", "high"), { enabled: true, effort: "max" });
  // A provider that lists `none` gets it back as picked (it used to read as medium).
  const pick = applyPick("none", "medium");
  assert.equal(pickerValue(pick.enabled, pick.effort, ["off", "none", "low", "medium"]), "none");
});

test("an imported zone keeps every reasoning level, and junk reads as medium", () => {
  for (const l of ["none", "minimal", "low", "medium", "high", "xhigh", "max"]) assert.equal(asEffort(l), l);
  for (const v of [undefined, null, 3, "", "HIGH", "extreme"]) assert.equal(asEffort(v), "medium");
});
