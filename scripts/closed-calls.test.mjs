import test from "node:test";
import assert from "node:assert/strict";
import { closedCalls } from "../src/lib/grouping.ts";

test("a call a close cut off reads as stopped, an answered one is left", () => {
  const call = (id) => ({ id, type: "function", function: { name: "compete", arguments: "{}" } });
  const msgs = [{ id: "a", role: "assistant", toolCalls: JSON.stringify([call("x"), call("y")]) }, { id: "t", role: "tool", toolCallId: "x" }];
  const out = closedCalls(msgs, true);
  assert.deepEqual(out.map((m) => [m.role, m.toolCallId]), [["assistant", undefined], ["tool", "y"], ["tool", "x"]]);
  assert.match(out[1].content, /Stopped before it finished.*stopped/, "Stop does this too, so it says nothing of a close");
  assert.equal(msgs.length, 2, "nothing is written back");
});

test("a call before a later step of its own column is cut off; a running one, or another column's, is left", () => {
  const calls = JSON.stringify([{ id: "x", type: "function", function: { name: "shell", arguments: "{}" } }]);
  const step = (id, over) => ({ id, role: "assistant", toolCalls: calls.replace('"x"', `"${id}-x"`), ...over });
  const running = [step("a")];
  assert.equal(closedCalls(running), running, "the last step may be running or waiting for approval");
  const beside = [step("a"), step("b", { zoneId: "z" })];
  assert.equal(closedCalls(beside), beside, "a later step of another column says nothing");
  assert.deepEqual(closedCalls([...beside, { id: "c", role: "assistant" }]).filter((m) => m.role === "tool").map((m) => m.toolCallId), ["a-x"]);
  assert.deepEqual(closedCalls(beside, true, { z: 1 }).filter((m) => m.role === "tool").map((m) => m.toolCallId), ["a-x"]);
});
