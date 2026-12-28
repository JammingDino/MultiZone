// Goals (docs/GOALS.md): the review page's day groups and the goal tab's ids.
import test from "node:test";
import assert from "node:assert/strict";
import { cardsByDay, cardOpen, estimateText, capWarning, totalNote, fillBlanks, templateHistory, cancelDetail, deleteDetail, plainFailure, goalStatus, readyWord, stuckLine, goalTone, ownModel, startNeeds, weekLines, costText, goalSpent, limitMisses, spentToday, runCost } from "../src/lib/goals.ts";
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

test("estimates read as a range, or say how few there are, or say nothing", () => {
  assert.equal(estimateText({ basis: 4, lowMs: 600_000, highMs: 1_500_000, lowUsd: 0.4, highUsd: 0.7, failShare: 0.25 }), "About 10-25 min, $0.40-0.70. 25% of those failed");
  assert.equal(estimateText({ basis: 1 }), "No estimate yet (1 like it so far)");
  assert.equal(estimateText({ basis: 0 }), null);
  assert.equal(estimateText({ basis: 3, lowMs: 20_000, highMs: 70_000 }), "About 1 min", "never 1-1");
  assert.equal(estimateText({ estimated: 0, of: 3 }), null, "no history at all: nothing shown");
  assert.equal(totalNote({ estimated: 2, of: 3, partial: true }), " (partly estimated: 2 of 3 items)");
});

test("the cap warning only shows when the estimate passes the cap", () => {
  assert.equal(capWarning({ estimated: 2, of: 2, lowUsd: 9, highUsd: 14, overCap: true }, 10), "Likely $9.00-14; your limit is $10. It stops at the limit.");
  assert.equal(capWarning({ estimated: 2, of: 2, lowUsd: 1, highUsd: 2, overCap: false }, 10), null);
  assert.equal(capWarning({ estimated: 2, of: 2, lowUsd: 9, highUsd: 14, overCap: true }, null), null);
});

test("template blanks are filled where a value is given and left where not", () => {
  assert.equal(fillBlanks("Find {{ thing }} for {{who}}", { thing: " desks " }), "Find desks for {{who}}");
  assert.equal(fillBlanks("no blanks", {}), "no blanks");
});

test("a described goal that can't start yet says what is missing", () => {
  const g = { kind: "code", description: "Ship it", folder: "", blanksLeft: [], capBad: false };
  assert.match(startNeeds(g), /git folder/);
  assert.match(startNeeds({ ...g, description: " " }), /what the goal is/);
  assert.equal(startNeeds({ ...g, folder: "/work/app" }), null);
  assert.equal(startNeeds({ ...g, kind: "general" }), null);
  assert.equal(startNeeds({ ...g, kind: "general", blanksLeft: ["city", "month"] }), "Fill in the city first.");
  assert.match(startNeeds({ ...g, kind: "general", capBad: true }), /spending limit/);
});

test("a template's history reads as uses, cost and time, and is empty when unused", () => {
  assert.equal(templateHistory({ uses: 0 }), null);
  assert.equal(templateHistory({ uses: 1 }), "used 1 time");
  assert.equal(templateHistory({ uses: 4, history: { finished: 3, lowUsd: 5.2, highUsd: 7.4, lowMs: 7_200_000, highMs: 10_800_000 } }), "used 4 times, usually $5.20-7.40, 2-3 h");
});

test("cancel and delete say what happens to the work, for each kind of goal (T198)", () => {
  const code = { kind: "code" }, copy = { kind: "general", folderCopy: true }, scratch = { kind: "general" };
  assert.match(cancelDetail(code), /committed on their branches/);
  assert.match(cancelDetail(copy), /copy of your folder is kept/);
  assert.match(cancelDetail(scratch), /files they made are kept/);
  assert.equal(deleteDetail(code, null), "Branches and chats stay. The goal's record goes.");
  assert.match(deleteDetail(copy, 4), /It also deletes 4 changed files that were never applied\./);
  assert.match(deleteDetail(copy, 1), /1 changed file that was never applied/);
  assert.match(deleteDetail(copy, null), /haven't applied go too/);
  assert.match(deleteDetail(scratch, 3), /deletes 3 files in its scratch folders/);
  assert.equal(deleteDetail(copy, 0), "Chats stay. The goal's record goes.");
});

test("a failed turn is told in plain words, and the rest of the card stays", () => {
  const raw = (code, m) => `The worker's turn failed: provider error: chat/completions ${code}: {"error":{"message":"${m}"}}`;
  assert.equal(plainFailure(`${raw("401 Unauthorized", "no")}\n\nIts branch x is kept.`), "The worker's turn failed: The provider rejected your API key.\n\nIts branch x is kept.");
  assert.equal(plainFailure(raw("400 Bad Request", "this model can't read images")), "The worker's turn failed: The provider said “this model can't read images”.");
  assert.equal(plainFailure("The lead's turn failed: spend cap reached It tries again at the next check-in."), "The lead's turn failed: Spend cap reached. It tries again at the next check-in.");
  assert.equal(plainFailure("The worker stopped without changing any files."), "The worker stopped without changing any files.");
});

test("a goal that ended with nothing done does not say Done; waiting cards are said one way", () => {
  assert.equal(goalStatus({ status: "done", itemsMerged: 0 }), "Nothing finished");
  assert.equal(goalStatus({ status: "done", items: [{ status: "failed" }] }), "Nothing finished");
  assert.equal(goalStatus({ status: "done", items: [{ status: "done" }] }), "Done");
  assert.equal(goalStatus({ status: "running", itemsMerged: 0 }), "Running");
  assert.equal(readyWord([card("a", 0), card("b", 0)]), "2 to look over");
  assert.equal(readyWord([card("a", 0)], true), "1 to look over");
  // A question among finished work is said first: it may be what the goal stands still for.
  assert.equal(readyWord([card("a", 0), card("q", 0, { kind: "question" })]), "1 question for you, 1 to look over");
  assert.equal(readyWord([card("a", 0), card("q", 0, { kind: "question" })], true), "1 question");
});

test("why a goal stands still is one line, and nothing while it works or is over", () => {
  assert.equal(stuckLine({ status: "running", note: "Waiting: the model's provider isn't answering. It tries again by itself at 16:21. **Check in now** tries at once." }), "Waiting: the model's provider isn't answering");
  assert.equal(stuckLine({ status: "running", note: "Waiting for your answer: Blue or red? Everything else is done." }), "Waiting for your answer: Blue or red?");
  assert.equal(stuckLine({ status: "capped", note: "Stopped at the spending limit: $0.92 spent of $1.00. Raise the limit" }), "Stopped at the spending limit: $0.92 spent of $1.00");
  assert.equal(stuckLine({ status: "running", note: null }), null);
  assert.equal(stuckLine({ status: "done", note: "3 of 3 items merged." }), null);
});

test("a goal that waits says so, and says when it waits for the user", () => {
  const wait = (kind) => ({ status: "running", waiting: { kind, why: "x", since: null, until: null }, openQuestions: 0 });
  for (const kind of ["retry", "pace", "disk"]) {
    assert.equal(goalStatus(wait(kind)), "Waiting");
    assert.equal(goalTone(wait(kind), 0), "idle");
  }
  assert.equal(goalStatus(wait("you")), "Waiting for you");
  assert.equal(goalTone(wait("you"), 0), "needs");
  // an open question beside another wait: the list, the summary's count and the page's cards agree
  assert.equal(goalStatus({ ...wait("retry"), openQuestions: 1 }), "Waiting for you");
  const card = { kind: "question", answeredAt: null };
  assert.equal(goalStatus({ ...wait("retry"), openQuestions: undefined, cards: [card] }), "Waiting for you");
  // workers still going (spending evenly, a full disk): the count of them stays the board's tone
  assert.equal(goalTone(wait("disk"), 2), "working");
  // an older computer sends no `waiting`
  assert.equal(goalStatus({ status: "running", openQuestions: 3 }), "Running");
  assert.equal(goalStatus({ status: "paused" }), "Paused");
  assert.equal(goalStatus({ ...wait("you"), locked: true }), "Locked");
  assert.equal(goalTone({ status: "done", itemsMerged: 2 }, 0), "finished");
});

test("an item says its model only where it isn't the goal's worker default", () => {
  const goal = { workerModel: "big" };
  assert.equal(ownModel(goal, { model: null }), null);
  assert.equal(ownModel(goal, { model: "big" }), null);
  assert.equal(ownModel(goal, { model: "small" }), "small");
  assert.equal(ownModel(goal, { model: "big", modelUsed: "other" }), "other");
  assert.equal(ownModel({ workerModel: null }, { model: null }), null);
  // the worker zone's model, run by default, is no news either
  assert.equal(ownModel({ workerModel: null }, { model: null, modelUsed: "zone" }, "zone"), null);
});

test("a week leaves out the counts that are nothing", () => {
  const week = { finished: 0, failed: 0, open: 0, goalsDone: 0, spentUsd: 0, activeMs: 0, estimate: { scored: 0 }, fixRounds: 0, hitTryLimit: 0, cardsWaiting: 0 };
  assert.deepEqual(weekLines({ ...week, goalsDone: 1 }), ["1 goal done"]);
  assert.deepEqual(weekLines({ ...week, finished: 2, open: 3 }), ["2 finished, 3 still open"]);
  assert.deepEqual(weekLines(week), ["Nothing finished yet"]); // always a first line: the board's widget drops it
});

test("the week says how the estimates went without seeming to contradict itself", () => {
  const s = { finished: 1, failed: 0, open: 0, goalsDone: 0, cardsWaiting: 0, spentUsd: 0, activeMs: 0, fixRounds: 0, hitTryLimit: 0, priciest: null, estimate: { scored: 1, inRange: 1, timeOverPct: 97 } };
  assert.deepEqual(weekLines(s).slice(1), ["1 of 1 finished within the estimated time range", "On average: 97% over the middle of the range"]); // two lines: a board card cuts a long one
});

test("a cost nobody knows is never shown as nothing", () => {
  const usd = (n) => `$${n.toFixed(2)}`;
  assert.deepEqual([costText(1.2, false, usd), costText(1.2, true, usd), costText(0, true, usd), costText(null, false, usd), costText(undefined, undefined, usd), costText(0, false, usd)], ["$1.20", "$1.20+", "—", "—", "$0.00", "$0.00"]);
  assert.equal(goalSpent({ spentUsd: 0, unpriced: true, capUsd: 5 }, usd), "— of $5.00");
  // An automation says it the same way.
  assert.deepEqual([[0, true, 1], [1.2, true, 2], [0.5, false, 2], [0, true, null], [0, false, null]].map(([spentTodayUsd, unpriced, dailyCapUsd]) => spentToday({ spentTodayUsd, unpriced, dailyCapUsd }, usd)),
    ["— of $1.00 today · unpriced", "$1.20+ of $2.00 today · unpriced", "$0.50 of $2.00 today", "— today", "$0.00 today"]);
  assert.deepEqual([{ costMicros: 0 }, { costMicros: 0, unpriced: true }, { costMicros: 1_200_000, unpriced: true }, { costMicros: 40_000 }].map(runCost), ["", "—", "$1.20+", "$0.04"]);
  assert.equal(limitMisses({ unpriced: true, capUsd: 5 }) + limitMisses({ unpriced: true, capUsd: null }) + limitMisses({ capUsd: 5 }), " · unpriced");
  const week = { finished: 1, failed: 0, open: 0, goalsDone: 0, spentUsd: 0, unpriced: true, activeMs: 600_000, estimate: { scored: 0 }, fixRounds: 0, hitTryLimit: 0, cardsWaiting: 0 };
  assert.deepEqual([weekLines(week)[1], weekLines({ ...week, spentUsd: 2 })[1]], ["10 min of work, not priced", "$2.00+ spent over 10 min of work"]);
  assert.deepEqual([true, false].map((leadUnpriced) => weekLines({ ...week, spentUsd: 2, leadUsd: 1, leadUnpriced })[1]), ["$2.00+ ($1.00+ of it the lead) spent over 10 min of work", "$2.00+ ($1.00 of it the lead) spent over 10 min of work"]);
});
