// A reload mid-step (4 Dec review): the window joins the running turn so the live status line shows for that step.
import test from "node:test";
import assert from "node:assert/strict";
import { endedInGap, joinsFromTurnState, joinsStep, seededTurn, sleptThrough } from "../src/lib/joinTurn.ts";

test("a mid-step event joins the turn; turn boundaries and side events don't", () => {
  for (const t of ["token", "thinking_token", "tool_call_start", "tool_call_executing", "tool_call_result"]) assert.ok(joinsStep(t), t);
  for (const t of ["done", "cancelled", "error", "assistant_start", "usage", "routing"]) assert.ok(!joinsStep(t), t);
});

test("a running turn-state joins, unless the window is live already or saw the turn end after asking", () => {
  assert.ok(joinsFromTurnState(true, false, undefined, 100));
  assert.ok(joinsFromTurnState(true, false, 50, 100), "an earlier turn ended before the ask");
  assert.ok(!joinsFromTurnState(false, false, undefined, 100), "not running");
  assert.ok(!joinsFromTurnState(true, true, undefined, 100), "already live");
  assert.ok(!joinsFromTurnState(true, false, 150, 100), "ended after the ask: the answer is stale");
});

test("a joined turn takes its time and words from the computer", () => {
  const turn = { startedAt: 90_000, firstTokenAt: 90_000, contentChars: 4, reasoningChars: 2, toolCallChars: 1, toolMs: 7, approvalMs: 0, prefillMs: 0, toolStartedAt: 99_000, approvalStartedAt: null, prefillStartedAt: null };
  const s = seededTurn(turn, { zoneId: null, ageMs: 40_000, waitMs: 500, idleMs: 3000, chars: 8000 }, 100_000);
  assert.equal(s.firstTokenAt, 60_000);
  assert.equal(s.startedAt, 59_500);
  assert.equal(s.contentChars + s.reasoningChars + s.toolCallChars, 8000);
  assert.equal(s.prefillMs, 2000); // the running tool's second is counted by its own start
  assert.equal(s.toolMs, 0);
});

test("after a lost link a side column still at work stays, though its last saved words answer an earlier question", () => {
  assert.ok(!endedInGap({ running: true, lanes: ["b"] }, "b", true));
  assert.ok(endedInGap({ running: true, lanes: ["c"] }, "b", true), "its answer came in the gap");
  assert.ok(endedInGap({ running: true }, "b", true), "an older version doesn't say");
  assert.ok(!endedInGap({ running: true, lanes: [] }, "b", false), "it may have begun since");
  assert.ok(endedInGap({ running: false, lanes: [] }, "b", false));
});

test("a night asleep is left out of a turn's clocks, and out of nothing else", () => {
  const night = 8 * 3600_000, turn = { startedAt: 1000, firstTokenAt: null, toolStartedAt: 3000, contentChars: 4, toolMs: 7 };
  assert.deepEqual(sleptThrough({ a: turn }, night), { a: { ...turn, startedAt: 1000 + night, toolStartedAt: 3000 + night } });
});
