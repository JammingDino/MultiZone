// An automation as a flow (src/components/Board/flow/model.ts): there and back without a change, what may join what, what
// is still missing, and where the steps lie. The engine's half is in src-tauri/src/triggers/path_tests.rs.
import test from "node:test";
import assert from "node:assert/strict";
import { didOf, isResting } from "../src/components/Board/flow/run.ts";
import { apart, connect, fromTrigger, full, givable, landing, missing, move, nameOf, needs, newId, NODE, order, outY, places, put, runId, take, toInput } from "../src/components/Board/flow/model.ts";

const base = { id: "t", name: "Mail", kind: "imap", config: { host: "h", username: "u" }, prompt: "Sum up {{body}}", zoneId: "z1", projectId: null, retries: 1, steps: [], enabled: true, carryOn: false, catchUp: false, maxPerHour: null, backoffSeconds: null, dailyCapUsd: null };
const again = (t) => { const i = toInput(fromTrigger(t), t); return { ...t, ...i, zoneId: i.zoneId, steps: i.steps }; };
const two = { ...base, steps: [
  { type: "split", id: "q", name: "Urgent?", if: { type: "contains", text: "now" } },
  { type: "run", id: "a", prompt: "Reply {{steps.1}}", zoneId: null, after: [{ step: 2, answer: "yes" }] },
  { type: "run", id: "b", prompt: "File it", zoneId: "z2", ask: "File?", retries: 0, after: [{ step: 2, answer: "no" }] },
  { type: "run", id: "c", prompt: "Note {{previous}}", zoneId: null, after: [{ step: 3 }, { step: 4 }], if: { type: "model", question: "Worth it?", step: 0 } },
] };

test("an automation as it is now is a flow, and is saved as it was", () => {
  const old = { ...base, steps: [{ type: "approval", message: "Send {{previous}}?" }, { type: "run", zoneId: "z2", prompt: "Send {{steps.1}}", if: { type: "contains", text: "yes", step: 1 } }] };
  const i = again(old);
  assert.equal(i.prompt, old.prompt); assert.equal(i.zoneId, "z1"); assert.equal(i.retries, 1); assert.equal(i.unfinished, undefined);
  assert.deepEqual(i.steps, old.steps.map((s, n) => ({ ...s, id: `s${n + 2}` })), "only the ids it always had are written down");
  assert.deepEqual(again(i).steps, i.steps);
});
test("a step without a name is called by its first words: four, or as many as there is room for", () => {
  const f = fromTrigger({ ...base, prompt: "Compare the low items with last week's. Then stop." });
  const s = f.steps.find((x) => x.kind === "run");
  assert.equal(nameOf(f, s), "Compare the low items"); assert.equal(nameOf(f, s, Infinity), "Compare the low items with last week's");
});
test("two ways and a join, there and back", () => {
  const i = again(two);
  assert.deepEqual(i.steps, two.steps);
  const f = fromTrigger(two);
  assert.deepEqual(order(f).map((s) => s.id), ["on", "s1", "q", "a", "b", "c"]);
  assert.deepEqual(missing(f), []);
});
test("a first run that asks, checks or stands elsewhere is a step like the others", () => {
  const f = fromTrigger(base), asks = { ...f, steps: f.steps.map((s) => (s.id === "s1" ? { ...s, ask: "Go?" } : s)) }, i = toInput(asks, base);
  assert.equal(i.prompt, ""); assert.deepEqual(i.steps, [{ type: "run", id: "s1", after: [{ step: 0 }], zoneId: null, prompt: base.prompt, ask: "Go?" }]);
  assert.deepEqual(toInput(fromTrigger({ ...base, ...i }), base), i);
});
test("a first run's own zone doesn't change the zone of the steps after it", () => {
  const t = { ...base, steps: [{ type: "run", zoneId: null, prompt: "x" }] }, f = fromTrigger(t);
  const i = toInput({ ...f, steps: f.steps.map((s) => (s.id === "s1" ? { ...s, zone: "z9", retries: 3 } : s)) }, t);
  assert.equal(i.zoneId, "z9"); assert.equal(i.retries, 3); assert.equal(i.steps[0].zoneId, "z1"); assert.equal(i.steps[0].retries, 1);
});
test("where a line may land", () => {
  const f = fromTrigger(two);
  assert.equal(landing(f, "c", "", "s1").ok, false, "round and round");
  assert.equal(landing(f, "a", "", "on").ok, false);
  assert.equal(landing(f, "a", "", "c").ok, false, "already");
  assert.equal(landing(f, "a", "", "b").how, "join");
  assert.equal(landing(f, "s1", "", "c").how, "read");
  assert.match(toInput(connect(f, "s1", "", "c"), two).steps[3].prompt, /\{\{steps\.1\}\}/);
  assert.ok(givable(f, "c").some((g) => g.token === "{{@s1}}"));
});
test("a step goes in on a line, moves, and comes out without a gap", () => {
  const f = fromTrigger(two), l = f.lines.find((x) => x.to === "q"), s = { id: "x", kind: "run", name: "New", prompt: "Do it" };
  const one = put(f, s, { line: l.id });
  assert.deepEqual(order(one).map((x) => x.id), ["on", "s1", "x", "q", "a", "b", "c"]);
  assert.match(one.steps.find((x) => x.id === "x").prompt, /\{\{previous\}\}/);
  assert.deepEqual(order(take(one, "x")).map((x) => x.id), order(f).map((x) => x.id));
  assert.equal(move(f, "s1", { line: l.id }), f);
  const cut = take(f, "s1");
  assert.match(cut.steps.find((x) => x.id === "a").prompt, /\{\{body\}\}/, "its answer is now what came in");
  assert.equal(runId(cut), "s1"); assert.notEqual(runId(f), "s1"); assert.ok(newId(f));
});
test("what is missing is said, and saved as not finished", () => {
  const f = fromTrigger(two), loose = { ...f, lines: f.lines.filter((l) => l.to !== "q") };
  assert.deepEqual(missing(loose).filter((m) => !m.soft).map((m) => m.id), ["q"]);
  assert.equal(toInput(loose, two).unfinished, true);
  assert.deepEqual(toInput(loose, two).steps.find((s) => s.id === "q").after, []);
  assert.deepEqual(missing(fromTrigger({ ...base, config: {} })).map((m) => m.id), ["on"]);
  assert.equal(full(f, "run"), null);
  assert.ok(full(fromTrigger({ ...base, steps: Array.from({ length: 8 }, () => ({ type: "run", prompt: "p" })) }), "run"));
});
test("laid out: no two steps on each other, inside the frame it asks for, and what was put by hand stays", () => {
  const f = fromTrigger(two, { b: [900, 700] }), at = places(f), all = Object.values(at), [w, h] = needs(at);
  assert.deepEqual(at.b, [900, 700]); assert.equal(all.length, f.steps.length);
  for (let i = 0; i < all.length; i++) { assert.ok(all[i][0] + NODE.w <= w && all[i][1] + NODE.h <= h); for (let j = 0; j < i; j++) assert.ok(Math.abs(all[i][0] - all[j][0]) >= NODE.w || Math.abs(all[i][1] - all[j][1]) >= NODE.h); }
});

test("a split's Yes and No stay under its header, and apart, at every zoom that shows them close up", () => {
  for (const z of [1, 0.9, 0.86, 0.8]) { // flow.css: words are 1/z big, the header 33 px and a label 14 px of that
    const big = Math.max(1, 1 / z), half = (14 * big) / 2;
    assert.ok(outY("yes") - half >= 33 * big, `Yes at ${z}`);
    assert.ok(outY("no") - outY("yes") >= 2 * half, `No at ${z}`);
  }
  assert.ok(outY("no") < NODE.h - 14 && outY("") === NODE.py);
});

test("a failed step with no words of its own says why the run failed", () => {
  const run = { error: "The app closed during this run.", event: {}, steps: [{ id: "a", status: "done" }, { id: "b", status: "failed" }, { id: "c", status: "failed", error: "no model" }] };
  const did = didOf(run);
  assert.deepEqual([did.a.error, did.b.error, did.c.error], [undefined, "The app closed during this run.", "no model"]);
});

test("a failed step keeps the provider's reply for Details", () => {
  const reply = 'provider error: 500 {"error":{"message":"boom"}}';
  const did = didOf({ event: {}, steps: [{ id: "a", status: "failed", error: reply }, { id: "b", status: "failed", error: "no model" }] });
  assert.deepEqual([did.a.raw, did.b.raw], [reply, undefined]);
  assert.ok(!did.a.error.includes("{"), did.a.error);
});

test("an answered question keeps the words it was asked in, and a step that waits says so", () => {
  const did = didOf({ event: {}, steps: [{ id: "a", type: "approval", status: "approved", message: "Send it to Ana?" }, { id: "b", type: "approval", status: "waiting", message: "And Ben?" }, { id: "c", type: "run", status: "running", waits: true }, { id: "d", type: "run", status: "running" }] });
  assert.deepEqual([did.a.asked, did.a.asks, did.b.asked, did.b.asks], ["Send it to Ana?", undefined, undefined, "And Ben?"]);
  assert.deepEqual([did.c.word, did.d.word], ["Waiting", "Working"]);
  const waits = { status: "running", waits: true }, done = { status: "done" };
  assert.deepEqual([[done, waits], [waits, { status: "running" }], [done]].map((steps) => isResting({ steps })), [true, false, false]);
});

test("words typed beside an answer that stands alone go on their own line, and a prompt written on purpose is left", () => {
  const p = "{{previous}}";
  assert.deepEqual(apart(p, `s${p}`), { token: p, before: true, after: false });
  assert.deepEqual(apart(`\n\n${p}`, `\n\n${p}s`), { token: p, before: false, after: true });
  assert.deepEqual(apart(p, `second\n${p}`), { token: p, before: false, after: false });
  assert.equal(apart("Sum up {{previous}}", "Sum up {{previous}}s"), null);
  assert.equal(apart("", `s${p}`), null);
});
