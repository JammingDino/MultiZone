// A reload mid-step (4 Dec review): the window joins the running turn so the live status line shows for that step.
import test from "node:test";
import assert from "node:assert/strict";
import { joinsFromTurnState, joinsStep } from "../src/lib/joinTurn.ts";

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
