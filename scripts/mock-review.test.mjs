import { test } from "node:test";
import assert from "node:assert/strict";
import { reviewStep } from "./mock-provider.mjs";

const sys = { role: "system", content: "You are a code reviewer. Another agent…" };

test("only the reviewer's request gets a review reply", () => {
  assert.equal(reviewStep({ messages: [{ role: "user", content: 'review={"verdict":"ok"} script=[]' }] }), null);
  const said = '{"verdict":"issues","findings":[{"severity":"high","text":"x"}]}';
  const user = { role: "user", content: `## The user's request\nreview=${said} script=[{"text":"done"}]\n\n## diff` };
  assert.equal(reviewStep({ messages: [sys, user] }).text, said);
  assert.equal(reviewStep({ messages: [sys, { role: "user", content: "no knob" }] }).text, '{"verdict":"ok","findings":[]}');
});
