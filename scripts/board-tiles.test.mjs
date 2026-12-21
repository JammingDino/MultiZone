import test from "node:test";
import assert from "node:assert/strict";

// A canvas that only remembers: enough to check what is painted, laid down and kept.
let made = 0, clock = 0, cost = 0;
const all = []; // every canvas made
performance.now = () => clock; // a frame is 4 ms, and painting a tile takes `cost`
const context = (c) => ({ canvas: c, setTransform() {}, clearRect() {}, save() {}, restore() {}, beginPath() {}, rect() {}, clip() {}, drawImage(...a) { (c.laid ??= []).push(a); } });
globalThis.document = { createElement: () => { made++; const c = { width: 0, height: 0, addEventListener(k, f) { (c.on ??= {})[k] = f; } }; all.push(c); c.getContext = () => (c.g ??= context(c)); return c; } };
globalThis.window = { setTimeout: () => 0, clearTimeout: () => {} };
const { BoardTiles } = await import("../src/components/Board/tiles.ts");
const { zoomAt } = await import("../src/lib/board.ts");

const set = () => {
  const painted = [], added = [], asked = { n: 0 }, main = { width: 1600, height: 1000 }, ctx = context(main);
  const t = new BoardTiles({ paint: (_g, box, r) => { clock += cost; painted.push({ box, r }); }, paintAdded: (_g, box, r) => added.push({ box, r }) }, () => asked.n++);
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

test("a board put to sleep, or closed, gives its canvases back", () => { // first: nothing else is open
  const s = set(), held = () => all.reduce((n, c) => n + c.width * c.height, 0);
  s.frame(V);
  assert.ok(held() >= 1600 * 1000, "the first picture");
  s.t.free();
  assert.equal(held(), 0, "closed on its first frame");
  const a = set(), b = set();
  for (const x of [a, b]) { x.settle(V); x.settle({ ...V, z: 2 }); }
  const two = held(), kept = 80 * 512 * 512;
  a.t.clear(); // out of sight
  assert.ok(held() <= two);
  a.frame(V);
  a.t.clear();
  b.t.clear();
  assert.ok(held() <= kept + 1, "only the tiles kept for the next board in view");
  a.t.free();
  assert.ok(held() <= two);
  b.t.free();
  assert.ok(held() <= 1, "the last one closed takes the spare tiles with it");
});

test("a still board is painted once, then only laid down", () => {
  const s = set();
  s.settle(V);
  s.whole(s.frame(V));
  assert.equal(s.painted.length, 0);
});

test("the first picture is painted in one pass; then tiles take its place a few a frame, with no hole, also while it is panned", () => {
  const s = set(), full = (laid) => { // the first picture is laid, clipped, under the cells still to come
    const shot = laid.find(([c]) => c.width === 1600);
    if (!shot) s.whole(laid);
    return shot;
  };
  cost = 1;
  const one = full(s.frame(V));
  assert.ok(one, "the first frame shows the one picture");
  assert.equal(s.painted.length, 1, "painted once, not a tile at a time");
  assert.deepEqual(s.painted[0].box, [-13, 40, 1587, 1040]);
  assert.deepEqual(one.slice(1), [0, 0, 1600, 1000]);
  const laid = s.frame({ ...V, x: V.x - 30 }), shot = full(laid); // panned on while it is up: the strip it does not hold comes first
  assert.ok(shot, "still up");
  assert.equal(laid.filter(([c, x, , w]) => c !== shot[0] && x < 1600 && x + w >= 1600).length, 3);
  s.settle(V);
  assert.equal(full(s.frame(V)), undefined);
  cost = 0;
  assert.equal(one[0].width, 0, "and its memory is given back");
});

test("a change while the first picture is up paints it again: it never shows what is no longer so", () => {
  const s = set();
  cost = 1;
  s.frame(V); s.frame(V);
  const laid = s.frame(V, { dirty: [[100, 100, 140, 130]], added: [] });
  assert.ok(laid.some(([c]) => c.width === 1600) && s.painted.some((p) => p.box[0] === -13 && p.box[2] === 1587), "the whole view again");
  cost = 0;
  s.settle(V);
  s.whole(s.frame(V));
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

test("a zoom hands the graphics card no more than it can draw meanwhile, however little of the clock here that takes", () => {
  const per = (ms) => { // frames `ms` apart: the most tiles begun in one, and how long until it is sharp
    const s = set(), step = () => { clock += ms - 4; return s.frame(end); }, end = { ...V, z: 1.2 };
    s.settle(V);
    let most = 0, n = 0;
    do { s.asked.n = 0; step(); most = Math.max(most, s.painted.length); n++; } while (s.asked.n && n < 200);
    s.t.free();
    return { most, took: n * ms };
  };
  const fast = per(4.17), slow = per(16.7);
  assert.ok(fast.most <= 4, `${fast.most} in a frame of 4 ms`);
  assert.ok(slow.most > fast.most && slow.most <= 14, `${slow.most} in a frame of 17 ms`); // fewer frames, more in each
  assert.ok(fast.took < 150 && slow.took < 150, `sharp after ${fast.took} and ${slow.took} ms`);
});

test("the pace of a zoom follows the graphics card: asked of it, and not guessed from late frames", async () => {
  // A card that takes `each` ms for a part of a tile, does them in turn, and says so of the marks put behind them.
  let each = 0, free = 0, gone = false, quiet = null;
  const card = { SIGNALED: 1, SYNC_STATUS: 2, fenceSync: () => ({ at: free }), getSyncParameter: (m) => (gone ? null : clock >= m.at ? 1 : 0), deleteSync() {}, flush() {}, isContextLost: () => gone };
  const plain = document.createElement, wait = window.setTimeout;
  let contexts = 0;
  document.createElement = () => { const c = plain(), g = c.getContext; c.getContext = (k) => (k === "webgl2" ? (contexts++, gone = false, card) : g()); return c; };
  window.setTimeout = (f) => { quiet = f; return 0; };
  Object.defineProperty(globalThis, "navigator", { value: { userAgent: "Chrome/131.0" }, configurable: true });
  const { BoardTiles: Tiles } = await import("../src/components/Board/tiles.ts?card"); // its own pace, not the other tests'
  const main = { width: 1600, height: 1000 }, ctx = context(main);
  let asked = false, given = 0, parts = 6;
  const src = { paint() {}, paintAdded() {}, inParts: () => { let k = 0; return () => { free = Math.max(free, clock) + each; given++; return ++k === parts; }; } };
  const t = new Tiles(src, () => (asked = true));
  /** Zoom to `z` with frames `ms` apart: how far behind the card came, and how long until it is sharp. */
  const zoom = (z, ms) => {
    let behind = 0, n = 0;
    do { asked = false; clock += ms; t.draw(ctx, { ...V, z }, 1, 1600, 1000, null); behind = Math.max(behind, free - clock); n++; } while (asked && n < 3000);
    for (let i = 0; i < 400 && quiet; i++) { const f = quiet; quiet = null; clock += 12; f(); } // what is painted in the quiet after it
    clock = Math.max(clock, free) + 500;
    return { behind, took: n * ms };
  };
  const swing = (ms, n = 6) => { let l; for (let i = 0; i < n; i++) l = zoom(i % 2 ? 1 : 1.2, ms); return l; };
  zoom(1, 4.17);
  assert.equal(contexts, 1, "one context, made in the quiet after the first picture");
  for (const ms of [4.17, 8.33, 16.7, 33.3]) {
    each = 0.4; const fast = swing(ms);
    assert.ok(fast.behind < Math.max(12, 2 * ms) && fast.took < 200, `a fast card, ${ms} ms a frame: ${JSON.stringify(fast)}`);
    each = 3; swing(ms, 2); const slow = zoom(1.2, ms); zoom(1, ms); // a card eight times slower: learnt in a zoom or two
    assert.ok(slow.behind < 60 && slow.took < 1100, `a slow card, ${ms} ms a frame: ${JSON.stringify(slow)}`);
    each = 0.4; const again = swing(ms);
    assert.ok(again.took <= fast.took * 1.2, `fast again, ${ms} ms a frame: ${again.took} after ${fast.took} ms`);
  }
  // A long script, a hidden tab: the card was through long before it was asked.
  const before = swing(4.17).took;
  for (let i = 0; i < 20; i++) { t.draw(ctx, { ...V, z: 1.2 }, 1, 1600, 1000, null); clock += i % 2 ? 60 : 5000; }
  for (let i = 0; i < 20; i++) { t.draw(ctx, { ...V, z: 1 }, 1, 1600, 1000, null); clock += i % 2 ? 60 : 5000; }
  assert.ok(zoom(1.2, 4.17).took <= before * 1.2, "no slower after frames that came late for another reason");
  each = 40; parts = 40; // far too slow, and a great deal to paint: it still ends
  zoom(1, 4.17);
  const worst = zoom(1.2, 4.17);
  assert.ok(worst.took < 2000, `sharp after ${worst.took} ms`); // 480 parts: at the pace of a slow card, over 2.5 s
  each = 0.4; parts = 6; gone = true; // the card is reset: it is asked anew, from the start
  swing(4.17);
  assert.equal(contexts, 2);
  assert.ok(zoom(1.2, 4.17).took <= before * 1.2);
  t.free();
  document.createElement = plain; window.setTimeout = wait;
  assert.ok(given > 0);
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

test("a tile not on show is painted a part at a time, shown only once whole, and begun again when the board changes under it", () => {
  let epoch = 0, calls = 0;
  const drawn = new Map(), main = { width: 1600, height: 1000 }, ctx = context(main), src = { // a canvas is whole once it has had all five parts of one epoch
    paint: (g) => drawn.set(g.canvas, { epoch, part: 5 }), paintAdded() {},
    inParts: () => { const e = epoch; let part = 0; return (g) => { calls++; if (e !== epoch) return null; clock += 1; drawn.set(g.canvas, { epoch: e, part: ++part }); return part === 5; }; },
  };
  const t = new BoardTiles(src, () => {});
  const frame = (v, ch = null) => {
    if (ch) epoch++;
    clock += 4; main.laid = [];
    const n = calls;
    t.draw(ctx, v, 1, 1600, 1000, ch);
    for (const [c] of main.laid) assert.deepEqual(drawn.get(c), { epoch: drawn.get(c).epoch, part: 5 }, "only whole pictures are laid down");
    return calls - n;
  };
  for (let i = 0; i < 80; i++) frame(V);
  let v = V, most = 0;
  for (let i = 0; i < 120; i++) { if (i < 20) v = zoomAt(v, 800, 500, 1.04); most = Math.max(most, frame(v, i % 9 === 8 ? { dirty: [[100, 100, 140, 130]], added: [] } : null)); }
  assert.ok(most < 30, `${most} parts in one frame`);
  assert.ok(main.laid.every(([c]) => drawn.get(c).part === 5) && main.laid.every((l) => Math.abs(l[3] - 512) <= 1), "ends sharp");
  t.free();
});

test("what a view wanted in the quiet is given up when the board moves on", () => {
  const w = globalThis.window, timers = new Map(); let id = 0;
  globalThis.window = { setTimeout: (f) => (timers.set(++id, f), id), clearTimeout: (n) => timers.delete(n) };
  try {
    const s = set(), far = { x: 13, y: -40, z: 0.1 };
    s.settle(far);
    assert.equal(timers.size, 1, "the tiles round the view wait for a quiet moment");
    for (const z of [1, 2, 3]) { s.asked.n = 0; s.frame({ ...V, z }); assert.ok(s.asked.n, "still to be made sharp"); assert.equal(timers.size, 0); }
    s.settle({ ...V, z: 3 });
    assert.equal(timers.size, 1, "and for the view it came to, once that is whole");
  } finally { globalThis.window = w; }
});
