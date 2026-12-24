// A model's chart colour and plot formula are used as a colour and a formula, or not at all (src/lib/chart.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { isFormula, readChartTheme, renderChartSvg, seriesColor, toChartData } from "../src/lib/chart.ts";

test("a colour that is not a colour falls back to the palette", () => {
  const svg = renderChartSvg(toChartData({ type: "bar", labels: ["a"], series: [{ name: "s", values: [1], color: 'red"/><b x="' }] }));
  assert.doesNotMatch(svg, /<b/);
  const theme = readChartTheme();
  assert.equal(seriesColor(theme, 0, "url(https://a.test/p.png)"), theme.accent);
  for (const c of ["#4f9cf9", "tomato", "rgb(1, 2, 3)", "rgba(1,2,3,.5)", "hsl(120deg 50% 40% / 0.5)"]) assert.equal(seriesColor(theme, 0, c), c);
});

test("a formula holds no text and no lists", () => {
  for (const f of ["x^2 + 3*sin(x)", "exp(-x) >= 1 ? x : 0", "PI*x"]) assert.ok(isFormula(f), f);
  for (const f of ['["x"]', "'x'", "`x`", 5]) assert.ok(!isFormula(f), String(f));
});
