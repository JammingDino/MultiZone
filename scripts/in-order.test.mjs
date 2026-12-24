import test from "node:test";
import assert from "node:assert/strict";
import { inOrder } from "../src/lib/inOrder.ts";

test("settings are saved in the order they were changed, and typing sends only its last words", async () => {
  let row = { steps: 1, colours: {} }, sent = [], delay = 30;
  const save = inOrder(async (change) => {
    const patch = typeof change === "function" ? change(row) : change;
    sent.push(patch);
    await new Promise((r) => setTimeout(r, (delay = delay ? 0 : 30))); // the older one is the slower
    row = { ...row, ...patch };
  });
  const first = save({ steps: 12 });
  await new Promise((r) => setTimeout(r));
  await Promise.all([first, save({ steps: 125 }), save({ steps: 1250 }), save((s) => ({ colours: { ...s.colours, a: 1 } })), save((s) => ({ colours: { ...s.colours, b: 2 } }))]);
  assert.deepEqual(row, { steps: 1250, colours: { a: 1, b: 2 } });
  assert.deepEqual(sent.map((p) => p.steps).filter(Boolean), [12, 1250]);
});

test("a save that fails doesn't hold up the next", async () => {
  const sent = [];
  const save = inOrder(async (c) => { sent.push(c.a); if (c.a === 1) throw new Error("no"); });
  await assert.rejects(save({ a: 1 }));
  await save({ a: 2 });
  assert.deepEqual(sent, [1, 2]);
});
