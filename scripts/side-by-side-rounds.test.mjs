// Side by Side when the main zone fails or hasn't begun (T480): another zone's answer stays with its own question.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { groupMessages, groupThread } from "../src/lib/grouping.ts";

let n = 0;
const m = (role, id, extra = {}) => ({ id, chatId: "c", role, content: JSON.stringify([{ type: "text", text: id }]), toolCalls: null, toolCallId: null, reasoning: null, zoneId: null, activeZoneId: "z", consultId: null, createdAt: ++n, ...extra });
const q = (id, extra) => m("user", id, extra);
const a = (id, zoneId = null, extra = {}) => m("assistant", id, { zoneId, ...extra });
const live = (content) => ({ messageId: `live-${content}`, content, reasoning: "", pendingTools: [], phase: "answering" });
/** Each row as words: `q1`, or `[main's words|zone:words,…]`. */
const words = (blocks) => blocks.flatMap((b) => (b.kind === "text" ? [b.text] : [])).join("+");
const shape = (units) => units.map((u) => (u.type === "user" ? u.message.id : `[${words(u.blocks)}|${u.perspectives.map((p) => `${p.lane}:${words(p.blocks)}`).join(",")}]`));
const both = (msgs, s, p = {}, order = []) => {
  const whole = groupMessages(msgs, s, p, order);
  assert.deepEqual(groupThread(msgs, s, p, order), whole);
  return shape(whole);
};
const first = () => [q("q1"), a("a1"), a("b1", "zb")];

test("main has not written: a live zone goes under the new question, not the answer before", () => {
  assert.deepEqual(both([...first(), q("q2")], undefined, { zb: live("new") }), ["q1", "[a1|zb:b1]", "q2", "[|zb:new]"]);
});

test("main failed: the saved answer of another zone is shown, in the last round and in an older one", () => {
  const failed = [...first(), q("q2"), a("b2", "zb")];
  assert.deepEqual(both(failed), ["q1", "[a1|zb:b1]", "q2", "[|zb:b2]"]);
  assert.deepEqual(both([...failed, q("q3"), a("a3")]), ["q1", "[a1|zb:b1]", "q2", "[|zb:b2]", "q3", "[a3|]"]);
});

test("the very first question, and several zones in the chat's order, saved and live together", () => {
  const msgs = [q("q1"), a("c1", "zc"), q("q2"), a("c2", "zc")];
  assert.deepEqual(both(msgs, undefined, { zb: live("b-now") }, ["zb", "zc"]), ["q1", "[|zc:c1]", "q2", "[|zb:b-now,zc:c2]"]);
});

test("a zone between two steps of its own keeps one card", () => {
  const msgs = [...first(), q("q2"), a("b2", "zb", { toolCalls: JSON.stringify([{ id: "t", type: "function", function: { name: "ls", arguments: "{}" } }]) })];
  const units = groupMessages(msgs, undefined, { zb: live("then") });
  assert.deepEqual(shape(units), ["q1", "[a1|zb:b1]", "q2", "[|zb:b2+then]"]);
});

test("main begins after the other zone: the same place in the list, so nothing jumps", () => {
  const msgs = [...first(), q("q2")];
  const before = groupMessages(msgs, undefined, { zb: live("new") }), after = groupMessages(msgs, live("main"), { zb: live("new") });
  assert.equal(before.length, after.length);
  assert.deepEqual(shape(after), ["q1", "[a1|zb:b1]", "q2", "[main|zb:new]"]);
});

test("main retried (its answer removed): the other zones' answers stay on screen", () => {
  const msgs = [...first(), q("q2"), a("a2"), a("b2", "zb")].filter((x) => x.id !== "a2");
  assert.deepEqual(both(msgs), ["q1", "[a1|zb:b1]", "q2", "[|zb:b2]"]);
  assert.deepEqual(both(msgs, live("again")), ["q1", "[a1|zb:b1]", "q2", "[again|zb:b2]"]);
});

test("another zone retried where main failed: it writes under the same question", () => {
  assert.deepEqual(both([...first(), q("q2"), a("c2", "zc")], undefined, { zb: live("again") }, ["zb", "zc"]), ["q1", "[a1|zb:b1]", "q2", "[|zb:again,zc:c2]"]);
});

test("edited question (the round cut and asked anew) and a branch (same times, new ids)", () => {
  const edited = [...first(), q("q2-edited")];
  assert.deepEqual(both(edited, undefined, { zb: live("new") }), ["q1", "[a1|zb:b1]", "q2-edited", "[|zb:new]"]);
  const branch = [...first(), q("q2"), a("b2", "zb")].map((x) => ({ ...x, id: `${x.id}'`, chatId: "d" }));
  assert.deepEqual(both(branch), ["q1'", "[a1|zb:b1]", "q2'", "[|zb:b2]"]);
});

test("stopped before main wrote: what the other zone had saved stays", () => {
  assert.deepEqual(both([...first(), q("q2"), a("half", "zb")]), ["q1", "[a1|zb:b1]", "q2", "[|zb:half]"]);
});

test("a queued message: taken mid-turn or sent after, each answer stays under its question", () => {
  const msgs = [...first(), q("q2"), a("a2"), q("steer"), a("b2", "zb")];
  assert.deepEqual(both(msgs, live("more")), ["q1", "[a1|zb:b1]", "q2", "[a2|]", "steer", "[more|zb:b2]"]);
  assert.deepEqual(both(msgs), ["q1", "[a1|zb:b1]", "q2", "[a2|]", "steer", "[|zb:b2]"]);
  assert.deepEqual(both([...msgs, q("next")], undefined, { zb: live("n") }).slice(-3), ["[|zb:b2]", "next", "[|zb:n]"]);
});

test("a lone tool result makes no empty answer", () => {
  assert.deepEqual(both([q("q1"), a("a1"), q("q2"), m("tool", "r", { zoneId: "zb", toolCallId: "t" })]), ["q1", "[a1|]", "q2"]);
});

test("a chat of one zone is as it was: no turn added, failed rounds stay empty, settled rows are reused", () => {
  const msgs = [q("q1"), a("a1"), q("q2"), q("q3"), a("a3"), q("q4")];
  assert.deepEqual(both(msgs), ["q1", "[a1|]", "q2", "q3", "[a3|]", "q4"]);
  assert.deepEqual(both(msgs, live("x")), ["q1", "[a1|]", "q2", "q3", "[a3|]", "q4", "[x|]"]);
  const order = [], one = groupThread(msgs, live("x"), {}, order), two = groupThread(msgs, live("xy"), {}, order);
  assert.ok(one.slice(0, -2).every((u, i) => u === two[i]));
  // The same with a zone writing and the main one silent: the rounds before are not regrouped per token.
  const p = groupThread(msgs, undefined, { zb: live("y") }, order), r = groupThread(msgs, undefined, { zb: live("yz") }, order);
  assert.ok(p.slice(0, -2).every((u, i) => u === r[i]));
});

test("the view draws a turn that holds only other zones' answers", () => {
  const view = readFileSync(new URL("../src/components/Message/Message.tsx", import.meta.url), "utf8");
  assert.match(view, /const hasAnything = [^;]*turn\.perspectives\.length > 0;/);
});
