// Live shared boards (`src/lib/boardLive.ts`): two people's edits merge item by item and field by field,
// undo takes back only your own edit, and two editors saving at once both keep their work.
import test from "node:test";
import assert from "node:assert/strict";
import { indexOfItem, landed, LiveSync, isStale, isUnreachable, merge3, mergeKnown, named, mergePages, mergePlain, mergeStep, oneOfEach, withIds } from "../src/lib/boardLive.ts";
import { relink } from "../src/lib/board.ts";

const note = (u, s, x = 0) => ({ t: "note", u, x, y: 0, w: 100, h: 80, s, bg: "#ff0" });
const ink = (u, x) => ({ t: "stroke", u, c: "ink", w: 2, p: [x, 0, 0.5, x + 10, 10, 0.5] });
const us = (items) => items.map((i) => i.u);

test("edits to different items from two people both stay", () => {
  const base = [note("a", "A"), note("b", "B")];
  const mine = [note("a", "A mine"), base[1]];
  const theirs = [base[0], note("b", "B theirs")];
  const out = merge3(base, mine, theirs);
  assert.deepEqual(out.map((i) => i.s), ["A mine", "B theirs"]);
});

test("one item changed by both merges field by field; the same field goes to the later save", () => {
  const base = [note("a", "hello", 0)];
  const mine = [{ ...base[0], x: 50 }];
  const theirs = [{ ...base[0], s: "hello there" }];
  assert.deepEqual(merge3(base, mine, theirs)[0], { ...base[0], x: 50, s: "hello there" });
  const both = merge3(base, [{ ...base[0], s: "mine" }], [{ ...base[0], s: "theirs" }]);
  assert.equal(both[0].s, "mine");
  // A field I took away goes; one they added stays.
  const out = merge3([{ ...base[0], lk: true }], [{ ...base[0] }], [{ ...base[0], lk: true, ln: "b2" }]);
  assert.equal(out[0].lk, undefined);
  assert.equal(out[0].ln, "b2");
});

test("both drawing at once keeps both strokes, each after what it followed", () => {
  const base = [ink("a", 0)];
  const out = merge3(base, [...base, ink("m1", 5), ink("m2", 6)], [...base, ink("t1", 9)]);
  assert.deepEqual(us(out), ["a", "t1", "m1", "m2"], "the later save's strokes on top");
  const front = merge3(base, [ink("m0", 1), ...base], [...base, ink("t1", 9)]);
  assert.deepEqual(us(front), ["m0", "a", "t1"]);
});

test("a deletion on either side wins over an edit on the other", () => {
  const base = [note("a", "A"), note("b", "B")];
  assert.deepEqual(us(merge3(base, [base[1]], [note("a", "A edited"), base[1]])), ["b"], "I deleted what they edited");
  assert.deepEqual(us(merge3(base, [note("a", "A edited"), base[1]], [base[1]])), ["b"], "they deleted what I edited");
});

test("withIds fills missing ids and gives a pasted twin its own", () => {
  const ok = [note("a", "A"), note("b", "B")];
  assert.equal(withIds(ok), ok, "the same array when nothing changed");
  const out = withIds([note("a", "A"), { ...note("a", "A"), x: 30 }, { t: "text", x: 0, y: 0, s: "t", c: "ink", size: 16 }]);
  assert.equal(out[0].u, "a");
  assert.ok(out[1].u && out[1].u !== "a");
  assert.ok(out[2].u && new Set(us(out)).size === 3);
});

test("undo takes back only my own edit, not what someone did since", () => {
  const before = [note("a", "A"), note("b", "B")];
  const after = [note("a", "A moved", 90), before[1]]; // my edit
  const now = [after[0], note("b", "B by Ana"), ink("c", 3)]; // Ana's edits since
  const undone = merge3(after, before, now); // base: after my edit, mine: before it, theirs: now
  assert.deepEqual(undone.map((i) => i.s ?? i.t), ["A", "B by Ana", "stroke"]);
  assert.equal(undone[0].x, 0);
  const redone = merge3(before, after, undone);
  assert.deepEqual([redone[0].s, redone[0].x, redone[1].s], ["A moved", 90, "B by Ana"]);
  // Undoing an item I added removes it, and only it.
  const added = [...before, ink("m", 1)];
  assert.deepEqual(us(merge3(added, before, [...added, ink("t", 2)])), ["a", "b", "t"]);
});

test("pages merge as a whole: mine if I changed them", () => {
  const p1 = [{ id: "p1", name: "" }], p2 = [...p1, { id: "p2", name: "Two" }];
  assert.equal(mergePages(p1, p1, p2), p2);
  assert.equal(mergePages(p1, p2, p1), p2);
});

test("two editors saving at once: the second is refused as stale, merges, and both edits are kept", async () => {
  const server = { items: [note("a", "A"), note("b", "B")], pages: [], rev: 1 };
  globalThis.window ??= { setTimeout };
  const editor = () => {
    const ed = { items: server.items, pages: [] };
    ed.sync = new LiveSync({
      get: async () => ({ items: server.items, pages: server.pages, rev: server.rev }),
      put: async (items, pages, baseRev) => {
        if (baseRev !== server.rev) throw new Error("stale: the board changed since you read it");
        Object.assign(server, { items, pages, rev: server.rev + 1 });
        return server.rev;
      },
      local: () => ed,
      apply: (items, pages) => Object.assign(ed, { items, pages }),
      idle: () => true,
    });
    ed.sync.reset(server.items, [], server.rev);
    return ed;
  };
  const host = editor(), ana = editor();
  host.items = [note("a", "A by host"), host.items[1], ink("h", 1)];
  ana.items = [ana.items[0], note("b", "B by Ana"), ink("n", 2)];
  host.sync.save();
  ana.sync.save();
  await new Promise((r) => setTimeout(r, 20));
  assert.deepEqual(server.items.map((i) => i.s ?? i.u), ["A by host", "B by Ana", "h", "n"]);
  assert.deepEqual(ana.items.map((i) => i.s ?? i.u), ["A by host", "B by Ana", "h", "n"]);
  host.sync.pull();
  await new Promise((r) => setTimeout(r, 20));
  assert.deepEqual(host.items, server.items);
  assert.ok(isStale("Error: stale: x") && isStale(new Error("Stale: x")) && !isStale("not found"));
});

const pg = (id, name = id) => ({ id, name });
const ids = (l) => l.map((p) => p.id);

test("two people adding pages at once keep both, each after the page it followed", () => {
  const base = [pg("p1")];
  const out = mergePages(base, [pg("p1"), pg("mine")], [pg("p1"), pg("theirs")]);
  assert.deepEqual(ids(out), ["p1", "theirs", "mine"]);
  assert.deepEqual(ids(mergePages(base, [pg("m0"), pg("p1")], [pg("p1"), pg("t1")])), ["m0", "p1", "t1"]);
});

test("a page reordered by one and a page added by the other both stay; a removal and a rename merge", () => {
  const base = [pg("a"), pg("b"), pg("c")];
  assert.deepEqual(ids(mergePages(base, [pg("c"), pg("a"), pg("b")], [...base, pg("t")])), ["c", "a", "b", "t"], "my order, their page");
  assert.deepEqual(ids(mergePages(base, [...base, pg("m")], [pg("b"), pg("c"), pg("a")])), ["b", "c", "m", "a"], "their order, my page after what it followed");
  const out = mergePages(base, [pg("a"), pg("b", "Bee"), pg("c")], [pg("a"), pg("c")]);
  assert.deepEqual(ids(out), ["a", "c"], "they removed b: it goes");
  assert.equal(mergePages(base, [pg("a", "Ay"), pg("b"), pg("c")], [pg("a"), pg("b"), pg("c", "Sea")]).map((p) => p.name).join(), "Ay,b,Sea");
});

test("a change of drawing order is kept when the other side added or edited around it", () => {
  const base = [note("a", "A"), note("b", "B"), note("c", "C")];
  const front = [base[1], base[2], base[0]]; // I brought a to the front
  const out = merge3(base, front, [...base, note("t", "T"), ]);
  assert.deepEqual(us(out), ["b", "c", "a", "t"]);
  const edited = merge3(base, front, [base[0], note("b", "B theirs"), base[2]]);
  assert.deepEqual(us(edited), ["b", "c", "a"]);
  assert.equal(edited[0].s, "B theirs");
  // Only they reordered: theirs stands. Both reordered: mine.
  assert.deepEqual(us(merge3(base, base, front)), ["b", "c", "a"]);
  assert.deepEqual(us(merge3(base, [base[2], base[0], base[1]], front)), ["c", "a", "b"]);
});

test("a reorder of mine does not bring back what they deleted", () => {
  const base = [note("a", "A"), note("b", "B"), note("c", "C")];
  assert.deepEqual(us(merge3(base, [base[2], base[0], base[1]], [base[0], base[2]])), ["c", "a"]);
});

// Joined board, host unreachable (docs/LIVE_SHARING.md, "Offline").
const GONE = "Couldn't reach the host at http://h:8765: edits wait until it is back.";
function offlineEditor(server) {
  globalThis.window ??= { setTimeout };
  const ed = { items: server.items, pages: [], states: [], kept: null, up: false };
  ed.sync = new LiveSync({
    get: async () => ({ items: server.items, pages: server.pages, rev: server.rev }),
    put: async (items, pages, baseRev) => {
      if (!ed.up) throw new Error(GONE);
      if (baseRev !== server.rev) throw new Error("stale: the board changed since you read it");
      Object.assign(server, { items, pages, rev: server.rev + 1 });
      return server.rev;
    },
    local: () => ed,
    apply: (items, pages) => Object.assign(ed, { items, pages }),
    idle: () => true,
    offline: (on, kept) => { ed.states.push(on); ed.kept = on ? kept : null; },
  });
  ed.sync.retryMs = 10;
  ed.sync.reset(server.items, [], server.rev);
  return ed;
}
const wait = (ms = 80) => new Promise((r) => setTimeout(r, ms));

test("edits made while the host is unreachable are kept, then sent and merged with the host's when it is back", async () => {
  assert.ok(isUnreachable(new Error(GONE)) && !isUnreachable("stale: x"));
  const server = { items: [note("a", "A"), note("b", "B")], pages: [], rev: 1 };
  const ed = offlineEditor(server);
  ed.items = [note("a", "A mine"), server.items[1], ink("m", 3)];
  ed.sync.save();
  await wait();
  assert.equal(ed.sync.offline, true);
  assert.deepEqual(ed.kept.items.map((i) => i.u), ["a", "b", "m"], "the edits are kept");
  assert.equal(ed.kept.rev, 1);
  assert.equal(server.rev, 1, "nothing reached the host");
  ed.items = [...ed.items, ink("m2", 4)]; // drawn after the failed save, before the next try
  ed.sync.save();
  assert.deepEqual(ed.kept.items.map((i) => i.u), ["a", "b", "m", "m2"], "kept at once, not at the next failure");
  // Meanwhile the host's side changes b and adds a stroke; then the host is back.
  Object.assign(server, { items: [server.items[0], note("b", "B host"), ink("h", 1)], rev: 2 });
  ed.up = true;
  await wait(120);
  assert.equal(ed.sync.offline, false);
  assert.deepEqual(server.items.map((i) => i.s ?? i.u), ["A mine", "B host", "h", "m", "m2"], "the host's changes stay, nothing is doubled");
  assert.deepEqual(ed.items.map((i) => i.u), ["a", "b", "h", "m", "m2"]);
  assert.equal(ed.kept, null);
  assert.equal(ed.states.at(-1), false);
});

test("what was deleted while the host is unreachable is gone there too when it is back, and does not come back", async () => {
  const server = { items: [note("a", "A"), note("b", "B")], pages: [], rev: 1 };
  const ed = offlineEditor(server);
  ed.items = [server.items[1]];
  ed.sync.save();
  await wait();
  assert.deepEqual(ed.kept.items.map((i) => i.u), ["b"]);
  Object.assign(server, { items: [note("a", "A moved by them"), server.items[1], note("c", "C")], rev: 2 });
  ed.up = true;
  await wait(120);
  assert.deepEqual([server.items, ed.items].map((l) => l.map((i) => i.u)), [["b", "c"], ["b", "c"]]);
});

test("what both sides changed while the host is unreachable keeps both changes, and what they deleted stays deleted", async () => {
  const server = { items: [note("a", "A"), note("b", "B")], pages: [], rev: 1 };
  const ed = offlineEditor(server);
  ed.items = [note("a", "A mine"), note("b", "B mine")];
  ed.sync.save();
  await wait();
  Object.assign(server, { items: [{ ...note("a", "A"), x: 99 }], rev: 2 });
  ed.up = true;
  await wait(120);
  assert.deepEqual(server.items.map((i) => [i.u, i.s, i.x]), [["a", "A mine", 99]]);
  assert.deepEqual(ed.items, server.items);
});

test("kept edits restored after a restart go through the same merge", async () => {
  const server = { items: [note("a", "A host"), note("z", "Z")], pages: [], rev: 5 };
  const ed = offlineEditor(server);
  ed.up = true;
  ed.items = [note("a", "A"), note("n", "new")];
  ed.sync.reset([note("a", "A")], [], 1); // what the window does with the kept base and revision
  ed.sync.save();
  await wait();
  assert.deepEqual(server.items.map((i) => i.s), ["A host", "Z", "new"]);
});

test("when the host stopped sharing meanwhile, the kept edits merge into the copy (the editable-copy path)", () => {
  const kept = { base: [note("a", "A")], items: [note("a", "A mine"), note("n", "new")] };
  const copy = [note("a", "A"), note("z", "Z host")]; // the board as this app last mirrored it
  assert.deepEqual(merge3(kept.base, kept.items, copy).map((i) => i.s), ["A mine", "Z host", "new"]);
});

test("a save that timed out but landed on the host leaves nothing waiting: the offline note clears", async () => {
  const server = { items: [note("a", "A")], pages: [], rev: 1 };
  const ed = offlineEditor(server);
  ed.items = [note("a", "A"), note("m", "mine")];
  ed.sync.save();
  await wait();
  assert.equal(ed.sync.offline, true);
  Object.assign(server, { items: ed.items, rev: 2 }); // the host did get it, after our side gave up
  await wait(120);
  assert.equal(ed.sync.offline, false);
  assert.equal(server.rev, 2, "nothing sent twice");
});

// The answer to a save was lost, not the save, and the board was worked on before it was read again.
test("a save that landed unheard, on a shared board: what was moved, rubbed out or put back since stays so", async () => {
  const server = { items: [note("a", "A"), note("b", "B")], pages: [], rev: 1 };
  const ed = offlineEditor(server);
  ed.items = [note("a", "A2"), server.items[1], note("m", "new"), ink("q", 1)];
  ed.sync.save();
  await wait(5);
  Object.assign(server, { items: JSON.parse(JSON.stringify(ed.items)), rev: 2 });
  ed.items = [note("a", "A"), ed.items[1], note("m", "new, and more")]; // a as it was, m written on, q rubbed out
  ed.up = true;
  await wait(120);
  assert.deepEqual(server.items.map((i) => i.s ?? i.u), ["A", "B", "new, and more"]);
  assert.deepEqual(ed.items.map((i) => i.s ?? i.u), ["A", "B", "new, and more"]);
});

test("a save that landed unheard, and they worked on the same things before it was read again: what was written, undone or rubbed out here since stays so", async () => {
  const server = { items: [note("a", "A")], pages: [], rev: 1 };
  const ed = offlineEditor(server);
  ed.items = [note("a", "A2"), note("m", "new"), note("q", "Q")];
  ed.sync.save();
  await wait(5);
  Object.assign(server, { items: ed.items.map((i) => ({ ...i, x: 50 })), rev: 2 }); // it came, and they moved all three
  ed.items = [note("a", "A"), note("m", "new, and more")]; // a undone, m written on, q rubbed out
  ed.up = true;
  await wait(120);
  assert.deepEqual(server.items.map((i) => [i.u, i.s, i.x]), [["a", "A", 50], ["m", "new, and more", 50]]);
  assert.deepEqual(ed.items, server.items);
  // Two saves unheard, and only the first came: what the second had is still mine to send.
  const m = { ...note("m", "new"), x: 0 }, more = { ...m, s: "new, and more" };
  for (const theirs of [m, { ...m, x: 50 }]) assert.deepEqual(merge3(landed([], [m, more], [theirs]), [more], [theirs]), [{ ...theirs, s: more.s }]);
});

test("a save that landed unheard, on a board of one's own: nothing is there twice and nothing rubbed out comes back", () => {
  const n = (s, x = 0) => ({ t: "note", x, y: 0, w: 9, h: 9, s, bg: "#fff" }), read = (l) => JSON.parse(JSON.stringify(l));
  const [a, b, twin] = [n("a"), n("b"), n("twin")], base = [a, b, twin];
  const sent = [n("a", 5), b, twin, { ...twin }, n("new"), n("gone")];
  const now = [n("a", 9), b, twin, sent[3], n("new", 7)];
  const by = (l) => l.map((i) => `${i.s} ${i.x}`).sort();
  const agent = n("agent"), theirs = [...read(sent), agent]; // an agent wrote after it
  assert.deepEqual(by(mergeKnown(landed(base, sent, theirs), now, theirs)), by([...now, agent]));
  // One that never arrived changes nothing: not a twin of mine taken for theirs, nor what another took away.
  for (const theirs of [read(base), read([a, twin, agent])]) assert.equal(landed(base, sent, theirs), base);
});

test("a board that is not shared: what an agent and the user did at the same time both stay", () => {
  const box = (x) => ({ t: "shape", k: "rect", c: "ink", w: 2, x1: x, y1: 0, x2: x + 10, y2: 10 }), note = (x) => ({ t: "note", x, y: 0, w: 9, h: 9, s: "a", bg: "#fff" });
  const [a, b, c] = [box(0), box(20), box(40)], line = { t: "stroke", c: "ink", w: 2, p: [0, 0, 0.5] };
  // theirs comes back from the database: other objects, fields in another order
  const back = (l) => JSON.parse(JSON.stringify(l)).map((i) => Object.fromEntries(Object.entries(i).reverse()));
  const plain = (l) => JSON.parse(JSON.stringify(l.map((i) => Object.fromEntries(Object.entries(i).sort()))));
  const is = (got, want) => assert.deepEqual(plain(got), plain(want));
  is(mergePlain([a, b], [a, b, line], back([a, b, note(1)])), [a, b, line, note(1)]); // both added
  is(mergePlain([a, b, c], [a, c], back([a, b, c, note(1)])), [a, c, note(1)]); // I took one away
  is(mergePlain([a, b, c], [a, b, c, line], back([a, c])), [a, c, line]); // they did
  is(mergePlain([a, b], [box(5), b], back([a, b, note(1)])), [box(5), b, note(1)]); // I moved one
  is(mergePlain([a, b], [box(5), b], back([box(7), b])), [box(5), b, box(7)]); // both moved it: neither is lost
  is(mergePlain([a, a], [a, a, a], back([a, a])), [a, a, a]); // twins are counted, not folded
  is(mergePlain([a, a], [a, a], back([a])), [a]);
});

test("a drag begun while the host is being asked ends before the two boards are put together", async () => {
  const mine = { t: "note", u: "m", x: 0, y: 0, w: 9, h: 9, s: "mine", bg: "#fff" }, theirs = { ...mine, u: "t", s: "theirs" };
  const server = { items: [mine, theirs], pages: [], rev: 2 }, ed = { items: [mine], pages: [] };
  let busy = false;
  const sync = new LiveSync({
    get: async () => { busy = true; const before = ed.items; setTimeout(() => { ed.items = before.map((i) => ({ ...i, x: 50 })); busy = false; sync.save(); }, 80); return { ...server }; },
    put: async (items, pages, rev) => { assert.equal(rev, server.rev); Object.assign(server, { items, pages, rev: rev + 1 }); return server.rev; },
    local: () => ed, apply: (items, pages) => Object.assign(ed, { items, pages }), idle: () => !busy,
  });
  sync.reset([mine], [], 1);
  sync.pull();
  await new Promise((ok) => setTimeout(ok, 350));
  assert.deepEqual(server.items.map((i) => [i.s, i.x]), [["mine", 50], ["theirs", 0]]);
});

test("a merge told by identity gives what the merge by contents gives", () => {
  let seed = 3; const rnd = (n) => (seed = (seed * 16807) % 2147483647) % n;
  const item = (k) => ({ t: "stroke", c: "ink", w: 2, p: [k, k % 7, 0.5, k + 3, 2, 0.4] });
  for (let round = 0; round < 2000; round++) {
    const base = Array.from({ length: 5 + rnd(30) }, (_, i) => item(round * 1000 + i));
    const edit = (l, ids) => { let out = l.slice(); for (let k = rnd(5); k >= 0; k--) { const i = rnd(out.length || 1), what = rnd(5); out = what === 0 ? [...out, item(ids + k)] : what === 1 ? out.filter((_, j) => j !== i) : what === 2 ? out.map((it, j) => (j === i ? { ...it, p: it.p.map((v) => v + 1) } : it)) : what === 3 ? out.map((it, j) => (j === i ? JSON.parse(JSON.stringify(it)) : it)) : out; } return out; };
    const mine = edit(base, round * 1000 + 500), theirs = edit(base, round * 1000 + 700);
    assert.deepEqual(JSON.parse(JSON.stringify(mergeKnown(base, mine, theirs))), JSON.parse(JSON.stringify(mergePlain(base, mine, theirs))), `round ${round}`);
  }
});

test("work done before a board is read, or between Share and the read after it, is all there once it is, with nothing twice", () => {
  const item = (s, x = 0) => ({ t: "note", x, y: 0, w: 9, h: 9, s, bg: "#fff" }), says = (l) => l.map((i) => `${i.s}@${i.x}`);
  // First read: nothing was known, and mine goes on top.
  assert.deepEqual(says(mergeKnown([], [item("theirs")], [item("mine")])), ["theirs@0", "mine@0"]);
  // Shared: the app gave every item a u, someone moved b and took c away; here a was moved, d deleted and e added.
  const [a, b, c, d, twin] = [item("a"), item("b"), item("c"), item("d"), item("a")], base = [a, b, c, d, twin];
  const theirs = [a, item("b", 7), d, twin].map((i, k) => ({ ...i, u: `u${k}` }));
  const [B, M] = named(base, [{ ...a, x: 5 }, b, c, twin, item("e")], theirs);
  assert.deepEqual(B.map((i) => i.u), ["u0", "u2", "u3"], "the ones still there, twins told apart");
  const out = merge3(B, withIds(M), theirs);
  assert.deepEqual(says(out).sort(), ["a@0", "a@5", "b@7", "e@0"]);
  assert.equal(new Set(out.map((i) => i.u)).size, out.length);
  // Nothing done here: the board as it came. Not shared, or named already: as they were.
  const [B2, M2] = named(base, base, theirs);
  assert.deepEqual(merge3(B2, withIds(M2), theirs), theirs);
  assert.deepEqual(named(base, base, base), [base, base]);
  assert.equal(named(theirs, theirs, [])[0], theirs);
});

// Undo on a board that is not shared, with what the app itself sizes and fills (T183).
const plain = (l) => JSON.parse(JSON.stringify(l));
/** A board as the tab holds it: `edit` is a step of undo, `app` a change that is none (an automation's frame fitting itself). */
function board(items) {
  const b = { now: items, undo: [], redo: [] };
  b.edit = (next) => { b.undo.push({ b: b.now, a: next }); b.redo = []; b.now = next; };
  b.app = (fn) => { b.now = fn(b.now); };
  const go = (from, to, back) => { const ch = from.pop(), m = mergeStep(back ? ch.a : ch.b, back ? ch.b : ch.a, b.now); to.push(back ? { b: m.to, a: m.was } : { b: m.was, a: m.to }); b.now = m.now; };
  b.back = () => go(b.undo, b.redo, true); b.fwd = () => go(b.redo, b.undo, false);
  return b;
}
const auto = (x, o = {}) => ({ t: "auto", trigger: "t", x, y: 0, w: 600, h: 200, ...o });
const box = (x) => ({ t: "note", x, y: 900, w: 90, h: 90, s: "n", bg: "#fff" });
/** Frame `n` of the automations fits its steps: this wide, with these places. */
const fit = (w, np, n = 0) => (l) => { let k = 0; return relink(l.map((it) => (it.t === "auto" && k++ === n ? { ...it, w, np } : it))); };
const frames = (b) => plain(b.now.filter((i) => i.t === "auto").map((i) => [i.x, i.w, i.np ?? null]));

test("undo and redo of a moved automation frame leave one frame, as big as its steps are now", () => {
  const b = board([box(0), auto(0)]);
  b.edit([b.now[0], { ...b.now[1], x: 500 }]);
  b.app(fit(900, { s2: [700, 40] }));
  b.edit([{ ...b.now[0], s: "words" }, b.now[1]]); // a step that has nothing to do with it
  b.edit([b.now[0], { ...b.now[1], x: 800 }]);
  b.app(fit(1200, { s2: [900, 40] }));
  const np = { s2: [900, 40] }, size = [1200, np];
  assert.deepEqual(frames(b), [[800, ...size]]);
  b.back(); assert.deepEqual(frames(b), [[500, ...size]]);
  b.back(); assert.deepEqual([frames(b), b.now[0].s], [[[500, ...size]], "n"]);
  b.back(); assert.deepEqual(frames(b), [[0, ...size]]);
  b.app(fit(700, undefined)); // the automation changes between undo and redo
  b.fwd(); b.fwd(); assert.deepEqual([frames(b), b.now[0].s], [[[500, 700, null]], "words"]);
  b.fwd(); assert.deepEqual(frames(b), [[800, 700, null]]);
  assert.equal(b.now.length, 2);
  assert.equal(b.now[1].t, "auto", "in its place in the drawing order");
});

test("an automation frame that was added goes with undo, and comes back with redo as it last was", () => {
  const b = board([box(0)]);
  b.edit([...b.now, auto(40)]);
  b.app(fit(900, { s2: [700, 40] }));
  b.back(); assert.deepEqual(plain(b.now), [box(0)]);
  b.fwd(); assert.deepEqual(frames(b), [[40, 900, { s2: [700, 40] }]]);
  b.edit([b.now[0]]); // deleted
  b.back(); assert.deepEqual(frames(b), [[40, 900, { s2: [700, 40] }]]);
  b.fwd(); assert.deepEqual(frames(b), []);
});

test("two frames of the same automation are told apart in undo", () => {
  const b = board([auto(0), auto(2000)]);
  b.edit([b.now[0], { ...b.now[1], x: 3000 }]);
  b.app(fit(700, { s1: [1, 1] }, 0)); b.app(fit(900, { s1: [9, 9] }, 1));
  b.edit([b.now[1]]); // the first is deleted
  b.app(fit(950, { s1: [9, 9] }, 0));
  b.back(); assert.deepEqual(frames(b).sort(), [[0, 700, { s1: [1, 1] }], [3000, 950, { s1: [9, 9] }]]);
  b.back(); assert.deepEqual(frames(b).sort(), [[0, 700, { s1: [1, 1] }], [2000, 950, { s1: [9, 9] }]]);
  b.fwd(); b.fwd(); assert.deepEqual(frames(b), [[3000, 950, { s1: [9, 9] }]]);
});

test("the arrows tied to an automation's frame are not doubled either, and end where it is now", () => {
  const step = (af) => ({ t: "shape", k: "arrow", c: "ink", w: 2, id: "f1", x1: 0, y1: 0, x2: 0, y2: 0, a: "A", ap: "s1", af, b: "C" });
  const own = { t: "shape", k: "arrow", c: "ink", w: 2, x1: 0, y1: 0, x2: 0, y2: 0, a: "N", b: "A" }; // drawn by hand: no id
  const b = board(relink([auto(0, { id: "A" }), { ...box(1500), id: "C" }, { ...box(-900), id: "N" }, step([0.5, 0.5]), own]));
  b.edit(relink(b.now.map((i) => (i.t === "auto" ? { ...i, y: 300 } : i))));
  b.app((l) => relink(l.map((i) => (i.t === "auto" ? { ...i, w: 1200 } : i.id === "f1" ? { ...i, af: [0.25, 0.5] } : i))));
  const after = plain(b.now);
  b.back();
  assert.equal(b.now.length, 5);
  assert.deepEqual([b.now[3].af, b.now[3].x1, b.now[3].y1], [[0.25, 0.5], 300, 100]);
  assert.deepEqual(plain(relink(b.now)), plain(b.now), "each on what it is tied to");
  b.fwd(); assert.deepEqual(plain(b.now), after);
});

test("another window's change in between stays, and one that moved the frame doesn't double it", () => {
  const b = board([auto(0)]);
  b.edit([{ ...b.now[0], x: 500 }]);
  b.app(fit(900, undefined));
  b.app((l) => plain([...l, box(7)])); // read again from the app: other objects
  b.back(); assert.deepEqual([frames(b), b.now.length], [[[0, 900, null]], 2]);
  b.fwd(); assert.deepEqual([frames(b), b.now.length], [[[500, 900, null]], 2]);
  b.app((l) => l.map((i) => (i.t === "auto" ? { ...i, x: 640 } : i)));
  b.back(); assert.deepEqual(frames(b), [[0, 900, null]]);
});

test("a frame that fills itself: one frame after undo, with the cards it was given since", () => {
  const frame = { t: "frame", id: "g", x: 0, y: 0, w: 500, h: 368, s: "Running", fill: { by: "running" }, had: ["c1"] };
  const card = (c, x, y) => ({ t: "chat", chat: c, x, y, w: 440, h: 320, rf: "g", rp: [24, y - 0, 440, 320] });
  const b = board([frame, card("c1", 24, 24)]);
  b.edit([{ ...frame, x: 1000 }, card("c1", 1024, 24)]);
  b.app((l) => [{ ...l[0], h: 712, had: ["c1", "c2"] }, l[1], card("c2", 1024, 368)]);
  const at = () => plain(b.now.map((i) => [i.chat ?? i.id, i.x, i.h]));
  b.back(); assert.deepEqual(at(), [["g", 0, 712], ["c1", 24, 320], ["c2", 24, 320]]);
  b.fwd(); assert.deepEqual(at(), [["g", 1000, 712], ["c1", 1024, 320], ["c2", 1024, 320]]);
  // Its size by hand is a step like any other.
  b.edit([{ ...b.now[0], w: 900 }, ...b.now.slice(1)]);
  b.back(); assert.equal(b.now[0].w, 500);
});

test("two windows that each fitted a frame to its steps are left with one frame, with the places put by hand", () => {
  const base = [box(0), auto(0), auto(2000)], read = plain(base); // theirs, read whole: other objects
  const take = (mine, theirs) => plain(mergeKnown(base, ...oneOfEach(base, mine, theirs)).filter((i) => i.t === "auto").map((i) => [i.x, i.w, i.np ?? null])).sort();
  const theirs = [read[0], { ...read[1], w: 900, np: { s1: [344, 344] } }, read[2]];
  assert.deepEqual(take([base[0], { ...base[1], w: 960 }, base[2]], theirs), [[0, 960, { s1: [344, 344] }], [2000, 600, null]]);
  assert.deepEqual(take([base[0], { ...base[1], x: 50 }, base[2]], theirs), [[2000, 600, null], [50, 900, { s1: [344, 344] }]], "moved here, fitted there");
  assert.deepEqual(take(base, theirs), [[0, 900, { s1: [344, 344] }], [2000, 600, null]], "only they did");
  assert.deepEqual(take([base[0], base[2]], theirs), [[0, 900, { s1: [344, 344] }], [2000, 600, null]], "taken away here, changed there: kept, as any item is");
});

test("a frame that fills itself: a chat it placed anew since a step is there once after undo (T197)", () => {
  const frame = (x, had) => ({ t: "frame", id: "g", x, y: 0, w: 1000, h: 712, s: "Running", fill: { by: "running" }, had });
  const card = (c, fx, dx, y = 24) => ({ t: "chat", chat: c, x: fx + dx, y, w: 440, h: 320, rf: "g", rp: [dx, y, 440, 320] });
  const chats = (b) => b.now.filter((i) => i.t === "chat").map((i) => [i.chat, i.x, i.y]);
  // The frame was moved; then c2 finished and started again, and got another place.
  const b = board([frame(0, ["c1", "c2"]), card("c1", 0, 24), card("c2", 0, 488)]);
  b.edit([frame(2000, ["c1", "c2"]), card("c1", 2000, 24), card("c2", 2000, 488)]);
  b.app(() => [frame(2000, ["c1", "c2"]), card("c1", 2000, 24), card("c2", 2000, 24, 368)]);
  b.back(); assert.deepEqual(chats(b), [["c1", 24, 24], ["c2", 488, 24]]);
  b.fwd(); assert.deepEqual(chats(b), [["c1", 2024, 24], ["c2", 2488, 24]]);
  // A card taken off by hand, and placed again by the frame since.
  const d = board([frame(0, ["c1"]), card("c1", 0, 24)]);
  d.edit([d.now[0]]);
  d.app((l) => [...l, card("c1", 0, 488)]);
  d.back(); assert.deepEqual(chats(d), [["c1", 24, 24]]);
  // A copy someone put elsewhere by hand is theirs, and stays.
  const e = board([frame(0, ["c1"]), card("c1", 0, 24)]);
  e.edit([frame(2000, ["c1"]), card("c1", 2000, 24)]);
  e.app((l) => [...l, { ...card("c1", 2000, 24), x: 5000 }]);
  e.back(); assert.deepEqual(chats(e), [["c1", 24, 24], ["c1", 3000, 24]]);
});

test("undo on page 2 after a change from elsewhere takes back the step, though the app named the items' page since (T197)", () => {
  // Drawn here, an item has no `pg`; read back from the app, every item of page 2 does.
  const read = (l) => plain(l.map((i) => ({ ...i, pg: "p2" })));
  const b = board(read([box(0)]));
  b.edit([...b.now, box(1)]);
  b.app((l) => read([...l, box(2)]));
  b.back(); assert.deepEqual(b.now.map((i) => [i.x, i.pg]), [[0, "p2"], [2, "p2"]]);
  b.fwd(); assert.deepEqual(b.now.map((i) => i.x), [0, 1, 2]);
  // Moved, too: once, at the old place.
  const d = board(read([box(0)]));
  d.edit([...d.now, box(1)]);
  d.edit([d.now[0], { ...d.now[1], x: 50 }]);
  d.app((l) => read([...l, box(2)]));
  d.back(); assert.deepEqual(d.now.map((i) => i.x), [0, 1, 2]);
});

test("a notebook's card: undo keeps what the app wrote on it since, undoes the move, and brings a deleted one back as it was", () => {
  const card = { t: "notebook", id: "c1", notebook: "n", x: 0, y: 0, w: 300, h: 128 }, line = { t: "note", id: "l", x: 0, y: 400, w: 10, h: 10, s: "", bg: "#fff" };
  const moved = { ...card, x: 500 }, kept = { title: "Pump sync", summary: "Seal kit." }, now = [{ ...moved, w: 340, h: 262, keep: kept }, line]; // it grew to record in and was written up, after the move
  const r = mergeStep([moved, line], [card, line], now).now;
  assert.deepEqual(r.find((it) => it.t === "notebook"), { ...card, w: 340, h: 262, keep: kept });
  const gone = mergeStep([line], now, [line]).now;
  assert.deepEqual(gone.find((it) => it.t === "notebook"), now[0], "with what it carried");
});

// T297: the right-click menu holds an item, not its number, which a delete elsewhere moves.
test("an item is found again after the list changed", () => {
  const a = { t: "note", x: 0, y: 0, w: 1, h: 1, s: "a", bg: "" }, b = { ...a, s: "b" }, c = { ...a, s: "c" };
  assert.equal(indexOfItem([b, c], b), 0);
  assert.equal(indexOfItem([{ ...b }, c], b), 0, "read again from the app");
  assert.equal(indexOfItem([c, { ...b, u: "2", x: 9 }], { ...b, u: "2" }), 1, "moved on a shared board");
  assert.equal(indexOfItem([a, c], b), -1);
});
