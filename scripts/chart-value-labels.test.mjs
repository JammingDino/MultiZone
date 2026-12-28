// Values printed above vertical bars (src/lib/chart.ts).

import test from "node:test";
import assert from "node:assert/strict";
import { renderChartSvg } from "../src/lib/chart.ts";

// The y of the last text reading `label`: ticks come first, then the bars' values.
const y = (svg, label) => Number([...svg.matchAll(new RegExp(`<text x="[^"]*" y="([^"]*)"[^>]*>${label}</text>`, "g"))].at(-1)[1]);

test("the tallest bar's value clears the title", () => {
  const svg = renderChartSvg({ type: "bar", title: "Windows", unit: "%", labels: ["a", "b"], series: [{ name: "Peak", values: [100, 40] }] });
  // Title baseline 17 at 13px, so a 10.5px label needs its baseline past ~17 + 3 + 10.5.
  assert.ok(y(svg, "100%") >= 31, `label baseline ${y(svg, "100%")}`);
});

test("bars without value labels keep the full plot", () => {
  const many = Array.from({ length: 20 }, (_, i) => String(i));
  const svg = renderChartSvg({ type: "bar", title: "T", unit: "%", labels: many, series: [{ name: "x", values: many.map((_, i) => i * 5) }] });
  assert.ok(!svg.includes(">95%<"));
  assert.equal(y(svg, "100%"), 30 + 3.5); // the top tick sits at the plot's top, title room + 4
});

test("percent ticks get a gutter wide enough for their glyphs", () => {
  const svg = renderChartSvg({ type: "line", unit: "%", labels: ["a", "b"], series: [{ name: "x", values: [10, 60] }] });
  // "60%" renders about 23px wide at 10.5px; its right-anchored x must leave that much room.
  assert.ok(Number(svg.match(/<text x="([^"]*)"[^>]*text-anchor="end">60%</)[1]) >= 23);
});

test("a line chart starts its axis at 0 only when asked", () => {
  const data = { type: "line", unit: "%", labels: ["a", "b"], series: [{ name: "x", values: [20, 60] }] };
  assert.ok(!renderChartSvg(data).includes(">0%<"));
  assert.ok(renderChartSvg({ ...data, zero: true }).includes(">0%<"));
});
