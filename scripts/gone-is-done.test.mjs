// A delete that answers 404 is already done (round 13): no error toast for a double-click or a race.
import test from "node:test";
import assert from "node:assert/strict";
import { goneIsDone, settledIsDone, isNotFound } from "../src/lib/goneIsDone.ts";

test("a 404 from either transport resolves", async () => {
  assert.equal(await goneIsDone(Promise.reject("not found: chat abc")), undefined);
  assert.equal(await goneIsDone(Promise.reject(new Error("not found: zone z1"))), undefined);
});

test("a success passes through", async () => {
  assert.equal(await goneIsDone(Promise.resolve(3)), 3);
});

test("any other error still rejects", async () => {
  await assert.rejects(goneIsDone(Promise.reject("Wrong password.")), /Wrong password/);
  await assert.rejects(goneIsDone(Promise.reject(new Error("database is locked"))), /locked/);
});

test("a staged edit settled elsewhere resolves; other 409s still reject", async () => {
  assert.equal(await settledIsDone(Promise.reject("already applied")), undefined);
  assert.equal(await settledIsDone(Promise.reject(new Error("already discarded"))), undefined);
  await assert.rejects(settledIsDone(Promise.reject("already running")), /already running/);
});

test("only a real not-found counts as gone, a failed read does not", () => {
  assert.equal(isNotFound("not found: goal g1"), true);
  assert.equal(isNotFound(new Error("not found: goal g1")), true);
  assert.equal(isNotFound(new Error("Failed to fetch")), false);
  assert.equal(isNotFound("http error: couldn't connect"), false);
});
