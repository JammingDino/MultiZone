import test from "node:test";
import assert from "node:assert/strict";

const kept = new Map();
globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v), removeItem: (k) => void kept.delete(k) };
const { holdDeleted, letGo, onceOver, undoOffered } = await import("../src/lib/deletedChats.ts");

test("a chat deleted, put back and deleted again keeps its half-typed words for the whole second time", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const dropped = [];
  onceOver((ids) => dropped.push(...ids));
  holdDeleted(["a", "b"], 10);
  t.mock.timers.tick(6000);
  letGo(["a"]); // Undo
  dropped.length = 0;
  holdDeleted(["a"], 10);
  t.mock.timers.tick(5000); // the first time is over
  assert.ok(undoOffered("a"));
  assert.deepEqual(dropped, ["b"]);
  t.mock.timers.tick(5000);
  assert.ok(!undoOffered("a"));
  assert.deepEqual(dropped, ["b", "a"]);
  assert.equal(kept.size, 0);
});

test("put back and deleted again in another window, it is held for the new time here too", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  holdDeleted(["c"], 10);
  t.mock.timers.tick(6000);
  holdDeleted(["c"], 10); // this window was only told of the two deletions
  t.mock.timers.tick(5000);
  assert.ok(undoOffered("c"));
  t.mock.timers.tick(5000);
  assert.ok(!undoOffered("c"));
});
