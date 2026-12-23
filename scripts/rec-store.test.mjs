// A recording kept in this browser is dropped only when the computer its notebook is on says the notebook is gone (T164).
import test from "node:test";
import assert from "node:assert/strict";
import { partPlan } from "../src/lib/recStore.ts";

test("only the computer a recording's notebook is on can say it was deleted", () => {
  assert.equal(partPlan("a", "a", ["a", "b"]), "ours");
  assert.equal(partPlan("own", "own", ["a"]), "ours");
  assert.equal(partPlan("a", "b", ["a", "b"]), "leave");
  assert.equal(partPlan("a", "own", ["a"]), "leave");
  assert.equal(partPlan("own", "a", ["a"]), "leave", "made by the phone on its own, now connected to a computer");
});

test("a recording from an older version, or whose computer was paired again, is offered where its notebook is and never dropped", () => {
  assert.equal(partPlan(undefined, "a", ["a"]), "if found");
  assert.equal(partPlan("a-before", "a", ["a"]), "if found");
});

test("a recording stopped but not saved: its last seconds are kept too, and nothing says it still records", async () => {
  const { readFileSync } = await import("node:fs");
  const src = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
  const rec = src("lib/notebookRec.ts"), panel = src("components/Board/NotebookPanel.tsx");
  assert.match(rec, /const held = \(\) => recs\.get\(id\)\?\.rec === rec \|\| !!recs\.get\(id\)\?\.src;/);
  assert.match(rec, /if \(!chunks\.length \|\| !held\(\)\) continue;[^]*?if \(!held\(\)\) await dropParts\(id\);/, "what was written as it was saved goes, or it would be offered over the saved one");
  const isRec = new Function("n", "recs", "return " + /const isRec = .*? => (.*);/.exec(panel)[1]);
  const n = { id: "a", status: "recording" };
  assert.equal(isRec(n, new Map()), true, "on the computer");
  assert.equal(isRec(n, new Map([["a", { rec: {} }]])), true);
  assert.equal(isRec(n, new Map([["a", { rec: null, src: "data:" }]])), false);
});
