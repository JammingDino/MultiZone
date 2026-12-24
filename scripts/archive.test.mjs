import test from "node:test";
import assert from "node:assert/strict";
import { chatsIn, goneChats, liveChats, liveProjects, pickableChats, runsIn } from "../src/lib/archive.ts";

const chat = (id, more = {}) => ({ id, projectId: null, parentChatId: null, archivedAt: null, ...more });
const project = (id, archivedAt = null) => ({ id, archivedAt });
const ids = (l) => l.map((x) => x.id);
const chats = [chat("a"), chat("b", { projectId: "p" }), chat("deep", { parentChatId: "branch" }), chat("branch", { parentChatId: "b" }), chat("c", { projectId: "p", archivedAt: 5 })];

test("an archived project takes its chats and what hangs under them, and gives back exactly what was there (T249)", () => {
  assert.deepEqual([...goneChats(chats, [project("p", 1)])].sort(), ["b", "branch", "c", "deep"]);
  assert.deepEqual(ids(liveChats(chats, [project("p", 1)])), ["a"]);
  assert.deepEqual(ids(liveChats(chats, [project("p")])), ["a", "b", "deep", "branch"]);
});

test("the lists get the same array until something changes", () => {
  const projects = [project("p")], none = [chat("a")];
  assert.equal(liveChats(chats, projects), liveChats(chats, projects));
  assert.equal(liveChats(none, projects), none);
  assert.equal(liveProjects(projects), projects);
});

test("a picker keeps what it already holds", () => {
  assert.ok(ids(pickableChats(chats, [project("p")], "c")).includes("c"));
  assert.deepEqual(ids(liveProjects([project("p", 1), project("q")], "p")), ["p", "q"]);
  assert.deepEqual(ids(liveProjects([project("p", 1), project("q")])), ["q"]);
});

test("a project's page leaves out its archived chats and what hangs under them, and shows every automation that runs in it (T261)", () => {
  const own = [chat("top", { projectId: "p", archivedAt: 5 }), chat("branch", { projectId: "p", parentChatId: "top" }), chat("d", { projectId: "p" }), chat("e")];
  assert.deepEqual(ids(chatsIn("p", own)), ["d"]);
  assert.deepEqual(ids(chatsIn("p", [chat("lead", { projectId: "p" }), chat("sub", { projectId: "p", parentChatId: "lead", initiatedByZoneId: "z" })])), ["lead", "sub"], "counted as the sidebar lists them");
  const its = new Set(["d"]), run = (projectId, chatId) => runsIn({ projectId, chatId }, "p", its);
  assert.deepEqual([run("p"), run(null, "d"), run("q", null), run(null, "e")], [true, true, false, false]);
});
