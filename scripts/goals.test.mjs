// Goals (docs/GOALS.md): the review page's day groups and the goal tab's ids.
import test from "node:test";
import assert from "node:assert/strict";
import { cardsByDay, cardOpen } from "../src/lib/goals.ts";
import { GOALS_TAB, goalOf, goalTab, isFileTab, isTabId } from "../src/lib/tabLayout.ts";
import { kindOf } from "../src/lib/trellisLayout.ts";

const card = (id, createdAt, extra = {}) => ({ id, createdAt, kind: "item", answeredAt: null, ...extra });

test("cards group by day, newest day and card first", () => {
  const now = new Date(2026, 11, 12, 15, 0).getTime();
  const h = 3_600_000;
  const groups = cardsByDay([card("a", now - 30 * h), card("b", now - h), card("c", now - 2 * h), card("d", now - 80 * h)], now);
  assert.deepEqual(groups.map((g) => g.label).slice(0, 2), ["Today", "Yesterday"]);
  assert.deepEqual(groups[0].cards.map((c) => c.id), ["b", "c"]);
  assert.equal(groups.length, 3);
});

test("only unanswered item and question cards wait for the user", () => {
  assert.equal(cardOpen(card("a", 0)), true);
  assert.equal(cardOpen(card("a", 0, { kind: "question" })), true);
  assert.equal(cardOpen(card("a", 0, { answeredAt: 5 })), false);
  assert.equal(cardOpen(card("a", 0, { kind: "checkin" })), false);
});

test("a goal tab is a tab of its own kind, not a file", () => {
  assert.equal(goalOf(goalTab("g1")), "g1");
  assert.equal(goalOf(GOALS_TAB), "all");
  assert.equal(goalOf("goal:"), null);
  assert.equal(isTabId(goalTab("g1")), true);
  assert.equal(isFileTab(goalTab("g1")), false);
  assert.equal(kindOf(goalTab("g1")), "goal");
});
