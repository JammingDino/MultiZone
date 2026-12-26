// Plan review (4 Dec evening review, BU): one approve label everywhere.

import test from "node:test";
import assert from "node:assert/strict";
import { approveLabel, mergeSteps, planCardStatus, previousVersion, stepChanges } from "../src/lib/planReview.ts";

test("one approve label: Approve, or Approve my version once the user has edited the plan", () => {
  assert.equal(approveLabel(false), "Approve");
  assert.equal(approveLabel(true), "Approve my version");
});

const st = (id, step, detail = "") => ({ id, step, detail, files: [] });

test("a revision marks new and changed steps and lists the dropped ones", () => {
  const prev = [st("a", "Add the column"), st("b", "Parse ids", "in the command"), st("c", "Write docs"), st("d", "Ship")];
  const next = [
    st("1", "Add the column"),
    st("2", "Parse ids", "in the store"),
    st("3", "Write the docs page"),
    st("4", "Add a test"),
  ];
  // A reworded step reads as new, its old title as removed: guessing which
  // step became which is how a marker ends up wrong.
  assert.deepEqual(stepChanges(prev, next), { marks: { 2: "changed", 3: "new", 4: "new" }, removed: ["Write docs", "Ship"] });
});

test("an unchanged revision marks nothing; an unrelated plan is not a revision", () => {
  const prev = [st("a", "One"), st("b", "Two")];
  assert.deepEqual(stepChanges(prev, [st("x", " one "), st("y", "Two")]), { marks: {}, removed: [] });
  assert.equal(stepChanges(prev, [st("x", "Something else")]), null);
});

test("a moved step is not changed; an added one in the middle is new", () => {
  const prev = [st("a", "One"), st("b", "Two")];
  assert.deepEqual(stepChanges(prev, [st("x", "Two"), st("n", "New"), st("y", "One")]), { marks: { n: "new" }, removed: [] });
});

test("the previous version is the chat's plan just before, if it was replaced or turned down", () => {
  const p = (id, createdAt, status, extra = {}) => ({ id, chatId: "c", parentPlanId: null, status, createdAt, ...extra });
  const cur = p("cur", 30, "draft");
  assert.equal(previousVersion([p("old", 10, "superseded"), p("mid", 20, "superseded"), cur], cur)?.id, "mid");
  assert.equal(previousVersion([p("sub", 20, "superseded", { parentPlanId: "x" }), cur], cur), null);
  assert.equal(previousVersion(undefined, cur), null);
});

test("a discarded plan ends the chain; an approved one, or one turned down with a reply, is in it", () => {
  const p = (id, createdAt, status) => ({ id, chatId: "c", parentPlanId: null, status, createdAt });
  const cur = p("cur", 30, "draft");
  // Discarded just before: a fresh start, and nothing before the discard counts.
  assert.equal(previousVersion([p("old", 10, "superseded"), p("gone", 20, "discarded"), cur], cur), null);
  assert.equal(previousVersion([p("ran", 20, "done"), cur], cur)?.id, "ran");
  assert.equal(previousVersion([p("no", 20, "rejected"), cur], cur)?.id, "no");
  assert.equal(previousVersion([p("old", 10, "superseded"), p("half", 20, "drafting"), cur], cur)?.id, "old");
});

test("a plan's status says how many steps were skipped", () => {
  assert.deepEqual(planCardStatus("done", 2, 4, 2), { label: "Finished, 2 skipped", live: false });
  assert.deepEqual(planCardStatus("executing", 1, 4, 1), { label: "Running 1/4, 1 skipped", live: true });
  assert.deepEqual(planCardStatus("done", 4, 4), { label: "Finished", live: false });
  assert.equal(planCardStatus("draft", 0, 4, 2).label, "Waiting for you");
});

test("a plan whose turn ended with steps left reads as stopped, paused or stopped (sweep 27)", () => {
  assert.deepEqual(planCardStatus("paused", 0, 3), { label: "Paused at 0/3", live: false });
  assert.deepEqual(planCardStatus("stopped", 1, 3), { label: "Stopped at 1/3", live: false });
});

test("steps with the same title are matched one to one", () => {
  const prev = [st("a", "Run tests"), st("b", "Fix bug"), st("c", "Run tests")];
  // A third "Run tests" is new; the other two match the two there were.
  assert.deepEqual(stepChanges(prev, [st("1", "Run tests"), st("2", "Fix bug"), st("3", "Run tests"), st("4", "Run tests")]), { marks: { 4: "new" }, removed: [] });
  // One of the two dropped: one "Run tests" is listed as removed.
  assert.deepEqual(stepChanges(prev, [st("1", "Run tests"), st("2", "Fix bug")]), { marks: {}, removed: ["Run tests"] });
});

test("a one-step revision and a twenty-step one", () => {
  assert.deepEqual(stepChanges([st("a", "Only")], [st("x", "Only", "now with detail")]), { marks: { x: "changed" }, removed: [] });
  const twenty = Array.from({ length: 20 }, (_, i) => st(`p${i}`, `Step ${i}`));
  const next = twenty.map((s, i) => (i === 7 ? st("n7", "Step 7b") : st(`n${i}`, s.step)));
  assert.deepEqual(stepChanges(twenty, next), { marks: { n7: "new" }, removed: ["Step 7"] });
});

test("a step open here keeps what is typed, and a change made on another screen stays (T381)", () => {
  const was = [st("a", "One"), st("b", "Two"), st("c", "Three")];
  const there = [st("c", "Three"), st("a", "One"), st("b", "Two, changed there"), st("d", "Added there")];
  assert.deepEqual(mergeSteps(was, was, there), there, "only opened here");
  assert.deepEqual(mergeSteps(was, [st("a", "One, typed"), was[1], was[2]], there), [there[0], st("a", "One, typed"), there[2], there[3]]);
  // One step, two fields; a step taken out here; one added here, one taken out there unless it was changed here.
  assert.deepEqual(mergeSteps(was, [st("a", "One", "typed")], [st("a", "One there"), was[1], was[2]]), [st("a", "One there", "typed")]);
  assert.deepEqual(mergeSteps(was, [was[0], st("n", "New"), was[1], was[2]], [was[0], was[2]]).map((s) => s.id), ["a", "n", "c"]);
  assert.deepEqual(mergeSteps(was, [was[0], was[1], st("n", "New"), was[2]], [was[0], was[2]]).map((s) => s.id), ["a", "n", "c"], "the step before it went");
  assert.deepEqual(mergeSteps(was, [st("a", "One, typed"), was[1], was[2]], [was[1], was[2]]).map((s) => s.id), ["a", "b", "c"]);
  // Moved here: this order, with what was added there in its place.
  assert.deepEqual(mergeSteps(was, [was[1], was[0], was[2]], [was[0], st("d", "Added"), was[1], was[2]]).map((s) => s.id), ["b", "a", "d", "c"]);
});
