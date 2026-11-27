// The replay as turns and steps, with run numbers and search (0.22).
import test from "node:test";
import assert from "node:assert/strict";
import { categoryOf, place, runStats, matches, turnSummaries, toolLine } from "../src/lib/replayModel.ts";

const e = (kind, at, label = kind, extra = {}) => ({ id: `${kind}-${at}`, kind, at, label, ...extra });
const run = [
  e("turn_start", 0),
  e("user_message", 10, "You: fix it"),
  e("tool_call", 20),
  e("tool_result", 30, "read_file → ok", { body: "fn main() {}" }),
  e("tool_failed", 40, "shell_exec → failed"),
  e("file_change", 45),
  e("assistant_text", 50, "Done."),
  e("user_message", 60, "You: thanks"),
  e("user_message", 61, "You attached a.png"),
  e("tool_result", 70, "date → ok"),
];

test("each message of yours starts a turn; attachments don't; tool results are numbered steps", () => {
  const p = place(run);
  assert.deepEqual(p.map((x) => x.turn), [0, 1, 1, 1, 1, 1, 1, 2, 2, 2]);
  assert.deepEqual(p.map((x) => x.step), [null, null, null, 1, 2, null, null, null, null, 1]);
});

test("run numbers: duration, turns, calls, problems, files", () => {
  assert.deepEqual(runStats(place(run)), { durationMs: 70, turns: 2, calls: 3, problems: 1, files: 1 });
});

test("per-turn summaries carry their span, calls and problems", () => {
  const t1 = turnSummaries(place(run)).get(1);
  assert.deepEqual(t1, { turn: 1, startAt: 10, endAt: 50, calls: 2, problems: 1 });
});

test("search looks through label, body and detail, ignoring case", () => {
  assert.ok(matches(run[3], "FN MAIN"));
  assert.ok(matches(run[3], ""));
  assert.ok(!matches(run[3], "nothing like it"));
});

test("a failed call counts once although the log and the transcript both record it", () => {
  const twice = [e("user_message", 0, "You: go"), e("tool_error", 5), e("tool_failed", 6, "x → failed"), e("tool_invalid", 7), e("denial", 8)];
  assert.equal(runStats(place(twice)).problems, 2);
  assert.equal(turnSummaries(place(twice)).get(1).problems, 2);
});

test("categories group the many kinds into a few colours", () => {
  assert.equal(categoryOf("tool_invalid"), "problem");
  assert.equal(categoryOf("denial"), "problem");
  assert.equal(categoryOf("plan_edit"), "plan");
  assert.equal(categoryOf("instructions"), "context");
  assert.equal(categoryOf("thinking"), "answer");
  assert.equal(categoryOf("something_new"), "run");
});

test("a tool step reads as one line: name, short args, outcome, short result", () => {
  assert.equal(toolLine("read_file", { path: "src/a.ts" }, "ok", "line one\nline two"), 'read_file (path="src/a.ts") → ok: line one line two');
  assert.equal(toolLine("date", null, "ok", null), "date → ok");
  assert.match(toolLine("x", { a: 1, b: 2, c: 3 }, "ok", ""), /\(a=1, b=2, …\) → ok$/);
});
