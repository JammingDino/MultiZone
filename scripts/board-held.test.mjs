import test from "node:test";
import assert from "node:assert/strict";

const { Held, carries } = await import("../src/lib/boardHeld.ts");
const { applySteps, deltaOf, joinPages, packDelta, splitPages } = await import("../src/lib/boardPages.ts");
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

test("a tab takes in the app's steps since its revision, keeping what stayed as it was", () => {
  const was = many, add = line(99), moved = moveItem(was[7], 3, 4), a = [...was, add], b = a.map((it) => (it === was[7] ? moved : it)).filter((it) => it !== was[3]);
  const steps = [deltaOf(was, a), deltaOf(a, b)].map((d) => JSON.parse(JSON.stringify(d))); // as the app sends them
  const got = applySteps(was, steps);
  assert.deepEqual(JSON.parse(JSON.stringify(got)), JSON.parse(JSON.stringify(b)));
  assert.ok(got.filter((it) => was.includes(it)).length === 58, "every item that stayed is the very same object");
  assert.equal(applySteps(was, []), was);
  for (const bad of [[[0, 61]], [[-1, 2]], [[59, 2]], [[0.5, 1]]]) assert.equal(applySteps(was, [bad]), null, JSON.stringify(bad));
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

// Much turned or resized at once (lift.ts): the list worked out late is the list worked out at once, and the pictures' maths fits it.
{
  const { Held: H, after, undoing, boxBy, alongWith, bandsOf, rimOf, rimBox, muchInk, restOf } = await import("../src/lib/boardHeld.ts");
  const { scaleItem, strokeTo, relink, unionBox } = await import("../src/lib/board.ts");
  const { rotateAbout, turnItems } = await import("../src/lib/boardStyle.ts");
  const mixed = [
    ...Array.from({ length: 50 }, (_, k) => line(k, k % 7 ? {} : { e: true, w: 14 })),
    { t: "shape", id: "a", k: "rect", c: "ink", w: 3, x1: 0, y1: 40, x2: 80, y2: 90, s: "Start" },
    { t: "shape", id: "b", k: "ellipse", c: "ink", w: 2, x1: 200, y1: 40, x2: 280, y2: 90, rot: 0.3 },
    { t: "shape", k: "arrow", c: "ink", w: 2, x1: 0, y1: 0, x2: 1, y2: 1, a: "a", b: "b" },
    { t: "note", id: "n", x: 100, y: 0, w: 120, h: 80, s: "a note", bg: "#ffe58a" }, line(0, { c: "#e5484d", p: [120, 30, 0.5, 160, 40, 0.5] }),
    { t: "text", x: 10, y: 120, size: 20, c: "ink", s: "so $x^2$" }, { t: "math", id: "m", c: "ink", x: 300, y: 10, size: 24, s: "\\frac{a}{b}" },
    { t: "symbol", id: "r", kind: "resistor", c: "ink", x: 320, y: 80, w: 80, h: 30 }, { t: "dim", c: "ink", w: 2, x1: 0, y1: 40, x2: 80, y2: 40, off: -10, ar: ["a", 0, 0], br: ["a", 1, 0] },
  ];
  const eager = (it, sx, sy, ox, oy) => it.t === "stroke" ? { ...it, w: it.w * (Math.abs(sx) + Math.abs(sy)) / 2, p: strokeTo(it.p, (x) => ox + (x - ox) * sx, (_, y) => oy + (y - oy) * sy) } : scaleItem(it, sx, sy, ox, oy);
  const turned = (it, ox, oy, a) => { const c = Math.cos(a), s = Math.sin(a); return it.t === "stroke" ? { ...it, p: strokeTo(it.p, (x, y) => ox + (x - ox) * c - (y - oy) * s, (x, y) => oy + (x - ox) * s + (y - oy) * c) } : rotateAbout(it, ox, oy, a); };
  const plain = (l) => JSON.parse(JSON.stringify(l));
  const ways = { resize: [(it) => scaleItem(it, 0.6, 0.45, 10, 5), (it) => eager(it, 0.6, 0.45, 10, 5)], mirror: [(it) => scaleItem(it, -1.3, 1, 140, 0), (it) => eager(it, -1.3, 1, 140, 0)], turn: [(it) => rotateAbout(it, 150, 60, 0.7), (it) => turned(it, 150, 60, 0.7)] };

  test("a turn or a resize held and let go saves exactly what doing it at once did", () => {
    for (const [name, [late, now]] of Object.entries(ways)) for (const ids of [new Set(mixed.keys()), new Set([0, 1, 2, 3, 50, 52, 53, 55])]) {
      const h = new H(); h.current = mixed; h.turn(mixed, ids, { to: late, m: [1, 0, 0, 1, 0, 0] });
      const want = relink(mixed.map((it, i) => (ids.has(i) ? now(it) : it)));
      assert.deepEqual(plain(h.current), plain(want), name);
      assert.deepEqual(plain(restOf(h.carry)), plain(want.filter((it) => it.t !== "stroke" || "id" in it)), `${name}: what a frame draws but the ink`);
    }
  });

  test("a line whose points come late gives them once, and the same as worked out at once", () => {
    const s = line(3), a = scaleItem(s, 2, 3, 1, 1), b = turnItems([s], [0])[0];
    assert.deepEqual(Object.keys(a).sort(), Object.keys(s).sort());
    assert.equal(a.p, a.p); // the same array each time it is asked
    assert.deepEqual(a.p, strokeTo(s.p, (x) => 1 + (x - 1) * 2, (_, y) => 1 + (y - 1) * 3));
    assert.deepEqual({ ...b }, JSON.parse(JSON.stringify(b)));
    assert.deepEqual(s.p, line(3).p, "the line it came from is as it was");
  });

  test("the pictures' sums: a box goes where its corners go, and undoing undoes", () => {
    const m = [0.8, 0.6, -0.6, 0.8, 30, -12], b = [10, 20, 110, 70], pts = [[10, 20], [110, 20], [10, 70], [110, 70]].map(([x, y]) => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]);
    const near = (p, q) => p.every((v, i) => Math.abs(v - q[i]) < 1e-9);
    assert.ok(near(boxBy(m, b), [Math.min(...pts.map((p) => p[0])), Math.min(...pts.map((p) => p[1])), Math.max(...pts.map((p) => p[0])), Math.max(...pts.map((p) => p[1]))]));
    assert.ok(near(after(m, undoing(m)), [1, 0, 0, 1, 0, 0]));
    assert.ok(near(after([2, 0, 0, 2, 0, 0], [1, 0, 0, 1, 5, 7]), [2, 0, 0, 2, 10, 14]), "the right one first");
  });

  test("the box round turned ink, from its rim alone, is the box round the ink", () => {
    const ink = Array.from({ length: 300 }, (_, k) => line(k % 30, { p: [k % 30 * 10, Math.floor(k / 30) * 12, 0.5, k % 30 * 10 + 6, Math.floor(k / 30) * 12 + 5, 0.9] })), ids = [...ink.keys()];
    const rim = rimOf(ink, ids);
    assert.ok(rim.length < 80, `a few points stand for 300 lines (${rim.length})`);
    for (const a of [0, 0.4, 1.9]) {
      const c = Math.cos(a), s = Math.sin(a), m = [c, s, -s, c, 40, 9];
      const real = unionBox(ink.map((it) => rotateAbout(it, 0, 0, a)).map((it) => ({ ...it, p: it.p.map((v, i) => (i % 3 === 0 ? v + 40 : i % 3 === 1 ? v + 9 : v)) })));
      const got = rimBox(rim, m);
      assert.ok(got.every((v, i) => Math.abs(v - real[i]) < 0.6), `at ${a}: ${got} against ${real}`);
    }
  });

  test("what covers what stays so in the pictures, and nothing is left out or drawn twice", () => {
    const ids = [...mixed.keys()], box = (it) => (it.t === "stroke" ? strokeBox(it) : bounds(it)), bands = bandsOf(mixed, ids, box);
    const all = bands.flatMap((b) => [...b.rest, ...b.ink]);
    assert.deepEqual([...all].sort((a, b) => a - b), ids);
    const at = (i) => bands.findIndex((b) => b.rest.includes(i) || b.ink.includes(i));
    const note = mixed.findIndex((it) => it.t === "note"), onIt = mixed.findIndex((it) => it.c === "#e5484d");
    assert.ok(at(onIt) > at(note) || (at(onIt) === at(note) && bands[at(note)].ink.includes(onIt)), "ink written on the note is over it");
    assert.ok(muchInk(mixed, ids) && !muchInk(mixed, ids.slice(0, 40)));
    assert.deepEqual([...alongWith(mixed, new Set([mixed.findIndex((it) => it.id === "a")]))].map((i) => mixed[i].t).sort(), ["dim", "shape", "shape"], "the arrow and the measure tied to a box go with it");
  });
}

test("half an emoji in what a save sends goes as the unknown-letter sign, and nothing else changes", async () => {
  const { wellFormed } = await import("../src/lib/boardPages.ts");
  const n = (s) => ({ t: "note", x: 0, y: 0, w: 9, h: 9, s, bg: "#fff" });
  const patch = { itemsDelta: [[0, 2], n("cut \ud83d here"), n("\udc4d whole 👍 \\ud83d")], baseRev: 5, title: undefined };
  const sent = wellFormed(patch);
  assert.deepEqual(sent.itemsDelta, [[0, 2], n("cut \ufffd here"), n("\ufffd whole 👍 \\ud83d")]);
  assert.equal(sent.baseRev, 5);
  assert.ok(!/[^\\]\\ud[89a-f]/.test(JSON.stringify(sent)));
  const fine = { items: [n("👍")] };
  assert.equal(wellFormed(fine), fine, "nothing is copied when nothing is wrong");
});

test("a big save's text holds no half emoji either: the app's web route refuses it as written", async () => {
  const { packBlob } = await import("../src/lib/boardPages.ts");
  const n = (s) => ({ t: "note", x: 0, y: 0, w: 9, h: 9, s, bg: "#fff" });
  const text = await (await packBlob([[0, 2], n("cut \ud83d here"), n("whole 👍 \\ud83d")], async () => {})).text();
  assert.deepEqual(JSON.parse(text), [[0, 2], n("cut \ufffd here"), n("whole 👍 \\ud83d")]);
  assert.ok(!/[^\\]\\ud[89a-f]/.test(text));
});
