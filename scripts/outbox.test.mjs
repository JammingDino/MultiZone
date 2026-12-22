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

test("a reload finds every message not known to have gone, the one on its way too", async () => {
  let all, done;
  const box = createOutbox(() => new Promise((ok) => { done = ok; }), (_, a) => { all = a; }, join, { old: "from before" });
  box.hold("c", "one");
  assert.deepEqual(all, { old: "from before", c: "one" });
  const flushing = box.flush("c");
  box.hold("c", "two");
  assert.equal(all.c, "one+two");
  done();
  await flushing;
  assert.deepEqual(all, { old: "from before", c: "two" });
});

test("held messages are on this device, except a locked chat's", async () => {
  const disk = new Map();
  globalThis.localStorage = { getItem: (k) => disk.get(k) ?? null, setItem: (k, v) => void disk.set(k, v), removeItem: (k) => void disk.delete(k) };
  const { keepUnsent, readUnsent } = await import("../src/lib/unsentStore.ts");
  keepUnsent({ a: { text: "hello" }, secret: { text: "no" } }, (id) => id === "secret");
  assert.deepEqual(readUnsent(), { a: { text: "hello" } });
  keepUnsent({}, () => false);
  assert.equal(disk.size, 0);
  const { setItem } = localStorage;
  localStorage.setItem = (k, v) => { if (v.length > 40) throw new Error("full"); setItem(k, v); };
  keepUnsent({ a: { text: "big", attachments: ["x".repeat(40)] } }, () => false);
  assert.deepEqual(readUnsent(), { a: { text: "big" } }, "what is sent is kept first");
  keepUnsent({ a: { text: "x".repeat(50) } }, () => false);
  assert.equal(disk.size, 0, "an older message is not left to be sent instead");
  disk.set("ui.unsent", "not json");
  assert.deepEqual(readUnsent(), {});
});
