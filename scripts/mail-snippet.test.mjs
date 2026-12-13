import test from "node:test";
import assert from "node:assert/strict";
import { mailSnippet } from "../src/lib/mailSnippet.ts";

test("an email's header is split from its body; other text is left alone", () => {
  const t = "Email from Sam Taylor <sam@example.com> to me@example.com, Sat 12 Dec 2026. Subject: Shed delivery date\n\nThe shed kit arrives on 14 January.";
  assert.deepEqual(mailSnippet(t), { from: "Sam Taylor <sam@example.com>", subject: "Shed delivery date", body: "The shed kit arrives on 14 January." });
  assert.deepEqual(mailSnippet("Email from A to B, Sat 12 Dec 2026. Subject: Hi"), { from: "A", subject: "Hi", body: "" });
  assert.equal(mailSnippet("We decided to put the shed by the back fence."), null);
});
