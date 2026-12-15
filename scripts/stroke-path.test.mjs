import test from "node:test";
import assert from "node:assert/strict";
import { strokeOutline, strokeQuick } from "../src/components/Board/strokePath.ts";
import { taperAt, widthAt } from "../src/lib/board.ts";

/** Collects the outline as polygons, and says how often they wind round a point. */
class Poly {
  loops = [];
  moveTo(x, y) { this.loops.push([[x, y]]); this.at = [x, y]; }
  lineTo(x, y) { this.loops.at(-1).push([x, y]); this.at = [x, y]; }
  quadraticCurveTo(cx, cy, x, y) { const [a, b] = this.at; for (let i = 1; i <= 8; i++) { const t = i / 8, u = 1 - t; this.lineTo(u * u * a + 2 * u * t * cx + t * t * x, u * u * b + 2 * u * t * cy + t * t * y); } }
  arc(x, y, r, a0, a1, back) { const n = 24, d = (back ? -1 : 1) * Math.abs(a1 - a0); for (let i = 1; i <= n; i++) this.lineTo(x + r * Math.cos(a0 + (d * i) / n), y + r * Math.sin(a0 + (d * i) / n)); }
  closePath() {}
  winds(x, y) {
    let w = 0;
    for (const l of this.loops) for (let i = 0; i < l.length; i++) {
      const [ax, ay] = l[i], [bx, by] = l[(i + 1) % l.length], side = (bx - ax) * (y - ay) - (x - ax) * (by - ay);
      if (ay <= y && by > y && side > 0) w++; else if (ay > y && by <= y && side < 0) w--;
    }
    return w;
  }
}
let seed = 7;
const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
const near = (p, x, y) => {
  let d = Infinity;
  for (let i = 0; i + 5 < p.length; i += 3) {
    const [ax, ay, bx, by] = [p[i], p[i + 1], p[i + 3], p[i + 4]], l = (bx - ax) ** 2 + (by - ay) ** 2, t = l ? Math.max(0, Math.min(1, ((x - ax) * (bx - ax) + (y - ay) * (by - ay)) / l)) : 0;
    d = Math.min(d, Math.hypot(x - ax - t * (bx - ax), y - ay - t * (by - ay)));
  }
  return d;
};

test("every sample of a stroke is inside its outline, whichever way it turns, and nothing well outside is", () => {
  for (let n = 0; n < 60; n++) {
    const w = 1 + rnd() * 12, sharp = n % 3, p = [];
    let a = rnd() * 6.3, x = 0, y = 0;
    for (let i = 0; i < 60; i++) { a += (rnd() - 0.5) * [0.4, 1.6, 6][sharp]; const s = rnd() * [8, 5, 10][sharp]; x += Math.cos(a) * s; y += Math.sin(a) * s; p.push(x, y, 0.2 + rnd() * 0.7); }
    const o = new Poly();
    strokeOutline(o, p, w, { live: true });
    for (let i = 1; i < 59; i++) { // on the curve: the middle of two samples
      const mx = (p[i * 3] + p[i * 3 + 3]) / 2, my = (p[i * 3 + 1] + p[i * 3 + 4]) / 2;
      assert.ok(o.winds(mx, my) !== 0, `stroke ${n}, sample ${i}: a hole in the line`);
    }
    for (let i = 0; i < 200; i++) {
      const q = [p[(i % 60) * 3] + (rnd() - 0.5) * 60, p[(i % 60) * 3 + 1] + (rnd() - 0.5) * 60];
      if (near(p, ...q) > widthAt(w, 1) / 2 + 2) assert.equal(o.winds(...q), 0, `stroke ${n}: paint outside the line`);
    }
  }
});

test("laid in two goes, a line covers what it does in one", () => {
  const p = [];
  for (let i = 0; i < 40; i++) p.push(i * 4, Math.sin(i / 4) * 20, 0.5);
  const two = new Poly(), one = new Poly();
  strokeOutline(one, p, 6, { live: true });
  strokeOutline(two, p, 6, { live: true, to: 16 });
  strokeOutline(two, p, 6, { live: true, from: 16 });
  for (let i = 0; i < 40; i++) for (const d of [-2.2, 0, 2.2]) assert.equal(!!one.winds(i * 4, p[i * 3 + 1] + d), !!two.winds(i * 4, p[i * 3 + 1] + d));
});

test("a dot is a dot", () => {
  const o = new Poly();
  strokeOutline(o, [5, 5, 0.5], 4);
  assert.ok(o.winds(5, 5) !== 0);
  assert.equal(o.winds(8, 5), 0);
  assert.ok(taperAt(0, 100, 4) < 1);
});

test("the first picture's quick line runs the same way, unbroken, and never a quarter of a pixel off in width", () => {
  for (const [n, scale] of [[2, 1], [3, 1], [40, 1], [40, 3]]) {
    const p = Array.from({ length: n }, (_, i) => [i * 5 + rnd() * 3, Math.sin(i) * 20, 0.2 + rnd() * 0.7]).flat(), runs = [], w = 4;
    let at = null, run = null;
    const to = (x, y) => { run.at.push([at, [x, y]]); at = [x, y]; };
    strokeQuick({ beginPath() { run = { at: [] }; }, moveTo(x, y) { if (at) assert.deepEqual([x, y], at, "a run begins where the last one ended"); at = [x, y]; }, lineTo: to, quadraticCurveTo: (_x, _y, x, y) => to(x, y), stroke() { runs.push({ ...run, w: this.lineWidth }); } }, p, w, scale);
    const pieces = runs.flatMap((r) => r.at.map((s) => ({ s, w: r.w })));
    assert.equal(pieces.length, n, "a piece a sample");
    assert.deepEqual([pieces[0].s[0], pieces.at(-1).s[1]], [[p[0], p[1]], [p[n * 3 - 3], p[n * 3 - 2]]]);
    let along = 0, total = 0;
    const d = (k) => Math.hypot(p[k * 3] - p[k * 3 - 3], p[k * 3 + 1] - p[k * 3 - 2]);
    for (let k = 1; k < n; k++) total += d(k);
    const half = Array.from({ length: n }, (_, k) => { if (k) along += d(k); return widthAt(w, p[k * 3 + 2]) * taperAt(along, total, w) / 2; });
    pieces.forEach((q, k) => { const a = k ? (half[k - 1] + half[k]) / 2 : half[0], b = k < n - 1 ? (half[k] + half[k + 1]) / 2 : half[k]; assert.ok(Math.abs(q.w - a - b) <= 0.25 / scale + 1e-9, `piece ${k} of ${n}: ${q.w} for ${a + b}`); });
  }
});
