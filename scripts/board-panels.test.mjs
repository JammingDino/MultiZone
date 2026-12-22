import test from "node:test";
import assert from "node:assert/strict";
import { giveWay } from "../src/lib/boardPanels.ts";

const none = { style: false, paper: false, pdf: false, flowchart: false, calc: false, side: false, notebook: false, add: false, find: false, more: false };

test("the panel opened last is the one that stays; closing one closes nothing else", () => {
  assert.deepEqual(giveWay({ ...none, style: true }, { ...none, style: true, paper: true }), ["style"]);
  assert.deepEqual(giveWay({ ...none, style: true, calc: true }, { ...none, style: true, calc: true, notebook: true }), ["style", "calc"]);
  assert.deepEqual(giveWay({ ...none, paper: true, style: true }, { ...none, style: true }), []);
  assert.deepEqual(giveWay(none, none), []);
  assert.deepEqual(giveWay({ ...none, flowchart: true }, { ...none, flowchart: true, more: true }), [], "a look in More closes no half-typed flowchart");
});
