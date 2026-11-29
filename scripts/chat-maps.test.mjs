// pruneChatMaps: a deleted chat's cached state leaves every *ByChat map.
import test from "node:test";
import assert from "node:assert/strict";
import { pruneChatMaps } from "../src/lib/chatMaps.ts";

const state = {
  chats: [{ id: "a" }],
  messagesByChat: { a: [1], gone: [2, 3] },
  streamingByChat: { gone: { text: "…" } },
  tagsByChat: { a: [] },
  activeChatId: "gone",
  pendingJump: { chatId: "gone" },
  listByChat: ["not", "a", "map"],
};

test("a deleted chat leaves every *ByChat map, and only those maps change", () => {
  const out = pruneChatMaps(state, new Set(["gone"]));
  assert.deepEqual(out, { messagesByChat: { a: [1] }, streamingByChat: {} });
  assert.deepEqual(state.messagesByChat, { a: [1], gone: [2, 3] }, "the input is not mutated");
});

test("a chat that is merely missing from a stale list is left alone", () => {
  assert.deepEqual(pruneChatMaps(state, new Set()), {});
  assert.deepEqual(pruneChatMaps(state, new Set(["never-cached"])), {});
});

test("an approval waiting in the queue gets its chat's card, once, beside the cards it has", async () => {
  const { adoptQueuedApprovals } = await import("../src/lib/chatMaps.ts");
  const q = (chatId, zoneId, tool = "bash") => ({ chatId, zoneId, tool, arguments: "{}", diff: null });
  const held = { a: [{ index: 2, name: "write", arguments: "{}", diff: null, zoneId: undefined }] };
  assert.equal(adoptQueuedApprovals(held, [q("a", null)]), null, "the primary's card is there already");
  const next = adoptQueuedApprovals(held, [q("a", "z2"), q("b", null), q("b", null)]);
  assert.deepEqual(next.a.map((p) => p.zoneId), [undefined, "z2"], "a perspective's call beside the primary's");
  assert.deepEqual(next.b, [{ index: -1, name: "bash", arguments: "{}", diff: null, zoneId: undefined }], "once, not per queue row");
  assert.equal(held.a.length, 1, "the held map is not changed in place");
  // Answered or expired: the queue card goes; the stream's card is its events' to drop.
  const later = adoptQueuedApprovals(next, []);
  assert.deepEqual(later.b, []);
  assert.deepEqual(later.a.map((p) => p.zoneId), [undefined]);
  assert.equal(adoptQueuedApprovals(later, []), null, "nothing to change");
});
