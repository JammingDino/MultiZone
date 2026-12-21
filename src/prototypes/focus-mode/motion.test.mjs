import assert from "node:assert/strict";
import test from "node:test";
import { Run, between } from "./motion.ts";
const run = (hz) => { const r = new Run(); r.goal = 1; let n = 0, top = 0; while (r.step(1 / hz) && n < 9999) { n++; top = Math.max(top, r.p); } return { t: n / hz, top }; };
test("a focus ends in time, never overshoots, and lasts the same at 60 and 240 Hz", () => {
  const a = run(60), b = run(240);
  assert.ok(a.top <= 1 && b.top <= 1); assert.ok(b.t < 0.6); assert.ok(Math.abs(a.t - b.t) < 0.03, `${a.t} ${b.t}`);
});
test("turned round half way it carries on from where it is and comes home", () => {
  const r = new Run(); r.goal = 1; for (let i = 0; i < 20; i++) r.step(1 / 240);
  const at = r.p; r.goal = 0; r.step(1 / 240); assert.ok(Math.abs(r.p - at) < 0.05); while (r.step(1 / 240)); assert.equal(r.p, 0);
});
test("the ends of a move are the two views themselves", () => {
  const a = { x: 10, y: 20, z: 0.5 }, b = { x: -300, y: -80, z: 1.4 }, c = { x: 400, y: 300 };
  for (const [t, v] of [[0, a], [1, b]]) { const m = between(a, b, c, t); for (const k of ["x", "y", "z"]) assert.ok(Math.abs(m[k] - v[k]) < 1e-9); }
});
