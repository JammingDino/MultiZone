// A research draft sent back for more research (4 Dec review) is stored as
// hidden text under a marker line (research.rs `draft_marker`); from the stored
// messages alone it groups as one folded step, and the real answer is the only
// text the turn shows.

import test from "node:test";
import assert from "node:assert/strict";
import { groupMessages, researchDraft } from "../src/lib/grouping.ts";

const msg = (id, role, content, extra = {}) => ({
  id, chatId: "c", role, content: JSON.stringify(content), toolCalls: null, toolCallId: null,
  reasoning: null, zoneId: null, activeZoneId: "z", createdAt: Number(id.replace(/\D/g, "")) || 0, ...extra,
});
const draft = [{ type: "hidden_text", text: "[Draft answer sent back at searches 4/10 · pages 8/8: more research needed]\n\nIt is 330 m [1]." }];

test("a stored draft reads back as its label and text", () => {
  assert.deepEqual(researchDraft(JSON.stringify(draft)), {
    label: "Draft answer sent back at searches 4/10 · pages 8/8: more research needed",
    text: "It is 330 m [1].",
  });
  assert.equal(researchDraft(JSON.stringify([{ type: "text", text: "[Draft answer sent back at x]\n\nvisible" }])), null, "only hidden text");
  assert.equal(researchDraft(JSON.stringify([{ type: "hidden_text", text: "an attachment" }])), null);
  assert.equal(researchDraft("not json"), null);
});

test("after a reload the draft is a step and the answer the only text", () => {
  const call = (id) => [{ id, callType: "function", function: { name: "smart_search", arguments: "{}" } }];
  const units = groupMessages([
    msg("m1", "user", [{ type: "text", text: "How tall?" }]),
    msg("m2", "assistant", [], { toolCalls: JSON.stringify(call("a")) }),
    msg("m3", "tool", [{ type: "text", text: "{}" }], { toolCallId: "a" }),
    msg("m4", "assistant", draft),
    msg("m5", "assistant", [], { toolCalls: JSON.stringify(call("b")) }),
    msg("m6", "tool", [{ type: "text", text: "{}" }], { toolCallId: "b" }),
    msg("m7", "assistant", [{ type: "text", text: "It is 330 m today [1]." }]),
  ], undefined);
  const bot = units.find((u) => u.type === "bot");
  const texts = bot.blocks.filter((b) => b.kind === "text").map((b) => b.text);
  assert.deepEqual(texts, ["It is 330 m today [1]."]);
  const steps = bot.blocks.filter((b) => b.kind === "step").map((b) => b.step);
  assert.equal(steps.length, 3, "search, draft, search: one run of steps");
  assert.equal(steps[1].label, "Draft answer sent back at searches 4/10 · pages 8/8: more research needed");
  assert.equal(steps[1].text, "It is 330 m [1].");
});

test("a draft the run will send back streams as a step under the key its fold keeps", () => {
  const live = { messageId: "m4", content: "It is 330", reasoning: "", phase: "answering", pendingTools: [], runningTool: null, startedAt: 0, firstTokenAt: 1, draft: true };
  const head = [msg("m1", "user", [{ type: "text", text: "How tall?" }])];
  const bot = (u) => u.find((x) => x.type === "bot");
  const streaming = bot(groupMessages(head, live));
  assert.deepEqual(streaming.blocks.filter((b) => b.kind === "text"), [], "no answer text while it streams");
  const step = streaming.blocks.find((b) => b.kind === "step").step;
  assert.equal(step.text, "It is 330");
  assert.equal(step.streaming, true);
  const saved = bot(groupMessages([...head, msg("m4", "assistant", draft)], undefined));
  assert.equal(saved.blocks.find((b) => b.kind === "step").step.key, step.key, "same key once stored");
  // An ordinary step still streams as text.
  assert.equal(bot(groupMessages(head, { ...live, draft: false })).blocks[0].kind, "text");
});
