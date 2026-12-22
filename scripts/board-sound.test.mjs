// A board's recording that couldn't be saved is the only copy: it outlives the board's tab (T199).
import test from "node:test";
import assert from "node:assert/strict";
import { heldSound, keepSound, trySound, watchSound } from "../src/lib/boardSound.ts";
import { useReported } from "../src/lib/reportError.ts";
const tick = (ms = 20) => new Promise((r) => setTimeout(r, ms));

test("a recording that waits is known to the tab opened again, and that tab hears when it lands", async () => {
  let up = false;
  const first = [], again = [];
  const close = watchSound("b1", (said) => first.push(said));
  await keepSound("b1", async () => { if (!up) throw new Error("database is locked"); }, 4200, "Saved.", 5);
  assert.match(first[0], /isn't saved yet.*tried again/);
  close();
  assert.ok(heldSound("b1"), "Record must not start another over it");
  assert.equal(heldSound("b2"), null);
  watchSound("b1", (said, ms) => again.push([said, ms]));
  up = true;
  await tick();
  assert.deepEqual(again.at(-1), ["Saved.", 4200]);
  assert.equal(heldSound("b1"), null);
  assert.equal(first.length, 1, "a closed tab hears nothing");
});

test("a refusal that can't pass stops and says so; what can't be told is kept for another press", async () => {
  let tries = 0;
  const heard = [];
  watchSound("gone", (said) => heard.push(said));
  await keepSound("gone", async () => { tries++; throw new Error("not found: board gone"); }, 1, "Saved.", 1);
  await tick();
  assert.equal(tries, 1);
  assert.equal(heldSound("gone"), null);
  assert.match(heard[0], /couldn't be saved/);

  let odd = true;
  await keepSound("odd", async () => { if (odd) throw new Error("signed out"); }, 1, "Saved.", 1);
  assert.equal(useReported.getState().items.length, 1, "no tab to say it in");
  await tick();
  assert.ok(heldSound("odd"));
  odd = false;
  await trySound("odd");
  assert.equal(heldSound("odd"), null);
});
