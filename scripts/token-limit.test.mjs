import test from "node:test";
import assert from "node:assert/strict";
import { tokenLimit } from "../src/lib/tokenLimit.ts";

test("a chat's own limit, else its project's, else the app's; 0 counts", () => {
  assert.deepEqual(tokenLimit(null, 5000, 100), { cap: 5000, from: "project" });
  assert.deepEqual(tokenLimit(0, 5000, 100), { cap: 0, from: "chat" });
  assert.deepEqual(tokenLimit(undefined, null, 100), { cap: 100, from: "app" });
});
