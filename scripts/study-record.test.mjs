// A quiz tab's history counts the sitting just ended, and an open row in the panel follows a sheet changed elsewhere (T480).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { recordBefore } from "../src/lib/studyRecord.ts";

test("the record after a restart counts the sitting just ended", () => {
  const q = { attempts: 2, wrong: 1, lastChoice: 0, answerIndex: 1 };
  assert.deepEqual(recordBefore(q, true), { attempts: 1, wrong: 0 }); // while its answer is on screen
  assert.deepEqual(recordBefore(q, false), { attempts: 2, wrong: 1 }); // cleared by the restart
});

test("the tab rebuilds it, and the panel's open row reads again", () => {
  const read = (p) => readFileSync(new URL(`../src/components/${p}`, import.meta.url), "utf8");
  assert.match(read("Study/StudyTab.tsx"), /history\.current\.set\(/);
  assert.match(read("Workspace/StudyPanel.tsx"), /onStudyChanged\(load\)/);
});
