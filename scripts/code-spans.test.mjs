// Plan titles and step names: backticks become code spans, not raw characters.

import test from "node:test";
import assert from "node:assert/strict";
import { codeSpans } from "../src/lib/codeSpans.ts";

test("backticked words come out at odd indexes", () => {
  assert.deepEqual(codeSpans("Add `remove` command + id validation"), ["Add ", "remove", " command + id validation"]);
  assert.deepEqual(codeSpans("Wire up `done` and `remove`"), ["Wire up ", "done", " and ", "remove", ""]);
});

test("plain text and an unpaired backtick stay as they are", () => {
  assert.deepEqual(codeSpans("Store an optional due date"), ["Store an optional due date"]);
  assert.deepEqual(codeSpans("it's a `half"), ["it's a `half"]);
});
