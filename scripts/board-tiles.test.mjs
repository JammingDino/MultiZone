import test from "node:test";
import assert from "node:assert/strict";

// A canvas that only remembers: enough to check what is painted, laid down and kept.
let made = 0, clock = 0;
const all = []; // every canvas made
performance.now = () => clock; // a frame is 4 ms, and painting takes no time
const context = (c) => ({ canvas: c, setTransform() {}, clearRect() {}, save() {}, restore() {}, beginPath() {}, rect() {}, clip() {}, drawImage(...a) { (c.laid ??= []).push(a); } });
globalThis.document = { createElement: () => { made++; const c = { width: 0, height: 0, addEventListener(k, f) { (c.on ??= {})[k] = f; } }; all.push(c); c.getContext = () => (c.g ??= context(c)); return c; } };
globalThis.window = { setTimeout: () => 0, clearTimeout: () => {} };
const { BoardTiles } = await import("../src/components/Board/tiles.ts");
const { zoomAt } = await import("../src/lib/board.ts");

const set = () => {
  const painted = [], added = [], asked = { n: 0 }, main = { width: 1600, height: 1000 }, ctx = context(main);
  const t = new BoardTiles({ paint: (_g, box, r) => painted.push({ box, r }), paintAdded: (_g, box, r) => added.push({ box, r }) }, () => asked.n++);
  const frame = (v, ch = null, end) => { clock += 4; painted.length = added.length = 0; main.laid = []; t.draw(ctx, v, 1, 1600, 1000, ch, end); return main.laid; };
  /** The laid tiles cover the whole view, with no gap and no overlap. */
  const whole = (laid) => {
    let area = 0;
    for (const [, x, y, w, h] of laid) {
      assert.ok([x, y, w, h].every(Number.isInteger));
      area += Math.max(0, Math.min(1600, x + w) - Math.max(0, x)) * Math.max(0, Math.min(1000, y + h) - Math.max(0, y));
    }
    assert.equal(area, 1600 * 1000);
  };
  const settle = (v) => { for (let i = 0; i < 60; i++) { asked.n = 0; frame(v); if (!asked.n) return i; } assert.fail("never settled"); };
  return { t, painted, added, asked, frame, whole, settle };
};
const V = { x: 13, y: -40, z: 1 };

test("a still board is painted once, then only laid down", () => {
  const s = set();
  s.settle(V);
  s.whole(s.frame(V));
  assert.equal(s.painted.length, 0);
});

test("a pan paints only what came into view, and tiles are used again", () => {
  const s = set();
  s.settle(V);
  s.frame({ ...V, x: V.x - 700 });
  assert.ok(s.painted.length > 0 && s.painted.length <= 4, `${s.painted.length} tiles`);
  const before = made;
  for (let i = 0; i < 40; i++) s.settle({ ...V, x: V.x - 400 * i });
  assert.ok(made - before < 40, `${made - before} new canvases for 40 screens`);
});

test("a change paints only the part it touched; something added on top is painted alone", () => {
  const s = set();
  s.settle(V);
  s.frame(V, { dirty: [[100, 100, 140, 130]], added: [] });
  assert.equal(s.painted.length, 1);
  const b = s.painted[0].box;
  assert.ok(b[2] - b[0] <= 60 && b[3] - b[1] <= 50);
  s.frame(V, { dirty: [], added: [[700, 300, 720, 310]] });
  assert.equal(s.painted.length, 0);
  assert.equal(s.added.length, 1);
});

test("a zoom never leaves a hole, and ends sharp", () => {
  const s = set();
  s.settle(V);
  let v = V;
  for (let i = 0; i < 40; i++) { v = zoomAt(v, 800, 500, 1.04); s.whole(s.frame(v)); }
  s.settle(v);
  const laid = s.frame(v);
  s.whole(laid);
  assert.ok(laid.every((l) => Math.abs(l[3] - 512) <= 1));
});

test("a glide's sharp set is painted for where it will stop", () => {
  const s = set(), end = zoomAt(V, 800, 500, 1.4);
  s.settle(V);
  s.frame(zoomAt(V, 800, 500, 1.1), null, end);
  assert.ok(s.painted.length > 0 && s.painted.every((p) => p.r === end.z));
});

test("tiles emptied by a reset of the graphics card are painted again", () => {
  const s = set();
  s.settle(V);
  asks(s);
  for (const c of all) c.on?.contextrestored?.();
  assert.ok(s.asked.n > 0, "a frame is asked for");
  s.frame(V);
  assert.ok(s.painted.length > 0);
  s.settle(V);
  s.whole(s.frame(V));
});
const asks = (s) => { s.asked.n = 0; };
