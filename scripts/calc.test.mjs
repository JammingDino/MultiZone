// The units calculator and the function evaluator behind graphs (`src/lib/calc.ts`).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { calcLines, compile, walkLines } from "../src/lib/calc.ts";

const run = (...lines) => calcLines(lines.join("\n")).map((l) => l.err ?? l.out);

test("sums keep the unit they were written in, check dimensions and convert", () => {
  assert.deepEqual(run("5 km + 300 m", "1 h to min", "2 in to mm", "5 km to m", "100 km / 2 h"), ["5.3 km", "60 min", "50.8 mm", "5000 m", "50 km/h"]);
  assert.deepEqual(run("F = 2 kN", "L = 3 m", "M = F*L", "M to N m"), ["2 kN", "3 m", "6 kN·m", "6000 N·m"]);
  assert.deepEqual(run("5 m + 3 s", "5 m to s", "sin(5 m)"), ["can't add s to m", "can't convert m to s", "sin needs a plain number, not m"]);
});

test("plain arithmetic, precedence, implicit multiplication and the fall-backs to SI", () => {
  assert.deepEqual(run("3 * 4 + 2^3", "-2^2", "2(3+4)", "sqrt(9 m^2)", "sin(30 deg)", "pi"), ["20", "-4", "14", "3 m", "0.5", "3.14159"]);
  assert.deepEqual(run("12 V / 4 ohm", "3 A * 4 ohm", "2 kg * 9.81 m/s^2 * 2 m"), ["3 V/ohm", "12 A·ohm", "39.24 kg·m/s^2·m"]);
  assert.deepEqual(run("# a comment", "", "x = 4", "ans * 2", "bogus + 1"), ["", "", "4", "8", `I don't know "bogus"`]);
});

test("a graph's curve is a plain number of x; units or garbage are NaN", () => {
  const f = compile("y = x^2/4 - 3");
  assert.equal(f({ x: 4 }), 1);
  assert.equal(compile("sin(x)", true)({ x: 90 }), 1, "degrees when asked");
  assert.ok(Math.abs(compile("e^(-x/2) cos(3x)")({ x: 0 }) - 1) < 1e-12);
  assert.ok(Number.isNaN(compile("5 m")({})) && Number.isNaN(compile("1 +")({ x: 1 })) && Number.isNaN(compile("tan(")({})));
  assert.equal(compile("sqrt(x)")({ x: -1 }) !== compile("sqrt(x)")({ x: -1 }), true, "NaN where undefined");
});

test("a negative exponent works (2^-2, x^-1 in a graph)", () => {
  assert.deepEqual(run("2^-2"), ["0.25"]);
  assert.equal(compile("x^-1")({ x: 4 }), 0.25);
});

test("complex numbers: i, roots of negatives, polar form, re/im/arg/conj, with units", () => {
  assert.deepEqual(run("sqrt(-4)", "(3+4i)*(1-2i)", "abs(3+4i)", "1/(1+i)", "i^2", "conj(2+3i)", "re(2+3i)", "arg(i)"),
    ["2i", "11 − 2i", "5", "0.5 − 0.5i", "-1", "2 − 3i", "2", "1.5708"]);
  assert.deepEqual(run("10∠90°", "Z = 4 ohm + 3i ohm", "abs(Z)", "e^(i*pi)"), ["10i", "(4 + 3i) ohm", "5 ohm", "-1"]);
  assert.ok(Number.isNaN(compile("sqrt(x)")({ x: -1 })), "a graph plots only real values");
});

test("matrices: literals, products, det, inv, transpose, powers and A \\ b", () => {
  assert.deepEqual(run("A = [1, 2; 3, 4]", "det(A)", "inv(A)", "Aᵀ", "A*A", "A^2", "2A", "A + [1, 0; 0, 1]", "trace(A)"),
    ["[1, 2; 3, 4]", "-2", "[-2, 1; 1.5, -0.5]", "[1, 3; 2, 4]", "[7, 10; 15, 22]", "[7, 10; 15, 22]", "[2, 4; 6, 8]", "[2, 2; 3, 5]", "5"]);
  assert.deepEqual(run("[2, 1; 1, 3] \\ [3; 5]", "[1, 2; 3, 4]^-1 * [1, 2; 3, 4]", "[1, 2] * [1, 2]", "det([1, 2; 2, 4])", "inv([1, 2; 2, 4])", "[1, 2; 3]", "[1 m, 2]"),
    ["[0.8; 1.4]", "[1, 0; 0, 1]", "can't multiply a 1×2 matrix by a 1×2", "0", "that matrix has no inverse (its determinant is 0)", "each row of a matrix needs as many numbers", "a matrix holds plain numbers"]);
});

test("calculus, worked out numerically as the original's calc tab; and a list's statistics", () => {
  assert.deepEqual(run("x = 3", "d/dx(x^2)"), ["3", "6"], "the slope at the x set above");
  assert.deepEqual(run("diff(x^3, x = 2)"), ["12"]);
  assert.match(run("d/dx(x^2)")[0], /set x first/);
  assert.deepEqual(run("int(x^2, x, 0, 3)"), ["9"]);
  assert.deepEqual(run("∫(exp(-x), x, 0, inf)"), ["1"], "an infinite end");
  assert.deepEqual(run("int(2 N, x, 0 m, 3 m)"), ["6 J"], "units carry: newtons over metres are joules");
  assert.deepEqual(run("lim(sin(x)/x, x = 0)"), ["1"]);
  assert.deepEqual(run("solve(x^2 = 4, x)"), ["x = -2, 2"]);
  assert.deepEqual(run("solve(2x + 3 = 11, x)"), ["4"]);
  assert.match(run("solve(x^2 = -1, x)")[0], /no real x/);
  assert.deepEqual(run("mean([1, 2, 3, 4])", "median([3, 1, 2])", "std([2, 4, 4, 4, 5, 5, 7, 9])", "sum([1, 2, 3])", "max([1, 5, 2])"), ["2.5", "2", "2.13809", "6", "5"]);
});

test("Copy as LaTeX: a calc block's lines aligned, its names italic, units upright; fractions and roots set", async () => {
  const { texOf, calcLatex, latexOf } = await import("../src/lib/calc.ts");
  assert.equal(texOf("sqrt(b^2 - 4*a*c)/(2*a)"), "\\frac{\\sqrt{{b}^{2} - 4 \\cdot a \\cdot c}}{2 \\cdot a}");
  assert.equal(texOf("5 km + 300 m"), "5\\,\\mathrm{km} + 300\\,\\mathrm{m}");
  assert.equal(texOf("int(x^2, x, 0, 3)"), "\\int_{0}^{3} {x}^{2}\\,dx");
  assert.equal(calcLatex("F = 2 kN\nL = 3 m\nM = F*L"), "\\begin{aligned}\nF &= 2\\,\\mathrm{kN} \\\\\nL &= 3\\,\\mathrm{m} \\\\\nM &= F \\cdot L = 6\\,\\mathrm{kN} \\cdot \\mathrm{m}\n\\end{aligned}");
  assert.equal(latexOf({ t: "graph", fns: ["x^2", "sin(x)"] }), "y = {x}^{2},\\quad y = \\sin\\left(x\\right)");
  assert.equal(latexOf({ t: "text", s: "plain words" }), null, "only calc blocks, graphs and maths");
});

test("Up and Down on the last line walk back through the lines above, as a shell does", () => {
  const t = "F = 2 kN\n\nF*3 m\n";
  const a = walkLines(t, null, true);
  assert.deepEqual(a, { text: "F = 2 kN\n\nF*3 m\nF*3 m", walk: 1 });
  const b = walkLines(a.text, a.walk, true);
  assert.deepEqual(b, { text: "F = 2 kN\n\nF*3 m\nF = 2 kN", walk: 0 });
  assert.deepEqual(walkLines(b.text, b.walk, true), b, "it stops at the first");
  const c = walkLines(walkLines(b.text, 0, false).text, 1, false);
  assert.deepEqual(c, { text: t, walk: null }, "past the newest, the line is empty again");
  assert.equal(walkLines(t, null, false), null, "Down with no walk moves the caret");
  assert.equal(walkLines("5 + 3", null, true), null, "nothing above");
});

test("a 3D graph is a shaded surface in an open box, far quads first", async () => {
  const { surface3, sampleSurface } = await import("../src/lib/graph.ts");
  const g = { fns: ["sin(x)*cos(y)"], x0: -3, x1: 3, y0: -3, y1: 3, x: 0, y: 0, w: 400, h: 300 };
  const s = sampleSurface(g);
  assert.ok(s.z0 < -0.9 && s.z1 > 0.9, "z follows the surface");
  const p = surface3(g);
  assert.equal(p.quads.length, 32 * 32);
  assert.equal(p.edges.length, 9, "twelve edges less the three at the corner nearest the eye");
  assert.ok(p.quads.every((q, i) => i === 0 || q.depth >= p.quads[i - 1].depth), "painted far to near");
  assert.ok(p.quads.every((q) => q.pts.every((v, i) => (i % 2 ? v >= 0 && v <= 300 : v >= 0 && v <= 400))), "inside the graph's box");
  assert.deepEqual(p.axes.map((a) => a.text), ["x", "y", "z"]);
  assert.equal(surface3({ ...g, w: 20 }), null, "too small to draw");
});

test("powers inside powers are read once each", () => {
  // At 28 levels the old reader took 2^28 passes: the board froze.
  const deep = Array.from({ length: 28 }).reduce((s) => `1^(${s})^1`, "1");
  const t = Date.now();
  assert.deepEqual(run(deep), ["1"]);
  assert.ok(Date.now() - t < 2000);
  assert.deepEqual(run("2^3^2", "2^-3^2", "2^(1+1)^3"), ["512", "0.00195313", "256"]);
});

test("the sums both calculators must answer alike (src-tauri/src/calc.rs reads the same file)", () => {
  for (const sheet of JSON.parse(readFileSync(new URL("../src/lib/calc-cases.json", import.meta.url), "utf8"))) {
    assert.deepEqual(run(...sheet.map((l) => l[0])), sheet.map((l) => l[1]));
  }
});

test("a line that would take hours is given up, and a graph of one after its first point", () => {
  const slow = "int(int(int(int(sin(a b c x), x, 0, 9), a, 0, 9), b, 0, 9), c, 0, 9)";
  const t = Date.now(), f = compile(`x ${slow}`);
  assert.deepEqual(run(slow, "1 + 1"), ["that takes too long to work out here", "2"]);
  for (let x = 0; x < 400; x++) assert.ok(Number.isNaN(f({ x })));
  assert.ok(Date.now() - t < 20000);
  assert.deepEqual(run("(".repeat(20000)), ["too deeply nested"]);
});

test("Copy as LaTeX: a formula nested thousands deep goes as it was typed, and doesn't throw (T490)", async () => {
  const { texOf, latexOf } = await import("../src/lib/calc.ts");
  for (const [open, close] of [["(", ")"], ["-", ""], ["sqrt(", ")"], ["[", "]"], ["2^(", ")"]]) {
    const src = open.repeat(20000) + "1" + close.repeat(20000);
    assert.equal(texOf(src), `\\text{${src.replace(/\^/g, "\\^")}}`, open);
    assert.ok(latexOf({ t: "text", calc: true, s: src }));
  }
  assert.match(texOf("(".repeat(90) + "1" + ")".repeat(90)), /^\\left\(/, "what the calculator itself takes is still set");
});
