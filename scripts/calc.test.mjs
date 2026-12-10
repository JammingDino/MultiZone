// The units calculator and the function evaluator behind graphs (`src/lib/calc.ts`).
import test from "node:test";
import assert from "node:assert/strict";
import { calcLines, compile } from "../src/lib/calc.ts";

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
