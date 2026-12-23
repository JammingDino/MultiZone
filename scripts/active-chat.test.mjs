import test from "node:test";
import assert from "node:assert/strict";
import { activeChat } from "../src/lib/tabLayout.ts";

const g = (id, tab) => ({ kind: "group", id, tabs: [tab], active: tab });
const layout = (focused, ...tabs) => ({ focused, root: { kind: "split", id: "s", dir: "row", sizes: tabs.map(() => 1 / tabs.length), children: tabs.map((t, i) => g(`g${i}`, t)) } });

test("with a board in focus and a chat beside it, the side panes are about that chat (T220)", () => {
  assert.equal(activeChat(layout("g0", "board:b", "chat:a", "@ws:files"), null), "a");
  assert.equal(activeChat(layout("g0", "board:b", "chat:a"), "kept"), "kept");
  assert.equal(activeChat(layout("g1", "board:b", "chat:a"), "kept"), "a");
  assert.equal(activeChat(layout("g0", "@home", "chat:a"), "kept"), null); // the new-chat screen is about no chat
});
