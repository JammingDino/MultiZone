// Quick edits to a plan: each is the whole list of steps, saved in order.
import test from "node:test";
import assert from "node:assert/strict";
import { planEditsSaved, savePlanEdit } from "../src/lib/planSaves.ts";

const later = () => { let done, fail; const p = new Promise((a, b) => { done = a; fail = b; }); return { p, done, fail }; };
const tick = () => new Promise((r) => setTimeout(r));

test("a second edit is sent after the first, and the first's answer does not take it off the screen", async () => {
  const log = [], a = later(), b = later();
  const show = { saved: (v) => log.push(`shown ${v}`), failed: () => log.push("reloaded") };
  const one = savePlanEdit("p", () => (log.push("send a"), a.p), show);
  const two = savePlanEdit("p", () => (log.push("send b"), b.p), show);
  await tick();
  assert.deepEqual(log, ["send a"]);
  a.done("a");
  await one; await tick();
  assert.deepEqual(log, ["send a", "send b"]);
  let saved = false;
  const wait = planEditsSaved("p").then(() => { saved = true; });
  await tick();
  assert.equal(saved, false, "approving waits for the edits before it");
  b.done("b");
  await two; await wait;
  assert.deepEqual(log, ["send a", "send b", "shown b"]);
});

test("a refused edit says so and is not left on screen; the next is still sent", async () => {
  const log = [], show = { saved: (v) => log.push(v), failed: () => log.push("reloaded") };
  await assert.rejects(savePlanEdit("p", () => Promise.reject(new Error("no")), show), /no/);
  assert.deepEqual(log, ["reloaded"]);
  await planEditsSaved("p");
  await savePlanEdit("p", async () => "ok", show);
  assert.deepEqual(log, ["reloaded", "ok"]);
});
