// A set open in a tab takes in what changed elsewhere without moving the person (T480).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { keepPlace, recordBefore } from "../src/lib/studyOrder.ts";

const known = new Set(["a", "b", "c"]);

test("cards made since go to the end of a shuffled order, and the place stays", () => {
  assert.deepEqual(keepPlace(["c", "a", "b"], 1, known, ["a", "b", "c", "d"]), { order: ["c", "a", "b", "d"], pos: 1 });
});

test("nothing new is the same order", () => {
  const order = ["b", "a"];
  assert.equal(keepPlace(order, 1, known, ["a", "b", "c"]).order, order); // a sitting of the missed ones stays that
});

test("a deleted card before the one being read doesn't move it; the one being read gives way to the next", () => {
  assert.deepEqual(keepPlace(["a", "b", "c"], 2, known, ["b", "c"]), { order: ["b", "c"], pos: 1 });
  assert.deepEqual(keepPlace(["a", "b", "c"], 1, known, ["a", "c"]), { order: ["a", "c"], pos: 1 });
  assert.deepEqual(keepPlace(["a", "b", "c"], 2, known, ["a", "b"]), { order: ["a", "b"], pos: 1 });
});

test("a finished quiz's score is left alone", () => {
  assert.deepEqual(keepPlace(["a", "b", "c"], 2, known, ["a", "b", "c", "d"], false), { order: ["a", "b", "c"], pos: 2 });
});

test("the record after a restart counts the sitting just ended", () => {
  const q = { attempts: 2, wrong: 1, lastChoice: 0, answerIndex: 1 };
  assert.deepEqual(recordBefore(q, true), { attempts: 1, wrong: 0 }); // while its answer is on screen
  assert.deepEqual(recordBefore(q, false), { attempts: 2, wrong: 1 }); // cleared by the restart
});

test("the tab and the panel use them", () => {
  const tab = readFileSync(new URL("../src/components/Study/StudyTab.tsx", import.meta.url), "utf8");
  assert.match(tab, /keepPlace\(/);
  assert.match(tab, /history\.current\.set\(/);
  assert.match(readFileSync(new URL("../src/components/Workspace/StudyPanel.tsx", import.meta.url), "utf8"), /onStudyChanged\(load\)/);
});
