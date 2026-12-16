import test from "node:test";
import assert from "node:assert/strict";

const { Held, carries } = await import("../src/lib/boardHeld.ts");
const { deltaOf, joinPages, packDelta, splitPages } = await import("../src/lib/boardPages.ts");
const { bounds, hits, inLasso, moveItem, strokeBox } = await import("../src/lib/board.ts");

const line = (k, more = {}) => ({ t: "stroke", c: "ink", w: 2.2, p: [k * 10, 5, 0.5, k * 10 + 4.5, 9.25, 0.4, k * 10 + 7, 3, 0.6], ...more });
const many = Array.from({ length: 60 }, (_, k) => line(k));
/** What the app does with a delta (commands/boards.rs `spliced`). */
const splice = (was, d) => d.flatMap((x) => (Array.isArray(x) ? was.slice(x[0], x[0] + x[1]) : typeof x === "string" ? JSON.parse(`[${x}]`) : [x]));

test("a save says only what changed, and says all of it", () => {
  const was = many, add = line(99), moved = moveItem(was[7], 3, 4);
  assert.deepEqual(deltaOf(was, [...was, add]), [[0, 60], add]);
  assert.deepEqual(deltaOf(was, was), [[0, 60]]);
  assert.deepEqual(deltaOf(was, []), []);
  assert.deepEqual(deltaOf([], [add]), [add]);
  let seed = 7; const rnd = (n) => (seed = (seed * 16807) % 2147483647) % n;
  let server = was, here = was;
  for (let round = 0; round < 200; round++) { // anything at all done between saves
    for (let k = rnd(4); k >= 0; k--) {
      const i = rnd(Math.max(1, here.length)), what = rnd(6);
      here = what === 0 ? [...here, line(rnd(900))] : what === 1 ? here.filter((_, j) => j !== i) : what === 2 ? here.map((it, j) => (j === i ? moveItem(it, 1, 2) : it))
        : what === 3 ? [...here.filter((_, j) => j !== i), ...here.slice(i, i + 1)] : what === 4 ? [...here.slice(0, i), ...here.slice(i, i + 1), ...here.slice(i)] : was;
    }
    const d = JSON.parse(JSON.stringify(deltaOf(server, here)));
    assert.deepEqual(JSON.parse(JSON.stringify(splice(server, d))), JSON.parse(JSON.stringify(here)));
    server = here;
  }
  assert.ok(JSON.stringify(deltaOf(was, was.map((it) => (it === was[7] ? moved : it)))).length < 200);
});

test("many changes are written out a little at a time, and all of them", async () => {
  const was = Array.from({ length: 3000 }, (_, k) => line(k)), now = [...was.map((it, i) => (i % 3 && i > 900 ? moveItem(it, 1, 1) : it)), line(7)];
  let rests = 0;
  const d = await packDelta(deltaOf(was, now), async () => { rests++; });
  assert.ok(d.every((x) => Array.isArray(x) || typeof x === "string"));
  assert.deepEqual(splice(was, d), JSON.parse(JSON.stringify(now)));
  assert.ok(rests >= 0);
  const few = deltaOf(was, [...was, line(8)]);
  assert.equal(await packDelta(few, () => assert.fail("no need to wait")), few);
});

test("what is on another page is the same item at every save", () => {
  const pages = [{ id: "a", name: "" }, { id: "b", name: "" }], lists = [[line(1), line(2, { pg: "gone" })], [line(3), line(4, { pg: "b" })]];
  const one = joinPages(lists, pages), two = joinPages(lists.map((l) => [...l]), pages);
  assert.deepEqual(one.map((i) => i.pg), [undefined, undefined, "b", "b"]);
  one.forEach((it, i) => assert.equal(it, two[i]));
  assert.ok(!("pg" in one[1]));
  assert.deepEqual(splitPages(one, pages), [[lists[0][0], line(2)], [line(3, { pg: "b" }), lists[1][1]]]);
  assert.equal(joinPages([[lists[1][0]], []], [pages[1], pages[0]])[0], lists[1][0]);
  const there = joinPages([[], [one[0]]], [pages[1], { id: "c", name: "" }])[1 - 1];
  assert.equal(there.pg, "c", "moved to another page since");
});

test("a moved line's points are there whoever asks, and once", () => {
  const a = line(3), b = moveItem(a, 10, 20), c = moveItem(b, -3, 1);
  assert.deepEqual(strokeBox(b), bounds(a).map((v, i) => v + (i % 2 ? 20 : 10)));
  assert.deepEqual(JSON.parse(JSON.stringify(c)), { ...a, p: [37, 26, 0.5, 41.5, 30.25, 0.4, 44, 24, 0.6] });
  assert.deepEqual({ ...b }.p, [40, 25, 0.5, 44.5, 29.25, 0.4, 47, 23, 0.6]);
  assert.equal(b.p, b.p);
  assert.ok(Object.keys(b).includes("p"));
  assert.ok(hits(b, 40, 25, 1) && !hits(b, 30, 5, 1));
  const box = bounds(a); box[0] = -999;
  assert.notEqual(bounds(a)[0], -999, "a box handed out is the caller's own");
});

test("a lasso takes a line by any of its points inside", () => {
  const poly = [[9, 4], [12, 4], [12, 6], [9, 6]];
  assert.deepEqual(inLasso(many, poly), [many[1]]);
  assert.deepEqual(inLasso(many, [[700, 0], [800, 0], [800, 50]]), []);
  const back = { t: "note", x: 100, y: 100, w: -80, h: -40, s: "", bg: "#fff" }; // an agent may give a size the wrong way round
  assert.deepEqual(inLasso([back], [[10, 50], [30, 50], [30, 70], [10, 70]]), [back]);
});

test("many dragged together are where the hand is for whoever asks", () => {
  const h = new Held(), ids = new Set(many.map((_, i) => i).filter((i) => i !== 5));
  h.current = many;
  assert.equal(h.current, many);
  assert.ok(carries(many, ids) && !carries(many, new Set([1, 2])));
  h.move(many, ids, 4, 5);
  assert.equal(h.carry.from, many);
  const now = h.current;
  assert.equal(now[5], many[5]);
  assert.deepEqual(now[6].p, moveItem(many[6], 4, 5).p);
  assert.equal(h.current, now, "asked again: the same list");
  assert.ok(h.carry, "and still being carried");
  h.move(many, ids, 8, 5);
  assert.deepEqual(h.current[6].p, moveItem(many[6], 8, 5).p);
  h.current = many; // let go, or a second finger came down
  assert.ok(!h.carry && h.current === many);
  // Anything that would do more than move: one by one, as before.
  const box = (more) => ({ t: "shape", k: "rect", c: "ink", w: 2, x1: 0, y1: 0, x2: 9, y2: 9, ...more });
  assert.ok(carries([...many, box({})], ids));
  for (const x of [box({ k: "arrow", a: "q" }), box({ k: "line", r: "elbow" }), { t: "symbol" }, { t: "dim", ar: ["q", 0, 0] }]) assert.ok(!carries([...many, x], ids), x.t);
  const on = (x) => carries([...many, x], new Set([...ids, many.length]));
  assert.ok(on(box({})) && !on(box({ ln: "board:x" })) && !on({ t: "math", s: "x" }) && !on({ t: "text", s: "so $x$ is", size: 12 }) && on({ t: "note", s: "plain" }));
});

test("what was put down is remembered, also when letting go puts the old list back first", () => {
  const from = [{ t: "text", c: "ink", x: 0, y: 0, size: 18, s: "a" }, { t: "text", c: "ink", x: 9, y: 9, size: 18, s: "b" }], h = new Held();
  h.current = from;
  h.move(from, new Set([0]), 5, 6);
  const to = h.current;
  h.current = from;
  h.current = to;
  assert.equal(h.carry, null);
  assert.equal(h.landed.made, to);
  assert.deepEqual([h.landed.dx, h.landed.dy, to[0].x, to[0].y], [5, 6, 5, 6]);
  h.move(to, new Set([1]), 1, 1);
  h.current = to; // put back, never asked for
  assert.equal(h.landed.made, to, "not a landing");
});
