// A settings search jump lands on a block drawn late, follows it, and lets go once the user moves.
import test from "node:test";
import assert from "node:assert/strict";
import { landOn } from "../src/lib/landOn.ts";

test("lands once the block is there, follows a push down, and stops at the user's first scroll", async () => {
  let mutate, onUser;
  globalThis.MutationObserver = class { constructor(f) { mutate = () => f(); } observe() {} disconnect() { mutate = () => {}; } };
  globalThis.window = { addEventListener: (e, f) => { if (e === "wheel") onUser = f; }, removeEventListener() {} };
  const root = { scrollTop: 0, scrollHeight: 500, getBoundingClientRect: () => ({ top: 0 }) };
  globalThis.document = { body: {}, querySelector: () => root };
  let block = null, top = 100;
  const calls = [];
  landOn("x", () => block, () => calls.push("reveal"), () => calls.push("scroll"));
  await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual(calls, []);
  block = { isConnected: true, getBoundingClientRect: () => ({ top }) };
  mutate();
  mutate(); // nothing moved
  top = 300;
  mutate();
  assert.deepEqual(calls, ["reveal", "scroll"]);
  onUser();
  top = 600;
  mutate();
  assert.deepEqual(calls, ["reveal", "scroll"]);
});
