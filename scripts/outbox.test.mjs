import test from "node:test";
import assert from "node:assert/strict";
import { createOutbox } from "../src/lib/outbox.ts";

const join = (a, b) => a + "+" + b;

test("a message held while a flush is in flight survives that flush failing", async () => {
  let fail;
  const seen = [];
  const box = createOutbox(() => new Promise((_, rej) => { fail = rej; }), (i) => seen.push({ ...i }), join);
  box.hold("c", "one");
  const flushing = box.flush("c").catch(() => "failed");
  box.hold("c", "two");
  fail(new Error("down"));
  assert.equal(await flushing, "failed");
  assert.equal(seen.at(-1).c, "one+two");
});

test("a dropped chat keeps nothing", () => {
  let last;
  const box = createOutbox(async () => {}, (i) => { last = i; }, join);
  box.hold("c", "one");
  box.drop("c");
  assert.deepEqual(last, {});
});
