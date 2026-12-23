import test from "node:test";
import assert from "node:assert/strict";
import { coalesce } from "../src/lib/coalesce.ts";

test("the reads a finished answer asks for together are one, and what changes meanwhile is read after it", async () => {
  let server = "a", reads = 0, shown = "", release;
  const refresh = coalesce(async () => {
    reads++;
    const got = server;
    if (reads === 2) await new Promise((r) => (release = r));
    shown = got;
  }, 1);
  await Promise.all([refresh(), refresh(), refresh()]);
  assert.equal(reads, 1);
  const slow = refresh();
  while (!release) await new Promise((r) => setTimeout(r, 1));
  server = "renamed"; // while that read is out
  const after = Promise.all([refresh(), refresh()]);
  release();
  await Promise.all([slow, after]);
  assert.equal(reads, 3);
  assert.equal(shown, "renamed");
});

test("a failed read does not stop the next", async () => {
  let n = 0;
  const refresh = coalesce(async () => { if (++n === 1) throw new Error("offline"); }, 1);
  await assert.rejects(refresh());
  await refresh();
  assert.equal(n, 2);
});
