// First run picks the model itself (2026-12-10): the preset's suggestion when listed,
// else the first model that chats, never an embedder.
import test from "node:test";
import assert from "node:assert/strict";
import { pickModel } from "../src/components/Onboarding/pick.ts";

test("the suggestion wins when the server lists it", () => assert.equal(pickModel(["a", "b"], "b"), "b"));
test("an embedder is skipped", () => assert.equal(pickModel(["nomic-embed-text", "qwen"]), "qwen"));
test("an embedder alone is not picked, so the model step shows; empty is null", () => {
  assert.equal(pickModel(["bge-embed"]), null);
  assert.equal(pickModel([]), null);
});
