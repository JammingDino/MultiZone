// The replay as turns and steps, with run numbers and search (0.22).
import test from "node:test";
import assert from "node:assert/strict";
import { categoryOf, place, runStats, matches, turnSummaries, toolLine, plainLabel, noMarks } from "../src/lib/replayModel.ts";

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
  const twice = [e("user_message", 0, "You: go"), e("tool_error", 5), e("tool_failed", 6, "x → failed"), e("tool_invalid", 7), e("tool_failed", 7, "y → failed"), e("denial", 8)];
  assert.equal(runStats(place(twice)).problems, 3);
  assert.equal(turnSummaries(place(twice)).get(1).problems, 3);
});

test("a logged error with no failed result of its own is a problem", () => {
  const shell = { detail: '{"tool":"shell_exec"}' };
  const lone = [e("user_message", 0, "You: go"), e("tool_error", 5, "failed", shell), e("tool_failed", 6, "x → failed", { tool: { name: "read_file" } })];
  assert.equal(runStats(place(lone)).problems, 2);
  assert.equal(turnSummaries(place(lone)).get(1).problems, 2);
  // One result answers one logged error, not two.
  const two = [e("user_message", 0, "You: go"), e("tool_error", 5, "a", shell), e("tool_error", 7, "b", shell), e("tool_failed", 8, "x → failed", { tool: { name: "shell_exec" } })];
  assert.equal(runStats(place(two)).problems, 2);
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

test("turns an edit removed fold into one muted line, not more of the turn before", async () => {
  const { foldRemoved, REMOVED_KIND } = await import("../src/lib/replayModel.ts");
  const e = (id, at, kind, label, detail) => ({ id, at, kind, label, detail: detail ?? null, turnId: null });
  const entries = [
    e("u1", 100, "user_message", "You: first"),
    e("s1", 101, "turn_start", "Zone started a turn"),
    e("f1", 102, "turn_end", "Turn finished"),
    e("s2", 201, "turn_start", "Zone started a turn"),
    e("f2", 202, "turn_end", "Turn finished"),
    e("s3", 301, "turn_start", "Zone started a turn"),
    e("f3", 302, "turn_end", "Turn finished"),
    e("rm", 400, "messages_removed", "4 messages removed from here", JSON.stringify({ from: 200, count: 4 })),
    e("u2", 401, "user_message", "You: second, edited"),
    e("s4", 402, "turn_start", "Zone started a turn"),
  ];
  const out = foldRemoved(entries);
  assert.deepEqual(out.map((x) => x.id), ["u1", "s1", "f1", "removed:rm", "u2", "s4"]);
  const fold = out[3];
  assert.equal(fold.kind, REMOVED_KIND);
  assert.equal(fold.label, "2 answers removed by an edit");
  assert.equal(fold.at, 201);
  assert.equal(fold.body.split("\n").length, 4);
  // Turn numbering: the fold does not start a turn, the edited message does.
  assert.deepEqual(place(out).map((p) => p.turn), [1, 1, 1, 1, 2, 2]);
  // No removal recorded (an older chat): unchanged. A removal with nothing logged in its range stays as itself.
  assert.deepEqual(foldRemoved(entries.slice(0, 7)), entries.slice(0, 7));
  const lone = [e("rm", 50, "messages_removed", "1 message removed from here", JSON.stringify({ from: 40 }))];
  assert.deepEqual(foldRemoved(lone), lone);
});

test("a line of the log stands where it was logged when the messages' times run ahead of its own", async () => {
  const { foldRemoved, logged } = await import("../src/lib/replayModel.ts");
  const line = (id, createdAt, kind, detail = null) => ({ id, createdAt, kind, label: kind, detail, turnId: null });
  assert.deepEqual(logged(line("s", 5, "turn_start", '{"tool":"ls"}')), { at: 5, loggedAt: 5, detail: '{"tool":"ls"}' });
  assert.deepEqual(logged(line("s", 5, "turn_start")), { at: 5, loggedAt: 5, detail: null });
  assert.deepEqual(logged(line("s", 5, "cancelled", '{"afterMessageAt":900}')), { at: 900.5, loggedAt: 5, detail: null });
  assert.deepEqual(logged(line("s", 5, "turn_error", '{"n":12345678901234567890,"afterMessageAt":900}')), { at: 900.5, loggedAt: 5, detail: '{"n":12345678901234567890}' });
  // Both questions are an hour ahead; the second was removed with its answer, and asked again.
  const of = (l) => ({ id: l.id, kind: l.kind, label: l.label, turnId: null, ...logged(l) });
  const after = (at, extra = {}) => JSON.stringify({ ...extra, afterMessageAt: at });
  const entries = [
    e("user_message", 900), of(line("s1", 5, "turn_start", after(900))),
    of(line("s2", 10, "turn_start", after(910))), of(line("f2", 12, "turn_end", after(911))),
    of(line("rm", 20, "messages_removed", after(900, { from: 910 }))),
    e("user_message", 912), of(line("s3", 25, "turn_start", after(912))),
  ].sort((a, b) => a.at - b.at);
  assert.deepEqual(foldRemoved(entries).map((x) => x.id), ["user_message-900", "s1", "removed:rm", "user_message-912", "s3"]);
});

test("a structured result says only its error; prose stays", () => {
  assert.equal(toolLine("read", null, "ok", '{"content":"1 | pond"}'), "read → ok");
  assert.equal(toolLine("write", null, "failed", '{"error":"Read it first.","error_type":"x"}'), "write → failed: Read it first.");
  assert.equal(toolLine("read", null, "ok", '{"cut short'), "read → ok");
});

test("list lines carry no Markdown marks, and a turn is an answer", () => {
  assert.equal(plainLabel("Ran `read`"), "Ran read");
  assert.equal(plainLabel("Saved **pump.md**"), "Saved pump.md");
  assert.equal(plainLabel("Workshop started a turn"), "Workshop started an answer");
  assert.equal(plainLabel("Turn finished"), "Answer finished");
  for (const said of ["What is 2**3 and 4**5?", "rm **/*.tmp", "f(*a, **kw)", "src/**/a/**"]) assert.equal(noMarks(said), said);
  assert.equal(noMarks("**Note:** run ```ls``` in **a b**, she started a turn"), "Note: run ls in a b, she started a turn");
});
