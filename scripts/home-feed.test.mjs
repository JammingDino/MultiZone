// The home screen's list (docs/designs/home-screen.md): what counts as waiting for you, what is left out, locked chats.
import test from "node:test";
import assert from "node:assert/strict";
import { dayLog, homeRows, stoppedAs, planWaits, pickRows, relTime, rowsFor, tryRows } from "../src/lib/homeFeed.ts";

const chat = (id, updatedAt, extra = {}) => ({ id, title: `Chat ${id}`, zoneId: null, projectId: null, initiatedByZoneId: null, updatedAt, ...extra });
const base = (extra = {}) => ({
  chats: [], homeChats: [], locked: () => false, approvals: {}, questions: {}, stopped: {}, goals: [], boards: [],
  projectName: (id) => (id === "p" ? "Weather station" : undefined), lastLines: true, ...extra,
});

test("approvals, questions, stopped runs and goal cards wait for you; the rest is newest first", () => {
  const chats = [chat("a", 10), chat("b", 20), chat("c", 30), chat("d", 40), chat("e", 50)];
  const { needs, rest } = homeRows(base({
    chats,
    homeChats: chats.map((c) => ({ id: c.id, line: `line ${c.id}`, at: c.updatedAt })),
    approvals: { a: ["run bash"] }, questions: { b: "Every reading?" }, stopped: { c: "closed" },
    goals: [{ id: "g", title: "Firmware", status: "running", itemsTotal: 5, itemsMerged: 3, openCards: 2, updatedAt: 5, leadChatId: "e", boardId: null, kind: "code" }],
  }));
  assert.deepEqual(needs.map((r) => [r.id, r.need.what, r.need.action]), [["c", "stopped", "Resume"], ["b", "question", "Answer"], ["a", "approval", "Review"], ["g", "review", "Review"]]);
  assert.equal(needs[1].need.text, "Asks: Every reading?");
  assert.equal(needs[2].need.text, "Wants to run bash");
  // The goal's own lead chat is the goal's row, not a chat of its own.
  assert.deepEqual(rest.map((r) => r.id), ["d"]);
  assert.equal(rest[0].detail, "line d");
});

test("an automation's run is one row by its own name: asking is a need, failed is news", () => {
  const { needs, rest } = homeRows(base({
    chats: [chat("w", 3), chat("f", 2), chat("l", 1)], homeChats: ["w", "f", "l"].map((id, i) => ({ id, line: "the prompt", at: 3 - i })), locked: (id) => id === "l",
    runs: [
      { runId: "1", triggerId: "t", name: "Notice", at: 3, chatId: "w", what: "waiting", text: "Asks: Send it?" },
      { runId: "2", triggerId: "u", name: "Site", at: 2, chatId: "f", what: "failed", text: "Last run failed: x" },
      { runId: "3", triggerId: "v", name: "Private", at: 1, chatId: "l", what: "failed", text: "Last run failed: secret" },
    ],
  }));
  assert.deepEqual(needs.map((r) => [r.title, r.need.text, r.need.action, r.chatId]), [["Notice", "Asks: Send it?", "Answer", "w"]]);
  assert.deepEqual(rest.map((r) => [r.kind, r.title, r.detail]), [["automation", "Site", "Last run failed: x"], ["automation", "Private", "Last run failed"]]);
});

test("locked chats show a name at most: no line, no question", () => {
  const { needs, rest } = homeRows(base({
    chats: [chat("l", 9), chat("q", 8)], homeChats: [{ id: "l", line: "secret", at: 9 }, { id: "q", line: "secret too", at: 8 }],
    locked: (id) => id === "l" || id === "q", questions: { q: "What is the password?" },
  }));
  assert.equal(rest[0].detail, null);
  assert.equal(needs[0].need.text, "Asks you something");
  const waits = homeRows(base({ chats: [chat("l", 9)], locked: () => true, approvals: { l: ["let this chat use “/secret”"] } })).needs[0];
  assert.equal(waits.need.text, "Waiting for your approval");
  assert.equal(needs[0].detail, null);
});

test("names only shows the project instead of the line", () => {
  const { rest } = homeRows(base({ chats: [chat("a", 1, { projectId: "p" })], homeChats: [{ id: "a", line: "hello", at: 1 }], lastLines: false }));
  assert.equal(rest[0].detail, "Weather station");
});

test("sub-agents, empty untitled boards and a goal's board are left out", () => {
  const { rest } = homeRows(base({
    chats: [chat("s", 5, { initiatedByZoneId: "z" })], homeChats: [{ id: "s", line: "x", at: 5 }],
    boards: [
      { id: "u", title: "Untitled board", projectId: null, createdAt: 1, updatedAt: 1 },
      { id: "papered", title: "Untitled board", projectId: null, createdAt: 1, updatedAt: 8, drawnAt: 1 }, // only its paper changed (T285)
      { id: "drawn", title: "Untitled board", projectId: null, createdAt: 1, updatedAt: 9 },
      { id: "n", title: "Site meeting", projectId: "p", createdAt: 1, updatedAt: 20, drawnAt: 3, notebookId: "nb" },
      { id: "gb", title: "Goal board", projectId: null, createdAt: 1, updatedAt: 4 },
    ],
    goals: [{ id: "g", title: "G", status: "done", itemsTotal: 0, itemsMerged: 0, openCards: 0, updatedAt: 2, leadChatId: null, boardId: "gb", kind: "general" }],
  }));
  assert.deepEqual(rest.map((r) => [r.id, r.kind]), [["drawn", "board"], ["n", "notebook"], ["g", "goal"]]);
  assert.equal(rest[1].detail, "Board with a notebook, in Weather station");
  assert.equal(rest[2].detail, "Nothing finished");
});

test("three that need you go first, then the newest, to the limit", () => {
  const r = (id, at, need) => ({ key: id, kind: "chat", id, title: id, detail: null, at, ...(need && { need: { what: "question", text: "", action: "Answer" } }) });
  const picked = pickRows({ needs: [r("n1", 9, 1), r("n2", 8, 1), r("n3", 7, 1), r("n4", 1, 1)], rest: [r("a", 100), r("b", 50), r("c", 0)] }, 6);
  assert.deepEqual(picked.map((x) => x.id), ["n1", "n2", "n3", "a", "b", "n4"]);
  assert.equal(pickRows({ needs: [r("n1", 9, 1)], rest: [r("a", 1), r("b", 0)] }, 2).length, 2);
});

test("rows fit the pane unless set", () => {
  assert.equal(rowsFor(500, 0), 3);
  assert.equal(rowsFor(630, 0), 5);
  assert.equal(rowsFor(700, 0), 6);
  assert.equal(rowsFor(1400, 0), 8);
  assert.equal(rowsFor(500, 10), 10);
});

test("try rows fill the free rows, unused kinds first, and give way to your own work", () => {
  assert.deepEqual(tryRows([], false, 6), ["side", "file", "research", "board", "meeting", "goal"]);
  const board = { kind: "board" };
  assert.deepEqual(tryRows([board], false, 6, true), ["file", "research", "meeting", "goal", "side", "board"]);
  assert.deepEqual(tryRows([board, board, board, board, board], false, 1), []);
  assert.deepEqual(tryRows([board, board], true, 2), ["side", "file"]);
});

test("relative times read plainly", () => {
  const now = new Date(2026, 11, 18, 15, 0).getTime();
  assert.equal(relTime(now - 20_000, now), "Now");
  assert.equal(relTime(now - 12 * 60_000, now), "12 min");
  assert.equal(relTime(now - 3 * 3_600_000, now), "3 h");
  assert.equal(relTime(now - 20 * 3_600_000, now), "Yesterday");
});

test("the day so far groups by day, newest first, and keeps open cards", () => {
  const now = new Date(2026, 11, 18, 15, 0).getTime();
  const h = 3_600_000;
  const row = (id, at) => ({ key: id, kind: "chat", id, title: id, detail: null, at });
  const card = (id, at, open) => ({ id, at, goalId: "g", goalTitle: "G", kind: "question", title: "t", question: "q?", open });
  const groups = dayLog([row("a", now - h), row("old", now - 10 * 24 * h)], [card("c1", now - 2 * h, true), card("c2", now - 20 * h, false), card("c3", now - 9 * 24 * h, true)], now);
  assert.deepEqual(groups.slice(0, 2).map((g) => g.label), ["Today", "Yesterday"]);
  assert.deepEqual(groups[0].events.map((e) => e.key), ["a", "card:c1"]);
  assert.ok(groups.flatMap((g) => g.events).some((e) => e.key === "card:c3"), "an open card stays however old");
  assert.ok(!groups.flatMap((g) => g.events).some((e) => e.key === "old"));
});

test("due study cards are a quiet row with the project's name; none due, no row", () => {
  const { needs, rest } = homeRows(base({ study: [{ projectId: "p", due: 5, at: 9 }, { projectId: "q", due: 0, at: 9 }], projectName: () => "Biology" }));
  assert.equal(needs.length, 0);
  assert.deepEqual(rest.map((r) => [r.key, r.title, r.detail]), [["study:p", "5 cards due", "Biology"]]);
});

test("a stopped chat with nothing back offers Try again, not Resume", () => {
  const { needs } = homeRows(base({ chats: [chat("a", 2), chat("b", 1)], stopped: { a: "closed", b: "outage" }, unanswered: new Set(["b"]) }));
  assert.deepEqual(needs.map((r) => r.need.action), ["Resume", "Try again"]);
});

test("a week's check-ins don't push a goal's question out of the day so far, and only the latest is told", () => {
  const now = new Date(2026, 11, 26, 15).getTime(), h = 3_600_000;
  const card = (id, at, kind, open = false) => ({ id, at, goalId: "g", goalTitle: "G", kind, title: id, question: null, open });
  const cards = [card("asked", now - 60 * h, "question", true), ...Array.from({ length: 30 }, (_, i) => card(`c${i}`, now - i * h, "checkin")), ...Array.from({ length: 20 }, (_, i) => card(`d${i}`, now - i * h, "item", true))];
  const seen = dayLog([], cards, now).flatMap((g) => g.events.map((e) => e.key));
  assert.equal(seen.length, 14);
  assert.ok(seen.includes("card:asked"));
  assert.deepEqual(seen.filter((k) => k.startsWith("card:c")), ["card:c0"]);
});

test("a goal that stands still says why on its row, and a question of its own first", () => {
  const goal = (o) => ({ id: "g", title: "G", status: "running", itemsTotal: 8, itemsMerged: 3, openCards: 0, updatedAt: 5, leadChatId: null, boardId: null, kind: "code", ...o });
  const row = (o) => { const r = homeRows({ chats: [], homeChats: [], locked: () => false, approvals: {}, questions: {}, stopped: {}, goals: [goal(o)], boards: [], projectName: () => undefined }); return r.needs[0]?.need ?? r.rest[0].detail; };
  assert.equal(row({ note: "Waiting: the plan's usage limit is reached. It tries again" }), "Waiting: the plan's usage limit is reached · 3 of 8 merged");
  assert.deepEqual(row({ note: "Waiting for your answer: Blue or red? Everything", openCards: 4, openQuestions: 1 }), { what: "review", text: "Waiting for your answer: Blue or red?", action: "Answer" });
  assert.equal(row({ note: "Waiting: the plan's usage limit is reached. It", openCards: 4, openQuestions: 1 }).text, "1 question for you · Waiting: the plan's usage limit is reached");
  assert.equal(row({ openCards: 4, openQuestions: 1 }).text, "1 question for you, 3 to look over");
  assert.equal(row({ openCards: 4, openQuestions: 0 }).text, "4 to look over");
});

test("a waiting plan needs you, until this window has seen it approved or discarded", () => {
  const c = chat("a", 10, { planWaiting: true });
  assert.equal(planWaits({}, c), true);
  assert.equal(planWaits({ a: null }, c), false, "newer than the chat list");
  assert.equal(planWaits({ b: {} }, chat("b", 1)), true, "filed since the list was read");
  const { needs } = homeRows(base({ chats: [c], plans: ["a"] }));
  assert.deepEqual(needs.map((r) => [r.id, r.need.what, r.need.action]), [["a", "plan", "Review"]]);
});

test("a rate limit is not a model that stopped answering", () => {
  assert.equal(stoppedAs({ reason: "outage", error: "429 Too Many Requests" }), "rate");
  assert.equal(stoppedAs({ reason: "outage", error: "503" }), "outage");
  assert.equal(stoppedAs({ reason: "gave_up", error: "429" }), "gave_up");
});
