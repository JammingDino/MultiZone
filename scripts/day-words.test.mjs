import test from "node:test";
import assert from "node:assert/strict";
import { relTime, timeGroup } from "../src/lib/homeFeed.ts";

const at = (y, m, d, h = 12) => new Date(y, m - 1, d, h).getTime();
const now = at(2026, 12, 23, 9); // a Wednesday
test("a time falls under the heading a person would use", () => {
  const groups = [at(2026, 12, 23, 1), at(2026, 12, 22, 23), at(2026, 12, 21), at(2026, 12, 20), at(2026, 12, 14), at(2026, 12, 13)].map((t) => timeGroup(t, now));
  assert.deepEqual(groups.slice(0, 5), ["Today", "Yesterday", "This week", "Last week", "Last week"]);
  assert.equal(groups[5], new Date(2026, 11, 1).toLocaleDateString(undefined, { month: "long" }));
  assert.match(timeGroup(at(2025, 12, 23), now), /2025/);
  assert.equal(timeGroup(at(2026, 12, 24), now), "Today", "a clock a little ahead");
});
test("only another year's date says its year", () => {
  assert.doesNotMatch(relTime(at(2026, 12, 1), now), /2026/);
  assert.match(relTime(at(2025, 12, 1), now), /2025/);
});
