// Smoothed lines, gradient areas, rounded bars and the hover layer (src/lib/chart.ts, 4 Dec review).

import test from "node:test";
import assert from "node:assert/strict";
import { renderChartSvg } from "../src/lib/chart.ts";

const line = { type: "line", labels: ["a", "b", "c", "d"], series: [{ name: "x", values: [10, 40, 40, 20] }] };

/** The `d` of the first stroked (fill="none") path. */
const strokeD = (svg) => svg.match(/<path d="([^"]*)" fill="none"/)[1];

test("lines are monotone cubics through every point, flat where the data is flat", () => {
  const d = strokeD(renderChartSvg(line));
  const cmds = d.match(/[MC][^MC]*/g);
  assert.equal(cmds.length, 4, d); // M + one C per segment
  const ends = cmds.map((c) => c.trim().split(/[ MC]+/).filter(Boolean).map(Number).slice(-2));
  // b → c is level (40 → 40): both control points sit at that level, so no overshoot above 40.
  const [, y1, , y2] = cmds[2].trim().slice(1).split(" ").map(Number);
  assert.equal(y1, ends[1][1]);
  assert.equal(y2, ends[2][1]);
});

test("two points stay a straight line", () => {
  const d = strokeD(renderChartSvg({ ...line, labels: ["a", "b"], series: [{ name: "x", values: [1, 2] }] }));
  assert.match(d, /^M[\d. ]+ L[\d. ]+$/);
});

test("a lone area gets a fading gradient, a stacked one a flat wash", () => {
  const svg = renderChartSvg({ ...line, type: "area" }, undefined, { idPrefix: "t" });
  assert.match(svg, /<linearGradient id="t-grad-0"/);
  assert.match(svg, /fill="url\(#t-grad-0\)"/);
  const stacked = renderChartSvg({ ...line, type: "area", stacked: true, series: [line.series[0], { name: "y", values: [1, 2, 3, 4] }] });
  assert.ok(!stacked.includes("linearGradient"));
});

test("bars are capped at 24px with a rounded data end and a square base", () => {
  const svg = renderChartSvg({ type: "bar", labels: ["a", "b"], series: [{ name: "x", values: [5, 10] }] }, undefined, { width: 800 });
  const bars = [...svg.matchAll(/<path d="M([\d.]+) [\d.]+ H([\d.]+)( A4 4[^"]*)"/g)];
  assert.equal(bars.length, 2);
  for (const b of bars) assert.ok(Number(b[2]) - Number(b[1]) <= 24 - 8 + 0.01); // top edge = width − two 4px corners
  // Two arcs, both at the top: the base is square.
  assert.equal((bars[0][3].match(/ A4 4/g) ?? []).length, 2);
});

test("the hover layer is opt-in, one group per category", () => {
  assert.ok(!renderChartSvg(line).includes("mzc-hit"));
  const svg = renderChartSvg(line, undefined, { hover: true });
  assert.equal([...svg.matchAll(/class="mzc-hit" data-i="(\d+)"/g)].map((m) => m[1]).join(), "0,1,2,3");
  // A crosshair and a dot per series, hidden until hovered.
  assert.match(svg, /<g class="mzc-hl" opacity="0" pointer-events="none"><line [^>]*\/><circle /);
  assert.ok(!renderChartSvg({ type: "pie", labels: ["a"], series: [{ name: "x", values: [1] }] }, undefined, { hover: true }).includes("mzc-hit"));
});

test("side-by-side bars keep a 2px gap between them", () => {
  const svg = renderChartSvg({ type: "bar", labels: ["a"], series: [{ name: "x", values: [5] }, { name: "y", values: [6] }] }, undefined, { width: 800 });
  // Each bar's left edge is its first arc's start minus the 4px corner; the right edge is where its top run ends plus 4.
  const [a, b] = [...svg.matchAll(/<path d="M([\d.]+) [\d.]+ H([\d.]+) A4 4/g)].map((m) => [Number(m[1]) - 4, Number(m[2]) + 4]);
  assert.equal(Math.round((b[0] - a[1]) * 100) / 100, 2);
});

test("trillions read as T", async () => {
  const { formatValue } = await import("../src/lib/chart.ts");
  assert.equal(formatValue(4.2e12), "4.2T");
  assert.equal(formatValue(4.2e9), "4.2B");
});
