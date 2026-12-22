import { test } from "node:test";
import assert from "node:assert/strict";
import { lastFirst } from "../src/lib/lastFirst.ts";

test("a board of chats asks for its skill lists one at a time, the newest first, and a failed one doesn't stop the rest", async () => {
  const ran = []; let open = 0, most = 0;
  const until = async (n) => { for (let i = 0; i < 400 && (ran.length < n || open); i++) await new Promise((r) => setTimeout(r, 5)); await new Promise((r) => setTimeout(r, 5)); }; // a busy machine takes longer
  const ask = lastFirst(async (key) => {
    ran.push(key); most = Math.max(most, ++open);
    await new Promise((r) => setTimeout(r, 1));
    open--;
    if (key === "d") throw new Error("no answer");
  });
  for (const key of ["a", "b", "c", "a", "b", "d"]) ask(key);
  await until(4);
  assert.deepEqual(ran, ["a", "d", "c", "b"]);
  assert.equal(most, 1);
  ask("a"); await until(5);
  assert.equal(ran.length, 5, "asked again once it is done, it is read again");
});
