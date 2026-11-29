// patchRow: a settings write puts only the change over the stored row, one write at a time.
import test from "node:test";
import assert from "node:assert/strict";
import { patchRow } from "../src/lib/settingsWrite.ts";

const store = (row) => {
  const db = { row };
  const tick = () => new Promise((r) => setTimeout(r, 1));
  return {
    db,
    read: async () => { await tick(); return { ...db.row }; },
    write: async (next) => { await tick(); db.row = next; },
  };
};

test("a change made elsewhere survives this page's next write", async () => {
  const s = store({ autoTitle: true, researchSearches: 8 });
  const stalePage = { autoTitle: true, researchSearches: 8 };
  s.db.row = { ...s.db.row, researchSearches: 23 };   // the phone, the API, or another server changed it
  await patchRow(s.read, (stored) => ({ ...stored, autoTitle: false }), s.write);
  assert.deepEqual(s.db.row, { autoTitle: false, researchSearches: 23 });
  assert.notDeepEqual(s.db.row, { ...stalePage, autoTitle: false });
});

test("two quick changes from one page both land", async () => {
  const s = store({});
  await Promise.all([
    patchRow(s.read, (r) => ({ ...r, a: 1 }), s.write),
    patchRow(s.read, (r) => ({ ...r, b: 2 }), s.write),
  ]);
  assert.deepEqual(s.db.row, { a: 1, b: 2 });
});

test("a failed write does not stop the next one", async () => {
  const s = store({});
  await assert.rejects(patchRow(s.read, () => { throw new Error("no"); }, s.write));
  await patchRow(s.read, (r) => ({ ...r, c: 3 }), s.write);
  assert.deepEqual(s.db.row, { c: 3 });
});
