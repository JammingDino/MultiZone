// Bug sweep 13 Dec (w1): wiring checks for two UI fixes that have no logic to unit-test.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const src = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), "utf8");

test("deleting a goal closes its tab, and its board's tab when the board goes too", () => {
  const s = src("components/Goals/GoalTab.tsx");
  assert.match(s, /closeTab\(board \? closeTab\(l, boardTab\(board\)\) : l, goalTab\(id\)\)/);
});

test("clearing an item's model is sent as a blank model, not dropped", () => {
  const s = src("components/Goals/GoalTab.tsx");
  assert.match(s, /model: x\.id === it\.id \? v : x\.model \?\? ""/);
});

test("People & Topics opens on Topics when only topics were found, until the user picks", () => {
  const s = src("components/Everything/PeopleTopics.tsx");
  assert.match(s, /everyone\.every\(\(e\) => e\.kind === "topic"\)\) setKind\("topic"\)/);
  assert.match(s, /picked\.current = true/);
});
