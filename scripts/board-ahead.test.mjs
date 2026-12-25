// A board is read as the mouse goes down on it, and the tab that opens takes that read once (T222).
import test, { mock } from "node:test";
import assert from "node:assert/strict";
import { dropAhead, readAhead, takeAhead } from "../src/lib/boardAhead.ts";

mock.timers.enable({ apis: ["setTimeout"] }); // the 2 s hold of an untaken read would keep the file open

test("the tab takes the early read once, and only its own board's", async () => {
  readAhead("a", Promise.resolve({ id: "a" }));
  assert.equal(takeAhead("b"), null);
  assert.deepEqual(await takeAhead("a"), { id: "a" });
  assert.equal(takeAhead("a"), null, "a second tab, or a try again, reads for itself");
});
test("a board changed before its tab is there is read afresh", () => {
  readAhead("a", Promise.resolve({ id: "a" }));
  dropAhead("b");
  dropAhead("a");
  assert.equal(takeAhead("a"), null);
});
test("a failed read is the tab's to tell, and goes unsaid when no tab comes", async () => {
  readAhead("a", Promise.reject(new Error("gone")));
  await assert.rejects(takeAhead("a"), /gone/);
  readAhead("a", Promise.reject(new Error("gone")));
  await new Promise(setImmediate); // an unhandled rejection would fail this file
  dropAhead("a");
});
