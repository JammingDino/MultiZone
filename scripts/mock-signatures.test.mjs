import { test } from "node:test";
import assert from "node:assert/strict";
import { signatureRefusal } from "./mock-provider.mjs";

test("the mock refuses a Gemini 3 step without its thought signature, as Google does", () => {
  const user = { role: "user", content: "go" };
  const step = (sig) => ({ role: "assistant", tool_calls: [{ id: "a", function: { name: "read" }, ...(sig ? { extra_content: { google: { thought_signature: sig } } } : {}) }] });
  const why = (model, ...messages) => signatureRefusal({ model, messages });
  assert.match(why("gemini-3-pro", user, step()), /missing a `thought_signature`/);
  assert.match(why("gemini-3-pro", user, step("sig:gemini-3-pro:write:1")), /not valid/);
  assert.equal(why("gemini-3-pro", user, step("sig:gemini-3-pro:read:1")), null);
  assert.equal(why("gemini-3-pro", user, step("skip_thought_signature_validator")), null);
  assert.equal(why("gemini-3-pro", user, step(), user), null, "an earlier turn's isn't checked");
  assert.equal(why("gemini-2.5-pro", user, step()), null);
});
