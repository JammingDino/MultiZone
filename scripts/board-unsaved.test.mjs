// Drawing that could not be saved (src/lib/boardUnsaved.ts): kept small on the device, and put back on to the board as it is by then.
import test from "node:test";
import assert from "node:assert/strict";
import { keyOf, LiveSync, mergePlain, Unheard } from "../src/lib/boardLive.ts";
import { applyUnsaved, dropUnsaved, forgetUnsaved, keepUnsaved, leftUnsaved, packUnsaved, readUnsaved, unsavedKey } from "../src/lib/boardUnsaved.ts";

const line = (x, u) => ({ t: "stroke", c: "ink", w: 2, p: Array.from({ length: 300 }, (_, i) => x + i), ...(u ? { u } : {}) });
const P = [{ id: "p1", name: "" }], at = (l) => l.map((i) => i.p[0]);
/** Kept as text, as it is on the device, and read back when the board holds `now` (the app's database orders an item's fields its own way). */
const back = (base, mine, now, pages = P) => applyUnsaved(JSON.parse(JSON.stringify(packUnsaved(base, P, mine, pages))), now.map((i) => Object.fromEntries(Object.entries(i).sort())), P);

test("what was drawn, taken away and put in front is done again; what was added since stays, on top", () => {
  const [a, b, c, mine, since] = [1, 2, 3, 4, 5].map((x) => line(x * 1000));
  assert.deepEqual(at(back([a, b, c], [a, b, c, mine], [a, b, c]).items), [1000, 2000, 3000, 4000]);
  assert.deepEqual(at(back([a, b, c], [c, a, mine], [a, b, c, since]).items), [3000, 1000, 4000, 5000]);
  assert.deepEqual(at(back([a, b, c], [a, b, c, mine], [a, c, since]).items), [1000, 3000, 4000, 5000], "what they took away stays away");
});

test("an item both changed is kept both ways; one that did land is there once", () => {
  const [a, mine, theirs] = [1, 2, 3].map((x) => line(x * 1000));
  assert.deepEqual(at(back([a], [mine], [theirs]).items), [2000, 3000]);
  assert.deepEqual(at(back([a], [a, mine], [a, mine, theirs]).items), [1000, 2000, 3000]);
  assert.deepEqual(at(mergePlain([a], [a, mine], [a, structuredClone(mine), theirs])), [1000, 2000, 3000], "nor twice when the tab stayed open and tried again");
  assert.deepEqual(at(back([a, structuredClone(a)], [a, structuredClone(a), mine], [a, structuredClone(a)]).items), [1000, 1000, 2000], "two alike stay two");
});

test("a number the app gave back with its last digit changed is still the same item", () => {
  const mine = { ...line(0), p: [473.30518601150493, 1, 0.5] }, read = { ...mine, p: [473.305186011505, 1, 0.5] };
  assert.notEqual(mine.p[0], read.p[0]);
  assert.equal(back([], [mine], [read]).items.length, 1);
  assert.equal(mergePlain([mine], [], [read, line(5)]).length, 1, "undo takes it back after an agent's edit");
});

// The answer to a save was lost, more was done, and then the page went (T333).
test("a save that landed unheard before the page closed: what was moved, rubbed out or put back since is so, once", () => {
  const [a, b, a2, a3, n, n2, gone, theirs] = [1, 2, 3, 4, 5, 6, 7, 8].map((x) => line(x * 1000)), base = [a, b], was = { items: base, pages: P }, two = [...P, { id: "p2", name: "" }];
  const kept = (mine, ...sent) => { const u = new Unheard(); for (const s of sent) u.add(was, s, two); return JSON.parse(JSON.stringify(packUnsaved(base, P, mine, P, u.sent()))); };
  const first = [a2, n, gone], second = [...first, line(1)], read = (l) => structuredClone(l);
  const mine = [a3, b, n2]; // a moved again, b put back, n changed, one rubbed out
  for (const now of [first, second, base]) assert.deepEqual(applyUnsaved(kept(mine, first, second), read([...now, theirs]), now === base ? P : two), { items: [a3, b, n2, theirs], pages: P });
  assert.deepEqual(applyUnsaved(kept(base, first), read(first), two).items, base, "all of it undone");
  assert.equal(packUnsaved(base, P, [a, b], P, new Unheard().sent()), null);
  assert.deepEqual(applyUnsaved(JSON.parse(JSON.stringify(packUnsaved(base, P, [a, b, n], P))), read([a, b, n]), P).items, [a, b, n], "a copy from before these were told");
});

test("the same on a shared board, opened again from what waited for its host", async () => {
  const note = (u, s) => ({ t: "note", u, x: 0, y: 0, w: 9, h: 9, s, bg: "#fff" }), json = (v) => JSON.parse(JSON.stringify(v));
  const server = { items: [note("a", "A"), note("b", "B")], rev: 1 };
  let kept, lose = true;
  const page = () => {
    const p = { items: json(server.items) };
    p.sync = new LiveSync({
      get: async () => { if (lose) throw new Error("Couldn't reach the host"); return { items: json(server.items), pages: P, rev: server.rev }; },
      put: async (items, _, rev) => { if (rev !== server.rev) throw new Error("stale: x"); Object.assign(server, { items: json(items), rev: rev + 1 }); if (lose) throw new Error("Couldn't reach the host"); return server.rev; },
      local: () => ({ items: p.items, pages: P }), apply: (items) => { p.items = items; }, idle: () => true, offline: (on, k) => { if (on) kept = json(k); },
    });
    return p;
  };
  globalThis.window = { setTimeout: () => 0 };
  const one = page(), settle = () => new Promise((r) => setTimeout(r, 20));
  one.sync.reset(one.items, P, 1);
  one.items = [note("a", "A2"), note("b", "B"), note("c", "rubbed out")];
  one.sync.save(); await settle();
  one.items = json([note("a", "A"), note("b", "B")]);
  one.sync.save(); await settle();
  assert.equal(server.items.length, 3);
  const again = page(); lose = false;
  again.items = kept.items;
  again.sync.reset(kept.base, kept.basePages, kept.rev);
  again.sync.unheard = new Unheard(kept.unheard);
  again.sync.save(); await settle();
  assert.deepEqual([server.items, again.items].map((l) => l.map((i) => i.s)), [["A", "B"], ["A", "B"]]);
});

test("pages: one added while saves failed comes back, and nothing to keep is nothing", () => {
  const two = [...P, { id: "p2", name: "Two" }];
  assert.deepEqual(back([line(1)], [line(1)], [line(1)], two).pages, two);
  assert.equal(packUnsaved([line(1)], P, [structuredClone(line(1))], structuredClone(P)), null);
});

test("a full board with one new line keeps that line, not the board", () => {
  const base = Array.from({ length: 5000 }, (_, i) => line(i)), kept = JSON.stringify(packUnsaved(base, P, [...base, line(9e6)], P));
  assert.ok(kept.length < 90_000 && JSON.stringify(base).length > 6_000_000, `${kept.length} of ${JSON.stringify(base).length}`);
});

test("on the device: a tab's own copy, no room, one still open left alone, the board deleted", async () => {
  const held = new Map(); let room = 1000, open = [];
  globalThis.localStorage = new Proxy({ getItem: (k) => held.get(k) ?? null, setItem: (k, v) => { if (v.length > room) throw new Error("QuotaExceededError"); held.set(k, v); }, removeItem: (k) => held.delete(k) }, { ownKeys: () => [...held.keys()], getOwnPropertyDescriptor: () => ({ enumerable: true, configurable: true }) });
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { locks: { query: async () => ({ held: open.map((name) => ({ name })) }) } } });
  const [k1, k2, other] = [unsavedKey("b"), unsavedKey("b"), unsavedKey("b2")], kept = (n) => ({ items: ["x".repeat(n)], gone: [], pages: P, basePages: P });
  for (const k of [k1, k2, other]) assert.ok(keepUnsaved(k, kept(10)));
  assert.equal(keepUnsaved(k1, kept(5000)), false);
  assert.equal(JSON.parse(readUnsaved(k1)).items[0].length, 10, "the older copy is still there");
  open = [k2];
  assert.deepEqual(await leftUnsaved("b"), [k1]);
  const read = new Map([[k1, readUnsaved(k1)], [k2, "older"]]);
  dropUnsaved(read);
  assert.deepEqual([readUnsaved(k1) === null, readUnsaved(k2) === null], [true, false], "one written again since it was read stays");
  held.set("mz.board.offline.b", "{}");
  forgetUnsaved("b");
  assert.deepEqual([...held.keys()], [other]);
});

test("an item reads as the same text as in versions before: copies kept on a device are told by it", () => {
  const before = (v) => JSON.stringify(v, (_k, x) => (typeof x === "number" ? Math.round(x * 1e6) / 1e6 : x && typeof x === "object" && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : 1))) : x));
  for (const v of [{ t: "stroke", p: [1.23456789, -0, 1e-9, 2], c: "ink", pg: undefined }, { t: "x", b: { z: [1, { y: null, a: NaN }], a: [undefined, "ü\n"] } }, [], {}, "a", 1.00000049, null, undefined]) for (let i = 0; i < 2; i++) assert.equal(keyOf(v), before(v));
});
