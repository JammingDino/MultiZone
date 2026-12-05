// A turn's memo sees a tool result arrive (4 Dec, plan-mode friction item 7): a window that
// joined mid-turn has no stream state, so the result alone must re-render the turn.
import test from "node:test";
import assert from "node:assert/strict";
import { groupMessages, sameBotTurn } from "../src/lib/grouping.ts";

const msg = (id, role, extra = {}) => ({
  id, chatId: "c", role, content: "[]", toolCalls: null, toolCallId: null,
  reasoning: null, zoneId: null, activeZoneId: "z", createdAt: Number(id.replace(/\D/g, "")), ...extra,
});
const call = (id, name) => JSON.stringify([{ id, type: "function", function: { name, arguments: "{}" } }]);
const bot = (msgs) => groupMessages(msgs, undefined, {}).find((t) => t.type === "bot");

const before = [
  msg("u1", "user", { content: JSON.stringify([{ type: "text", text: "make a plan" }]) }),
  msg("a2", "assistant", { toolCalls: call("t1", "exit_plan_mode") }),
];
const after = [...before, msg("r3", "tool", { toolCallId: "t1", content: JSON.stringify([{ type: "text", text: "{}" }]) })];

test("a tool result arriving re-renders the turn, with no stream state", () => {
  assert.equal(sameBotTurn(bot(before), bot(after)), false);
});

test("an unchanged turn still skips re-rendering", () => {
  assert.equal(sameBotTurn(bot(after), bot(after)), true);
});

test("perspective columns keep the chat's zone order, not the order answers were saved (sweep 35)", () => {
  const text = (t) => JSON.stringify([{ type: "text", text: t }]);
  const round = [
    msg("u1", "user", { content: text("q") }),
    msg("a2", "assistant", { content: text("primary") }),
    msg("b3", "assistant", { zoneId: "zb", content: text("b") }),
    msg("a4", "assistant", { zoneId: "za", content: text("a") }),
  ];
  const lanes = (order) => groupMessages(round, undefined, {}, order).find((t) => t.type === "bot").perspectives.map((p) => p.zoneId);
  assert.deepEqual(lanes([]), ["zb", "za"]);
  assert.deepEqual(lanes(["za", "zb"]), ["za", "zb"]);
  // A zone no longer on the chat goes after the current ones.
  assert.deepEqual(lanes(["za"]), ["za", "zb"]);
});
