import test from "node:test";
import assert from "node:assert/strict";
import { closedCalls } from "../src/lib/grouping.ts";

test("a call a close cut off reads as stopped, an answered one is left", () => {
  const call = (id) => ({ id, type: "function", function: { name: "compete", arguments: "{}" } });
  const msgs = [{ id: "a", role: "assistant", toolCalls: JSON.stringify([call("x"), call("y")]) }, { id: "t", role: "tool", toolCallId: "x" }];
  const out = closedCalls(msgs);
  assert.deepEqual(out.map((m) => [m.role, m.toolCallId]), [["assistant", undefined], ["tool", "y"], ["tool", "x"]]);
  assert.match(out[1].content, /stopped/);
  assert.equal(msgs.length, 2, "nothing is written back");
});
