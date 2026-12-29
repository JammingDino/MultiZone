import { test } from "node:test";
import assert from "node:assert/strict";
import { heard, cannotResume, keptSteps, turnCards, stoppedAnswers, goOnWords, stoppedCommand, turnEnd, withoutStale, undoSaid } from "../src/lib/errorCards.ts";

const msg = (role, zoneId = null, toolCalls = null) => ({ role, zoneId, toolCalls });
const err = (message, zoneId) => ({ message, at: 1, zoneId });
const stopped = (reason) => ({ reason, error: "429 Rate limit", at: 1 });

test("an outage is one card, live or after a reload", () => {
  for (const errors of [[err("429 Rate limit")], []]) {
    const c = turnCards(errors, stopped("outage"), false);
    assert.equal(c.errors.length, 1);
    assert.equal(c.paused, false);
    assert.equal(c.outage, true);
  }
});

test("a stop or a close keeps the amber card; a side zone's error does not hide an outage", () => {
  assert.equal(turnCards([], stopped("stopped"), false).paused, true);
  assert.equal(turnCards([], stopped("crash"), false).errors.length, 0);
  assert.equal(turnCards([err("500", "z")], stopped("outage"), false).errors.length, 2);
});

test("waiting for the usage limit, only its own card speaks for the chat's answer", () => {
  assert.deepEqual(turnCards([err("429"), err("500", "z")], undefined, true).errors, [err("500", "z")]);
});

test("Resume once something is saved, per lane", () => {
  const said = [msg("user"), msg("assistant", "z", "[{}]"), msg("tool", "z")];
  assert.equal(keptSteps(said), false);
  assert.equal(keptSteps(said, "z"), true);
  assert.equal(keptSteps([msg("assistant"), msg("user")]), false);
});

test("no button where a saved part of the answer counts as answered", () => {
  assert.equal(cannotResume([msg("user"), msg("assistant")]), true);
  assert.equal(cannotResume([msg("user"), msg("assistant", null, "[{}]"), msg("tool")]), false);
  assert.equal(cannotResume([msg("user")]), false);
});

test("the answer Stop cut short is marked, and only that one", () => {
  const m = (id, role, createdAt, more) => ({ id, role, createdAt, ...more });
  const msgs = [m("u1", "user", 1), m("a1", "assistant", 2), m("u2", "user", 3), m("a2", "assistant", 4), m("t", "tool", 5), m("u3", "user", 7), m("z", "assistant", 9, { zoneId: "side" })];
  const ev = (createdAt, more) => ({ kind: "cancelled", zoneId: null, createdAt, ...more });
  assert.deepEqual([...stoppedAnswers(msgs, [ev(6)])], ["a2"]);
  assert.deepEqual([...stoppedAnswers(msgs, [ev(10)])], [], "stopped before anything was said: the answer before it is not marked");
  assert.deepEqual([...stoppedAnswers(msgs, [ev(6, { zoneId: "side" }), ev(6, { kind: "turn_end" })])], []);
  assert.deepEqual([...stoppedAnswers(msgs, [ev(1, { detail: '{"afterMessageAt":6}' })])], ["a2"], "this device's clock is behind the messages");
  assert.deepEqual([...stoppedAnswers(msgs, [ev(1, { detail: '{"at":6}' })])], ["a2"], "the same, as 0.23.18 wrote it");
  // A column beside the chat's own that Stop reached before it began: its empty answer, and only it.
  const column = [...msgs, { ...msgs.at(-1), id: "side1", role: "assistant", zoneId: "side", createdAt: 5 }];
  assert.deepEqual([...stoppedAnswers(column, [ev(6, { zoneId: "side" })])], ["side1"]);
  const on = [m("u1", "user", 1), m("a1", "assistant", 2), m("a2", "assistant", 5), m("u2", "user", 6), m("a3", "assistant", 7)];
  assert.deepEqual([...stoppedAnswers(on, [ev(3)])], [], "carried on with Continue, and finished");
  assert.deepEqual([...stoppedAnswers(on.slice(0, 3), [ev(3), ev(5)])], ["a2"], "carried on, and stopped again: said once");
});

test("a chat stopped before a word came offers Try again, whoever stopped it", () => {
  for (const reason of ["stopped", "crash"]) assert.equal(goOnWords(reason, false).button, "Try again");
  assert.deepEqual(["stopped", "crash"].map((r) => goOnWords(r, true).button), ["Continue", "Resume"]);
});

test("Continue speaks of a stopped command's output only when a command was stopped", () => {
  const result = (r) => ({ ...msg("tool"), content: JSON.stringify([{ type: "text", text: JSON.stringify(r) }]) });
  const cut = result({ error: "The user pressed Stop", error_kind: "stopped", stdout: "", stderr: "" });
  const call = msg("assistant", null, "[{}]");
  assert.equal(stoppedCommand([msg("user"), call, cut]), true);
  assert.equal(stoppedCommand([msg("user"), call, result({ error: "nothing ran", error_kind: "stopped", ran: false })]), false, "it waited for approval");
  assert.equal(stoppedCommand([msg("user"), call, result({ stdout: "done", exit_code: 0 })]), false);
  assert.equal(stoppedCommand([msg("user"), call, cut, { ...msg("assistant"), content: "[]" }]), false, "carried on, and stopped while writing");
  assert.equal(goOnWords("stopped", true, true).text, "Continue picks up from above, including a stopped command's output.");
  assert.equal(goOnWords("stopped", true).text, "Continue picks up from above.");
});

test("a screen reader hears how an answer ended", () => {
  const end = (errors, run) => turnEnd("Garden", errors, run, (m) => m.toUpperCase());
  assert.equal(end([], undefined), "Reply finished in Garden");
  assert.equal(end([], stopped("stopped")), "Stopped in Garden");
  assert.equal(end([err("no model")], undefined), "No full answer in Garden: NO MODEL");
  assert.equal(end([], stopped("outage")), "No full answer in Garden: 429 RATE LIMIT");
  assert.equal(end([{ ...err("used another model"), kind: "notice" }], undefined), "Reply finished in Garden");
});

test("a failure from before the answer was stopped is left out", () => {
  const old = { message: "500", at: 10 }, lane = { message: "500", at: 10, zoneId: "z" }, note = { message: "Stopped: limit", at: 20, kind: "notice" }, later = { message: "refused", at: 30 };
  const all = [old, lane, note, later];
  assert.deepEqual(withoutStale(all, { reason: "stopped", at: 20 }, null), [lane, note, later]);
  assert.deepEqual(withoutStale(all, undefined, { at: 20 }), [lane, note, later]);
  assert.deepEqual(withoutStale(all, { reason: "outage", at: 20 }, null), all);
});

// T297: one live line: a second thing said at once must not write over the first before it is read.
test("two things said close together are both heard, and the same words again are read again", () => {
  assert.equal(heard("One has a question for you", "Two has a question for you", true), "One has a question for you. Two has a question for you");
  assert.equal(heard("Reply finished in One.", "Two needs you", true), "Reply finished in One. Two needs you");
  assert.equal(heard("old", "new", false), "new");
  assert.notEqual(heard("same", "same", false), "same");
});

test("a notice that ends its own sentence is not given a second full stop", () => {
  assert.equal(undoSaid("Archived “Shed” and its chats."), "Archived “Shed” and its chats. Undo: F6, then Enter.");
  assert.equal(undoSaid("Deleted a chat"), "Deleted a chat. Undo: F6, then Enter.");
});

test("a wait that was given up is one card of its own, over the provider's last error", () => {
  const c = turnCards([err("429 usage limit"), err("500", "z")], stopped("gave_up"), false);
  assert.deepEqual(c.errors, [err("500", "z")]);
  assert.equal(c.paused, true);
  assert.equal(goOnWords("gave_up", true).button, "Try again");
  assert.match(turnEnd("A", [err("429")], stopped("gave_up"), (m) => m), /Stopped waiting/);
});
