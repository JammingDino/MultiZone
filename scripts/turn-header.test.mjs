import { test } from "node:test";
import assert from "node:assert/strict";
import { escapeTurnHeaders, isTurnHeader } from "../src/lib/turnHeader.ts";

test("a pasted turn header is escaped, other lines are left alone", () => {
  assert.ok(isTurnHeader("## User · 2026-01-01 10:00:00"));
  assert.ok(isTurnHeader("## Helper · 11/29/2026, 10:01:00 PM"));
  assert.ok(!isTurnHeader("## Notes"));
  assert.ok(!isTurnHeader("## Step 1 · then the rest"));
  const text = "Old chat:\n\n## User · 2026-01-01 10:00:00\n\nhi\n\\## Bot · 2026-01-01 10:00:01\n## Notes";
  assert.equal(
    escapeTurnHeaders(text),
    "Old chat:\n\n\\## User · 2026-01-01 10:00:00\n\nhi\n\\\\## Bot · 2026-01-01 10:00:01\n## Notes",
  );
  assert.equal(escapeTurnHeaders("plain\r\ntext"), "plain\r\ntext");
});

test("a message's own \"## Session log\" is escaped, so an import does not take it for ours", () => {
  assert.equal(escapeTurnHeaders("a\n## Session log\n## Session logs"), "a\n\\## Session log\n## Session logs");
});
