// The model's own listing beats its name for image input; the user's override beats both (`src/lib/vision.ts`).
import test from "node:test";
import assert from "node:assert/strict";
import { resolveVisionCapable } from "../src/lib/vision.ts";

const qwen = "mlx-community--Qwen4-35B-A3B-oQ4e-mtp";

test("a name that hides vision is text-only until the provider's list says otherwise", () => {
  assert.equal(resolveVisionCapable(qwen, {}), false);
  assert.equal(resolveVisionCapable(qwen, {}, { [qwen]: true }), true);
});
test("a list that says text-only beats a name that looks vision-capable", () => {
  assert.equal(resolveVisionCapable("gpt-4o-mini", {}, { "gpt-4o-mini": false }), false);
});
test("the user's override wins over what the list said", () => {
  assert.equal(resolveVisionCapable(qwen, { [qwen]: "off" }, { [qwen]: true }), false);
  assert.equal(resolveVisionCapable(qwen, { [qwen]: "on" }, { [qwen]: false }), true);
});
test("nothing detected keeps the name heuristic", () => {
  assert.equal(resolveVisionCapable("gemma-4-26b", {}, {}), true);
});
