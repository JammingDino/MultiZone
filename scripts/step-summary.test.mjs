// The run summary (src/lib/stepSummary.ts): an edit refused as a conflict and
// then redone on the same file is not a failed step.

import test from "node:test";
import assert from "node:assert/strict";
import { askLabel, heldSteps, summarizeRun, redoneKeys, resultStatus, setupIssueWords, runningWords, stepLabel, analyzeToolStep } from "../src/lib/stepSummary.ts";

let n = 0;
const step = (name, args, result) => ({
  kind: "tool",
  key: `k${++n}`,
  messageId: "m",
  toolCall: { id: `c${n}`, type: "function", function: { name, arguments: JSON.stringify(args) } },
  toolResult: { content: JSON.stringify(result) },
  pending: false,
});
const conflict = (path) =>
  step("edit", { path, old_text: "a", new_text: "b" }, { error: "changed", error_kind: "conflict", path });
const ok = (name, args) => step(name, args, { ok: true });

test("a conflict redone on the same file does not count as failed", () => {
  const s = summarizeRun([
    ok("read", { path: "src/a.ts" }),
    conflict("src/a.ts"),
    ok("edit", { path: "src/a.ts", old_text: "a", new_text: "c" }),
  ]);
  assert.equal(s.errors, 0);
  assert.equal(s.warnings, 0);
});

test("a redo inside a multi-file edit counts", () => {
  const s = summarizeRun([
    conflict("src/a.ts"),
    ok("edit", { path: "src/b.ts", edits: [{ path: "src/a.ts", old_text: "a", new_text: "c" }] }),
  ]);
  assert.equal(s.errors, 0);
});

test("a conflict never redone, or redone on another file, still fails", () => {
  assert.equal(summarizeRun([conflict("src/a.ts"), ok("read", { path: "src/a.ts" })]).errors, 1);
  assert.equal(summarizeRun([conflict("src/a.ts"), ok("edit", { path: "src/b.ts" })]).errors, 1);
  assert.equal(summarizeRun([ok("edit", { path: "src/a.ts" }), conflict("src/a.ts")]).errors, 1);
});

test("other refusals are still failures even when redone", () => {
  const syntax = step("edit", { path: "src/a.ts" }, { error: "bad", error_kind: "syntax" });
  assert.equal(summarizeRun([syntax, ok("edit", { path: "src/a.ts" })]).errors, 1);
});

test("the step cards are told which refusal was redone, and only that one", () => {
  const steps = [conflict("src/a.ts"), conflict("src/b.ts"), ok("edit", { path: "src/a.ts" })];
  assert.deepEqual([...redoneKeys(steps)], [steps[0].key]);
});

test("a call the user's Stop ended is stopped, not failed", () => {
  const stoppedCall = step("compete", { n: 2 }, { error: "The compete run was stopped before it was ranked", error_kind: "stopped" });
  const s = summarizeRun([stoppedCall]);
  assert.deepEqual([s.errors, s.warnings, s.stopped], [0, 0, 1]);
  assert.equal(summarizeRun([stoppedCall, step("edit", { path: "a" }, { error: "bad" })]).errors, 1, "a real failure beside it still counts");
});

test("the trace export reads a Stop as stopped, a declined approval as declined, other errors as failed", () => {
  assert.equal(resultStatus({ error: "Stopped by the user", error_kind: "stopped" }), "stopped");
  assert.equal(resultStatus({ error: "no", error_kind: "denied" }), "declined");
  assert.equal(resultStatus({ error: "boom" }), "error");
  assert.equal(resultStatus({ output: "ok" }), "ok");
  assert.equal(resultStatus(null), "ok");
});

test("a change the app refused has failed; a call that only loaded its tool and was made again has not", () => {
  const refused = step("app_control", { path: "/api/x" }, { status: 400, ok: false, result: { error: "Only a person can raise it" } });
  const loaded = step("app_control", { path: "/api/x" }, { error: "loaded now: call it again", error_kind: "loaded" });
  const done = step("app_control", { path: "/api/x" }, { status: 200, ok: true, result: {} });
  assert.equal(summarizeRun([refused]).errors, 1);
  assert.equal(resultStatus({ status: 400, ok: false }, "app_control"), "error");
  assert.equal(summarizeRun([loaded, done]).errors, 0);
  assert.equal(summarizeRun([loaded]).errors, 1);
  assert.equal(summarizeRun([ok("read", {}), step("http_request", {}, { status: 404, ok: false })]).errors, 0, "a page that isn't there is an answer");
});

test("a step you said no to counts as declined, not as one that needs setup", () => {
  const no = step("bash", { command: "ls" }, { error: "Tool execution denied by user.", error_kind: "denied" });
  const setup = step("bash", { command: "ls" }, { error: "no shell", error_kind: "environment" });
  const a = summarizeRun([ok("read", { path: "a" }), no]);
  assert.deepEqual([a.errors, a.warnings, a.declined], [0, 1, 1]);
  const b = summarizeRun([no, setup]);
  assert.deepEqual([b.warnings, b.declined], [2, 1]);
});

test("a step that was declined, or waited for nobody, is not told as a computer that needs setting up", () => {
  for (const [kind, msg] of [["denied", "Tool execution denied by user."], ["denied", "~/.aws was not opened"], ["unanswered", "Do not call it again"], ["timeout", "Stopped after 60 s"]])
    assert.doesNotMatch(Object.values(setupIssueWords(kind, msg)).join(" "), /setting up|do not call/i);
  assert.equal(setupIssueWords("denied", "Tool execution denied by user.").title, "You declined this");
  assert.match(setupIssueWords("denied", "~/.aws was not opened").text, /~\/\.aws/);
  assert.equal(setupIssueWords("environment", "x", undefined, "Python").title, "Python isn't installed on your computer");
});

test("a running step says what it is doing, not the tool's internal name", () => {
  assert.equal(runningWords("write_file"), "Writing file…");
  assert.equal(runningWords("bash"), "Running command…");
  assert.equal(runningWords("mcp__3f9a01bc__write"), "Running “Write”…");
});

test("a question still open isn't repeated cut off above itself", () => {
  const ask = step("ask_user", { question: "Which finish should the shed paint have?" }, "Matt");
  assert.match(stepLabel(ask), / · Which finish/);
  assert.equal(stepLabel({ ...ask, toolResult: undefined }), "Asking a question");
});

test("a call that waits for approval is not said to run, nor are those after it", () => {
  const open = (name, args) => ({ ...step(name, args), toolResult: null });
  const steps = [ok("read", { path: "a.md" }), open("bash", { command: "echo hello" }), open("write", { path: "b.md" })];
  const held = heldSteps(steps, { name: "bash" });
  assert.equal(held.waits, steps[1].key);
  assert.deepEqual([...held.later], [steps[2].key]);
  assert.deepEqual(heldSteps(steps, undefined), { waits: null, later: new Set() });
  assert.equal(heldSteps(steps, { name: "write" }).waits, null, "another's call");
  const cut = { ...open("bash", { command: "echo cut off" }), messageId: "earlier" };
  assert.equal(heldSteps([cut, ...steps], { name: "bash" }).waits, steps[1].key, "one a crash cut off is not the one that asks");
  assert.equal(summarizeRun([cut, ...steps]).current, steps[1]);
  assert.equal(askLabel("Wants", "bash", JSON.stringify({ command: "echo \u202Ehello\nls" }), []), "Wants to run this command · echo <U+202E>hello …");
  assert.equal(askLabel("Wants", "bash", JSON.stringify({ command: "echo hello" }), []), "Wants to run this command · echo hello");
  assert.equal(askLabel("Wanted", "write", JSON.stringify({ path: "docs/notes.md" }), []), "Wanted to write “notes.md”");
  assert.equal(summarizeRun(steps).current, steps[1], "calls run in order: the first without an answer is the one on now");
});

test("a sub-agent whose turn failed is a failed step, one the user stopped a stopped one", () => {
  const at = (name, body) => analyzeToolStep({ toolCall: { id: "1", function: { name, arguments: "{}" } }, toolResult: { content: JSON.stringify([{ type: "text", text: JSON.stringify(body) }]) } }).status;
  assert.equal(at("spawn_subagent", { status: "failed", failed: "x" }), "error");
  assert.equal(at("spawn_subagent", { status: "stopped", stopped: "The turn failed: 401" }), "error", "stored before 0.23.15");
  assert.equal(at("spawn_subagent", { status: "stopped", stopped: "It was stopped before it finished" }), "stopped");
  assert.equal(at("collect_subagents", { status: "ok", collected: [{ status: "ok" }, { status: "failed", error: "e" }] }), "error");
  assert.equal(at("spawn_subagent", { status: "ok" }), "done");
});

test("a call Stop came before is not said to have run", async () => {
  const { askLabel, analyzeToolStep, neverRan } = await import("../src/lib/stepSummary.ts");
  const step = (result) => ({ kind: "tool", key: "k", toolCall: { id: "1", function: { name: "bash", arguments: '{"command":"echo hello"}' } }, toolResult: { content: JSON.stringify([{ type: "text", text: JSON.stringify(result) }]) } });
  const waited = step({ error: "…nothing ran.", error_kind: "stopped", ran: false });
  assert.equal(neverRan(analyzeToolStep(waited)), true);
  assert.equal(neverRan(analyzeToolStep(step({ error: "ended early", error_kind: "stopped" }))), false);
  assert.match(askLabel("Wanted", "bash", '{"command":"echo hello"}', []), /^Wanted to .*echo hello/);
});
