// Store writes in a batch notify each subscriber once (0.22).
import test from "node:test";
import assert from "node:assert/strict";
import { createStore } from "zustand/vanilla";
import { batchable, batchUpdates } from "../src/lib/batchStore.ts";

const make = () => createStore(batchable((set) => ({ n: 0, inc: () => set((s) => ({ n: s.n + 1 })) })));

test("outside a batch every write notifies, as before", () => {
  const st = make(); const seen = [];
  st.subscribe((s, p) => seen.push([p.n, s.n]));
  st.getState().inc(); st.getState().inc();
  assert.deepEqual(seen, [[0, 1], [1, 2]]);
});

test("a batch of writes notifies once, with the state before it and after it", () => {
  const st = make(); const seen = [];
  st.subscribe((s, p) => seen.push([p.n, s.n]));
  batchUpdates(() => { for (let i = 0; i < 500; i++) st.getState().inc(); });
  assert.deepEqual(seen, [[0, 500]]);
});

test("a subscriber that leaves during a batch is not called after it", () => {
  const st = make(); let calls = 0;
  const off = st.subscribe(() => calls++);
  batchUpdates(() => { st.getState().inc(); off(); });
  assert.equal(calls, 0);
});

test("nested batches flush once, at the outermost end, and a throw still flushes", () => {
  const st = make(); const seen = [];
  st.subscribe((s) => seen.push(s.n));
  assert.throws(() => batchUpdates(() => { st.getState().inc(); batchUpdates(() => st.getState().inc()); assert.equal(seen.length, 0); throw new Error("x"); }));
  assert.deepEqual(seen, [2]);
});

test("a listener that throws in a batch doesn't cut the others off from later batches", () => {
  const st = make(); const seen = [];
  let boom = true;
  st.subscribe(() => { if (boom) { boom = false; throw new Error("boom"); } });
  st.subscribe((s, p) => seen.push([p.n, s.n]));
  assert.throws(() => batchUpdates(() => st.getState().inc()), /boom/);
  batchUpdates(() => st.getState().inc());
  assert.deepEqual(seen, [[0, 1], [1, 2]]);
});
