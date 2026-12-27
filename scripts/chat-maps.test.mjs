// pruneChatMaps: a deleted chat's cached state leaves every *ByChat map.
import test from "node:test";
import assert from "node:assert/strict";
import { helperAsks, keepUnchangedMaps, pruneChatMaps } from "../src/lib/chatMaps.ts";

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

test("chats read long ago and shown nowhere let go of what opening them reads again", async () => {
  const { chatsToForget, REREAD_ON_OPEN } = await import("../src/lib/chatMaps.ts");
  const s = { messagesByChat: { open: [], plan: [], recent: [], live: [], asking: [], old: [] }, checkpointsByChat: { old: [] }, tagsByChat: { old: [] },
    streamingByChat: { live: {} }, perspectiveStreamsByChat: {}, pendingApprovalByChat: {}, questionsByChat: { asking: [{}] } };
  const gone = chatsToForget(s, ["chat:open", "plan:plan", "@home"], ["recent"]);
  assert.deepEqual([...gone], ["old"]);
  assert.deepEqual(pruneChatMaps(s, gone, REREAD_ON_OPEN), { messagesByChat: { open: [], plan: [], recent: [], live: [], asking: [] }, checkpointsByChat: {} }, "its tags stay");
});

test("chats kept ready fit in the limit, but the last few always stay", async () => {
  const { keepWithin } = await import("../src/lib/chatMaps.ts");
  const maps = (sizes) => ({ messagesByChat: Object.fromEntries(Object.entries(sizes).map(([id, n]) => [id, [{ content: "x".repeat(n) }]])), checkpointsByChat: {}, turnChangesByChat: {}, reviewsByChat: {}, rewindByChat: {} });
  assert.deepEqual(keepWithin(maps({ a: 900, b: 900, c: 900, d: 10, e: 10 }), ["a", "b", "c", "d", "e"], 1000), ["a", "b", "c"], "three big ones stay, nothing beside them");
  assert.deepEqual(keepWithin(maps({ a: 10, b: 10, c: 10, d: 900, e: 10 }), ["a", "b", "c", "d", "e"], 500), ["a", "b", "c", "e"], "a big one goes, the small ones around it stay");
  assert.deepEqual(keepWithin({ ...maps({ a: 1, b: 1, c: 1 }), messagesByChat: { d: [{ content: "—".repeat(300) }] } }, ["a", "b", "c", "d"], 500), ["a", "b", "c"], "two bytes a letter");
});

test("a chat that is merely missing from a stale list is left alone", () => {
  assert.deepEqual(pruneChatMaps(state, new Set()), {});
  assert.deepEqual(pruneChatMaps(state, new Set(["never-cached"])), {});
});

test("an approval waiting in the queue gets its chat's card, once, beside the cards it has", async () => {
  const { adoptQueuedApprovals } = await import("../src/lib/chatMaps.ts");
  const q = (chatId, zoneId, tool = "bash") => ({ chatId, zoneId, tool, arguments: "{}", diff: null, requestedAt: 5 });
  const held = { a: [{ index: 2, name: "write", arguments: "{}", diff: null, zoneId: undefined, requestedAt: 5 }] };
  assert.equal(adoptQueuedApprovals(held, [q("a", null)]), null, "the primary's card is there already");
  const next = adoptQueuedApprovals(held, [q("a", "z2"), q("b", null), q("b", null)]);
  assert.deepEqual(next.a.map((p) => p.zoneId), [undefined, "z2"], "a perspective's call beside the primary's");
  assert.deepEqual(next.b, [{ index: -1, name: "bash", arguments: "{}", diff: null, zoneId: undefined, requestedAt: 5 }], "once, not per queue row");
  const after = adoptQueuedApprovals(held, [{ ...q("a", null, "edit"), requestedAt: 6 }]);
  assert.deepEqual(after.a.map((p) => p.name), ["edit"], "a later call takes the place of the one before it");
  assert.equal(adoptQueuedApprovals(after, [q("a", null)]), null, "a list read before it does not put the old one back");
  assert.equal(held.a.length, 1, "the held map is not changed in place");
  // Answered or expired: the queue card goes; the stream's card is its events' to drop.
  const later = adoptQueuedApprovals(next, []);
  assert.deepEqual(later.b, []);
  assert.deepEqual(later.a.map((p) => p.zoneId), [undefined]);
  assert.equal(adoptQueuedApprovals(later, []), null, "nothing to change");
  const live = { a: [{ index: 0, name: "bash", arguments: "{}", diff: null, requestedAt: 9 }] };
  assert.equal(adoptQueuedApprovals(live, [], {}), null, "one that came while the list was on its way stays");
  assert.deepEqual(adoptQueuedApprovals(live, [], live), { a: [] }, "one the computer no longer waits for goes");
});

test("keepUnchangedMaps: a token keeps the identity of every map it did not change", () => {
  const msgs = [{ id: "m" }];
  const state = { messagesByChat: { a: msgs }, pendingApprovalByChat: {}, streamingByChat: { a: { content: "hi" } } };
  const patch = { messagesByChat: { ...state.messagesByChat }, pendingApprovalByChat: { ...state.pendingApprovalByChat }, streamingByChat: { a: { content: "hi there" } } };
  delete patch.pendingApprovalByChat.a; // a no-op delete still leaves the same entries
  const out = keepUnchangedMaps(state, patch);
  assert.equal(out.messagesByChat, state.messagesByChat);
  assert.equal(out.pendingApprovalByChat, state.pendingApprovalByChat);
  assert.equal(out.streamingByChat, patch.streamingByChat);
  // An added, removed or replaced entry is a change.
  assert.equal(keepUnchangedMaps(state, { messagesByChat: { a: msgs, b: [] } }).messagesByChat.b.length, 0);
  assert.deepEqual(keepUnchangedMaps(state, { messagesByChat: {} }).messagesByChat, {});
  assert.notEqual(keepUnchangedMaps(state, { messagesByChat: { a: [...msgs] } }).messagesByChat, state.messagesByChat);
  const holes = { m: { a: undefined } };
  assert.notEqual(keepUnchangedMaps(holes, { m: { b: undefined } }).m, holes.m);
});

test("a lead waits for its sub-agent's yes, not for a branch's", () => {
  const chats = [{ id: "lead" }, { id: "sub", parentChatId: "lead", initiatedByZoneId: "z" }, { id: "deeper", parentChatId: "sub", initiatedByZoneId: "z" }, { id: "branch", parentChatId: "lead" }];
  assert.ok(helperAsks(chats, { sub: [1] }, "lead") && helperAsks(chats, { deeper: [1] }, "lead"));
  assert.ok(!helperAsks(chats, { branch: [1], sub: [] }, "lead") && !helperAsks(chats, { lead: [1] }, "lead"));
});
