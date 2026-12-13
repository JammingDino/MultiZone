// The "Reply to emails" preset: a small zone (Everything search, Gmail, the time) and a prompt that carries the whole email.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const src = readFileSync(new URL("../src/lib/defaultZones.ts", import.meta.url), "utf8");

test("the reply zone has only memory, google and the time, and is library-only", () => {
  const z = src.slice(src.indexOf('name: "Reply to emails"'), src.indexOf('name: "Translator"'));
  assert.match(z, /tools: \["memory", "google", "date_time"\]/);
  assert.match(z, /preinstall: false/);
  assert.match(z, /only for a fact the email does not contain/);
});

test("the reply prompt hands over sender, subject and body", () => {
  const p = src.match(/REPLY_PROMPT = "(.*)";/)[1];
  for (const f of ["{{from}}", "{{subject}}", "{{body}}"]) assert.ok(p.includes(f), f);
});
