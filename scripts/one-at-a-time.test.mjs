import test from "node:test";
import assert from "node:assert/strict";
import { oneAtATime } from "../src/lib/oneAtATime.ts";

test("a second press while the first is being saved adds nothing; one after it, or after a failure, does", async () => {
  const one = oneAtATime();
  let added = 0, land;
  const add = () => { added++; return new Promise((ok, no) => { land = { ok, no }; }); };
  const first = one(add);
  await one(add);
  assert.equal(added, 1);
  land.ok(); await first;
  const failing = one(add);
  land.no(new Error("no")); await assert.rejects(failing, /no/);
  void one(add);
  assert.equal(added, 3);
});
