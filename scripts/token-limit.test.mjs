import test from "node:test";
import assert from "node:assert/strict";
import { limitChat, tokenLimit } from "../src/lib/tokenLimit.ts";

test("a chat's own limit, else its project's, else the app's; 0 counts", () => {
  assert.deepEqual(tokenLimit(null, 5000, 100), { cap: 5000, from: "project" });
  assert.deepEqual(tokenLimit(0, 5000, 100), { cap: 0, from: "chat" });
  assert.deepEqual(tokenLimit(undefined, null, 100), { cap: 100, from: "app" });
});

test("a sub-agent runs under the limit of the chat it works for, a branch under its own", () => {
  const chats = [
    { id: "lead", parentChatId: null, initiatedByZoneId: null }, { id: "sub", parentChatId: "lead", initiatedByZoneId: "z" },
    { id: "deep", parentChatId: "sub", initiatedByZoneId: "z" }, { id: "branch", parentChatId: "lead", initiatedByZoneId: null }, { id: "lost", parentChatId: "gone", initiatedByZoneId: "z" },
  ];
  assert.deepEqual(["deep", "sub", "lead", "branch", "lost", "none"].map((id) => limitChat(chats, id)?.id), ["lead", "lead", "lead", "branch", "lost", undefined]);
});
