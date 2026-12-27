import { test } from "node:test";
import assert from "node:assert/strict";
import { chatShape, responsesRefusal } from "./mock-provider.mjs";

test("the mock refuses a /responses step without its reasoning item, as OpenAI does", () => {
  const user = { role: "user", content: [{ type: "input_text", text: "go" }] };
  const thought = { type: "reasoning", id: "rs", summary: [], encrypted_content: "enc:gpt-5.3-codex:read" };
  const step = [{ type: "function_call", call_id: "c", name: "read", arguments: "{}" }, { type: "function_call_output", call_id: "c", output: "x" }];
  const why = (input, more) => { const body = { model: "gpt-5.3-codex", store: false, input, ...more }; return responsesRefusal(body, chatShape(body)); };
  assert.equal(why([user, thought, ...step]), null);
  assert.match(why([user, ...step]), /without its required 'reasoning' item/);
  assert.equal(why([user, ...step, user]), null, "an earlier turn's isn't checked");
  assert.match(why([user], { store: undefined }), /stored/);
  assert.match(why([user], { temperature: 1 }), /temperature/);
  assert.deepEqual(chatShape({ input: [user, thought, ...step] }).messages.map((m) => m.role), ["user", "assistant", "tool"]);
});
