import { test } from "node:test";
import assert from "node:assert/strict";

globalThis.document = { visibilityState: "visible", hasFocus: () => true, addEventListener() {}, documentElement: { toggleAttribute() {} } };
globalThis.window = { addEventListener() {} };
const { streamDrain, textWait, watchChat } = await import("../src/lib/streamDrain.ts");

const token = (chatId, delta) => ({ chatId, event: { type: "token", delta } });
const later = (ms) => new Promise((r) => setTimeout(r, ms));
const queue = () => { const got = []; return { got, ...streamDrain((b) => got.push(b)) }; };

test("text in a chat nobody sees waits, and comes as one piece", async () => {
  const q = queue();
  q.push(token("a", "one")); await later(40);
  assert.equal(q.got.length, 1, "the first token is told at once: it is what the time to first token is measured by");
  for (const d of [" two", " three", " four"]) q.push(token("a", d));
  await later(60);
  assert.equal(q.got.length, 1);
  q.push({ chatId: "a", event: { type: "done" } }); await later(40);
  assert.deepEqual(q.got[1].map((e) => e.event), [{ type: "token", delta: " two three four" }, { type: "done" }], "anything else goes at once, after the text before it");
  q.stop();
});

test("a chat on screen gets its text as it is drawn, and all of it when it comes to the front", async () => {
  const q = queue();
  q.push(token("b", "one")); await later(40); q.push(token("b", " two")); await later(20);
  assert.equal(q.got.length, 1);
  const off = watchChat("b");
  assert.equal(q.got.length, 2, "opening the chat applies what was waiting");
  q.push(token("b", " three")); await later(60);
  assert.equal(q.got.length, 3);
  off(); q.push(token("b", " four")); await later(60);
  assert.equal(q.got.length, 3);
  q.stop();
  assert.equal(q.got.length, 4, "stopping drops nothing");
});

test("runs do not mix, and events are never changed in place", async () => {
  const q = queue(), first = token("c", "x");
  q.push(first); q.push(token("c", "y")); q.push({ ...token("c", "z"), perspectiveZoneId: "p" }); q.push(token("c", "w"));
  await later(40);
  assert.deepEqual(q.got[0].map((e) => [e.perspectiveZoneId, e.event.delta]), [[undefined, "xy"], ["p", "z"], [undefined, "w"]]);
  assert.equal(first.event.delta, "x");
  q.stop();
});

test("chats that write at once are one piece each, however their words come in turn", async () => {
  const q = queue();
  for (let i = 0; i < 20; i++) for (const c of ["d", "e", "f"]) q.push(token(c, `${i} `));
  q.push({ chatId: "e", event: { type: "done" } }); q.push(token("e", "again"));
  await later(40);
  const all = Array.from({ length: 20 }, (_, i) => `${i} `).join("");
  assert.deepEqual(q.got.flat().map((e) => [e.chatId, e.event.type, e.event.delta]), [["d", "token", all], ["e", "token", all], ["f", "token", all], ["e", "done", undefined], ["e", "token", "again"]]);
  q.stop();
});

test("who is looking sets the pace", () => {
  const front = { hidden: false, focused: true };
  const waits = [textWait(true, front), textWait(true, { ...front, focused: false }), textWait(false, front), textWait(true, { hidden: true, focused: false })];
  assert.deepEqual(waits, [...waits].sort((a, b) => a - b));
  assert.ok(waits[0] <= 33 && waits[2] >= 500);
});

test("the fade of new text eases out in a few steps, each half a tick long", async () => {
  const { fadeSteps } = await import("../src/lib/streamReveal.ts");
  assert.equal(fadeSteps(250, 16.5).split(",").length, 15);
  assert.match(fadeSteps(99, 49.5), /^linear\(0 0% 50%, 0\.692 50% 100%\)$/);
  assert.match(fadeSteps(5, 16.5), /^linear\(0 0% 100%\)$/); // shorter than one step: still something CSS takes
});
