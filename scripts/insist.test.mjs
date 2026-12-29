import test from "node:test";
import assert from "node:assert/strict";
import { insist, onAway, unanswered } from "../src/lib/insist.ts";

/** A link that is `down` for some tries, then a file that is `missing` for some more. */
function link(down, missing, mayReload = true) {
  const did = [];
  let up = down <= 0;
  const load = async () => {
    did.push("load");
    if (!up || missing-- > 0) throw new TypeError("Failed to fetch dynamically imported module");
    return "screen";
  };
  return { did, load, on: { reached: async () => up, wait: async () => { did.push("wait"); up = --down <= 0; }, again: () => { did.push("reload"); return mayReload; } } };
}

test("a screen's file is waited for while the link is down", async () => {
  const { did, load, on } = link(2, 0);
  assert.equal(await insist(load, on), "screen");
  assert.deepEqual(did, ["load", "wait", "load", "wait", "load"]);
});

test("while nothing answers, whoever shows the wait is told, and told when it is over", async () => {
  const { load, on } = link(2, 0), said = [];
  const off = onAway(() => said.push(unanswered()));
  await insist(load, on);
  off();
  assert.deepEqual(said, [true, false]);
});

test("a file that fails once is asked for again at once", async () => {
  const { did, load, on } = link(0, 1);
  assert.equal(await insist(load, on), "screen");
  assert.deepEqual(did, ["load", "load"]);
});

test("a file an update took away loads the page again, once; after that the failure is told", async () => {
  const gone = link(0, 99);
  assert.equal(await Promise.race([insist(gone.load, gone.on), new Promise((r) => setTimeout(r, 20, "going"))]), "going");
  assert.deepEqual(gone.did, ["load", "load", "reload"]);
  const still = link(0, 99, false);
  await assert.rejects(insist(still.load, still.on), /dynamically imported/);
});
