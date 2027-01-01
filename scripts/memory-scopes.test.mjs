// Memory Manager: memories grouped by where they live, and where each may move.
import test from "node:test";
import assert from "node:assert/strict";
import { breadcrumb, canBeFiled, groupMemories, moveTargets, topicOptions, treeOf } from "../src/lib/memoryScopes.ts";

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
  // Deleted here, or one that is only on the phone or the computer: true of both.
  assert.equal(moveTargets(mem("z", "project", "gone"), projects, chats).at(-1).label, "Project · not on this device");
});

test("a scope's memories nest under their topics, with counts and stale flags", () => {
  const t = (id, title, parentId = null, updatedAt = 5) => mem(id, "global", null, { title, parentId, updatedAt });
  const rows = [
    t("rel", "Release"),
    t("sig", "Signing", "rel"),
    mem("f1", "global", null, { parentId: "sig", updatedAt: 9 }),
    mem("f2", "global", null, { parentId: "rel" }),
    mem("f3", "global", null, { parentId: "hidden-topic" }),
    t("art", "Art"),
  ];
  const tree = treeOf(rows);
  assert.deepEqual(tree.topics.map((n) => n.topic.title), ["Art", "Release"]);
  assert.deepEqual(tree.facts.map((m) => m.id), ["f3"], "a topic not in the list: shown at the top");
  const rel = tree.topics[1];
  assert.equal(rel.count, 2);
  assert.deepEqual(rel.facts.map((m) => m.id), ["f2"]);
  assert.equal(rel.topics[0].stale, true, "f1 changed after Signing's summary");
  assert.equal(rel.stale, false);
  // A fact moved out of Art or deleted from it after its summary (sweep 32); rewriting the summary clears it.
  assert.equal(treeOf([{ ...rows[5], contentsChangedAt: 7 }]).topics[0].stale, true);
  assert.equal(treeOf([{ ...rows[5], contentsChangedAt: 7, updatedAt: 8 }]).topics[0].stale, false);
  assert.equal(breadcrumb(rows[2], rows), "Release › Signing");
  // Release can't go under itself or Signing; a fact can go under any topic of its scope.
  assert.deepEqual(topicOptions(rows[0], rows).map((o) => o.label), ["Art"]);
  assert.deepEqual(topicOptions(rows[3], rows).map((o) => o.label), ["Art", "Release", "Release › Signing"]);
  // Asked of every row: the same answer as an empty or full list of options, whatever its scope.
  const all = [...rows, mem("p", "project", "p1"), t("only", "Only one in its chat")].map((m) => (m.id === "only" ? { ...m, scope: "chat", scopeId: "a" } : m));
  assert.deepEqual(all.map((m) => canBeFiled(m, all)), all.map((m) => topicOptions(m, all).length > 0));
  assert.equal(canBeFiled(all.find((m) => m.id === "only"), all), false, "not under itself");
  assert.equal(canBeFiled(all.find((m) => m.id === "p"), all), false, "no topics in that project");
});
