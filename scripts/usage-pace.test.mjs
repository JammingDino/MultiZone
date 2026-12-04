// The Usage page's projected week (BT 6): the weekly reading carried forward at the daily average.
import test from "node:test";
import assert from "node:assert/strict";
import { projection } from "../src/lib/usagePace.ts";

const at = (y, m, d, h = 0) => new Date(y, m - 1, d, h).getTime();

test("each day to the reset ends at the reading plus the average, the reset day at the projection", () => {
  const now = at(2026, 12, 4, 12);
  // 40% used, 10% a day, the week resets at 06:00 on the 7th: 2.75 days → 67.5%.
  const p = projection({ weekly: { used: 0.4, projected: 0, unused: 0, resetsAt: at(2026, 12, 7, 6) / 1000, msLeft: 0 }, dailyAvgPct: 10 }, now);
  assert.deepEqual(p, [
    { day: "2026-12-04", pct: 45 },
    { day: "2026-12-05", pct: 55 },
    { day: "2026-12-06", pct: 65 },
    { day: "2026-12-07", pct: 67.5 },
  ]);
});

test("a reset later today, or no average, draws no projection beyond today", () => {
  const now = at(2026, 12, 4, 12);
  const weekly = { used: 0.5, projected: 0, unused: 0, resetsAt: at(2026, 12, 4, 18) / 1000, msLeft: 0 };
  assert.deepEqual(projection({ weekly, dailyAvgPct: 8 }, now), [{ day: "2026-12-04", pct: 52 }]);
  assert.deepEqual(projection({ weekly, dailyAvgPct: null }, now), []);
  assert.deepEqual(projection({ weekly: null, dailyAvgPct: 8 }, now), []);
});
