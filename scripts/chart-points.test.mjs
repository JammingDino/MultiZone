// Charts given as points, exact copies, and axes that say each tick once (src/lib/chart.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { chartAsTable, renderChartSvg, toChartData } from "../src/lib/chart.ts";

const points = [{ x: 10, y: 3 }, { x: 0, y: 1 }, { x: 4, y: 2 }];

test("a line given only as points is drawn, on its own x, and its data is there to read", () => {
  const data = toChartData({ type: "line", series: [{ name: "Speed", points }] });
  assert.match(renderChartSvg(data), /<path d="M[\d. L]+" fill="none" stroke=/);
  assert.deepEqual(chartAsTable(data), { headers: ["x", "Speed"], rows: [["10", "3"], ["0", "1"], ["4", "2"]] });
});

test("bars given as points take each x as a label", () => {
  const data = toChartData({ type: "bar", series: [{ name: "a", points }, { name: "b", values: [7] }] });
  assert.deepEqual(data.labels, ["10", "0", "4"]);
  assert.deepEqual(data.series.map((s) => s.values), [[3, 1, 2], [7]]);
});

test("the table and its copy hold the values, not the rounded labels", () => {
  const rows = chartAsTable(toChartData({ type: "bar", labels: ["a", "b"], unit: "%", series: [{ name: "s", values: [1234567, 0.00002] }] })).rows;
  assert.deepEqual(rows, [["a", "1234567%"], ["b", "0.00002%"]]);
});

test("no two ticks read the same", () => {
  for (const values of [[1200100, 1200900], [0.00001, 0.00004]]) {
    const svg = renderChartSvg(toChartData({ type: "line", labels: ["a", "b"], series: [{ name: "s", values }] }));
    const ticks = [...svg.matchAll(/text-anchor="end">([^<]*)</g)].map((m) => m[1]);
    assert.ok(ticks.length > 2);
    assert.equal(new Set(ticks).size, ticks.length, ticks.join(" "));
  }
});
