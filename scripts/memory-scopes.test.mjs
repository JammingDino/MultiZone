// Memory Manager: memories grouped by where they live, and where each may move.
import test from "node:test";
import assert from "node:assert/strict";
import { groupMemories, moveTargets } from "../src/lib/memoryScopes.ts";

const projects = [{ id: "p2", name: "Zeta" }, { id: "p1", name: "Alpha" }];
const chats = [{ id: "a", title: "Login page" }, { id: "b", title: "Billing" }];
const mem = (id, scope, scopeId, extra = {}) => ({ id, scope, scopeId, content: id, createdAt: 1, updatedAt: 1, pinned: false, source: null, ...extra });

test("app first, then projects, then chats, each by name, order kept inside", () => {
  const groups = groupMemories(
    [mem("c1", "chat", "a"), mem("p", "project", "p2"), mem("g2", "global", null), mem("q", "project", "p1"), mem("g1", "global", null)],
    projects,
    chats,
  );
  assert.deepEqual(groups.map((g) => g.label), ["App · every chat", "Project · Alpha", "Project · Zeta", "Chat · Login page"]);
  assert.deepEqual(groups[0].memories.map((m) => m.id), ["g2", "g1"]);
});

test("a memory can move to the app, any project, or its own chat", () => {
  const values = (m) => moveTargets(m, projects, chats).map((t) => t.value);
  assert.deepEqual(values(mem("x", "chat", "a")), ["global:", "project:p2", "project:p1", "chat:a"]);
  // Learnt in chat b and moved to the app: chat b is offered to move it back.
  assert.deepEqual(values(mem("y", "global", null, { originChatId: "b" })), ["global:", "project:p2", "project:p1", "chat:b"]);
  // A deleted origin chat is not offered; a project not in the list still shows as where it is.
  assert.deepEqual(values(mem("z", "project", "gone", { originChatId: "deleted" })), ["global:", "project:p2", "project:p1", "project:gone"]);
});
