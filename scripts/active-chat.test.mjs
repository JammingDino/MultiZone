import test from "node:test";
import assert from "node:assert/strict";
import { activeChat, restoredChat } from "../src/lib/tabLayout.ts";

const g = (id, tab) => ({ kind: "group", id, tabs: [tab], active: tab });
const layout = (focused, ...tabs) => ({ focused, root: { kind: "split", id: "s", dir: "row", sizes: tabs.map(() => 1 / tabs.length), children: tabs.map((t, i) => g(`g${i}`, t)) } });

test("with a board in focus and a chat beside it, the side panes are about that chat (T220)", () => {
  assert.equal(activeChat(layout("g0", "board:b", "chat:a", "@ws:files"), null), "a");
  assert.equal(activeChat(layout("g0", "board:b", "chat:a"), "kept"), "kept");
  assert.equal(activeChat(layout("g1", "board:b", "chat:a"), "kept"), "a");
  assert.equal(activeChat(layout("g0", "@home", "chat:a"), "kept"), null); // the new-chat screen is about no chat
});

test("after a restart, a goal or board in front keeps the chat used last, not the first tab (T251)", () => {
  const two = { focused: "g", root: { kind: "group", id: "g", tabs: ["chat:a", "chat:b", "goal:x"], active: "goal:x" } };
  assert.equal(restoredChat(two, "b"), "b");
  assert.equal(restoredChat(two, "gone"), "a"); // no tab for it any more
  assert.equal(restoredChat(two, null), "a");
  assert.equal(restoredChat({ ...two, root: { ...two.root, active: "chat:a" } }, "b"), "a"); // a chat in front is the one
  assert.equal(restoredChat({ ...two, root: { ...two.root, tabs: [...two.root.tabs, "@home"], active: "@home" } }, "b"), null); // a new chat in front
});
