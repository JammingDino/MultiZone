// Live sharing phase 4 (docs/designs/live-sharing.md): a second MultiZone app on one board. The joining
// app's backend reads and saves through the host's guest routes and keeps a copy at the host's revision
// (`src-tauri/src/remote/joined.rs`); its window merges with the same LiveSync, and its agent adds through
// read, add, save naming the revision, read again when stale (`tools/boards.rs` add_graph). Modelled here.
import test from "node:test";
import assert from "node:assert/strict";
import { LiveSync } from "../src/lib/boardLive.ts";

const note = (u, s) => ({ t: "note", u, x: 0, y: 0, w: 100, h: 80, s, bg: "#ff0" });
const ink = (u) => ({ t: "stroke", u, c: "ink", w: 2, p: [0, 0, 0.5, 10, 10, 0.5] });
const label = (l) => l.map((i) => i.s ?? i.u);
const tick = () => new Promise((r) => setTimeout(r, 20));
globalThis.window ??= { setTimeout };

function setup() {
  const host = { items: [note("a", "A"), note("b", "B")], pages: [], rev: 1, ended: false };
  const stale = () => new Error("stale: the board changed since you read it");
  // The host's guest routes: GET /api/guest/board, PUT /api/guest/board {baseRev} (409 → stale; 401 once ended).
  const guestRoutes = {
    get: async () => { if (host.ended) throw new Error("401"); return { items: host.items, pages: host.pages, rev: host.rev }; },
    put: async (items, pages, baseRev) => {
      if (host.ended) throw new Error("401");
      if (baseRev !== host.rev) throw stale();
      Object.assign(host, { items, pages, rev: host.rev + 1 });
      return host.rev;
    },
  };
  // The joining app's backend: boards::get / update on a joined board, keeping the copy at the host's revision.
  const copy = { items: [], pages: [], rev: 0, ended: false };
  const ended = () => new Error("The share has ended: this copy is read-only.");
  const joined = {
    get: async () => {
      if (!copy.ended) {
        try { Object.assign(copy, await guestRoutes.get()); } catch { copy.ended = true; } // 401: the share is over
      }
      return { items: copy.items, pages: copy.pages, rev: copy.rev };
    },
    put: async (items, pages, baseRev) => {
      if (copy.ended) throw ended();
      let rev;
      try { rev = await guestRoutes.put(items, pages, baseRev); } catch (e) { if (/stale/.test(e.message)) throw e; copy.ended = true; throw ended(); }
      Object.assign(copy, { items, pages, rev });
      return rev;
    },
  };
  const editor = (io, start) => {
    const ed = { items: start.items, pages: [] };
    ed.sync = new LiveSync({ ...io, local: () => ed, apply: (items, pages) => Object.assign(ed, { items, pages }), idle: () => true });
    ed.sync.reset(start.items, [], start.rev);
    return ed;
  };
  return { host, copy, joined, guestRoutes, editor };
}

test("host, joining app and the joining app's agent editing at once: every edit stays, on both sides", async () => {
  const { host, copy, joined, guestRoutes, editor } = setup();
  await joined.get();
  const hostEd = editor(guestRoutes, host), benEd = editor(joined, copy);
  hostEd.items = [note("a", "A by host"), hostEd.items[1], ink("h")];
  benEd.items = [benEd.items[0], note("b", "B by Ben"), ink("ben")];
  hostEd.sync.save();
  benEd.sync.save();
  // Ben's agent: read, add, save naming what it read; read again when someone saved first.
  const agent = (async () => {
    for (let i = 0; i < 6; i++) {
      const b = await joined.get();
      try { return await joined.put([...b.items, note("agent", "Ben's agent")], b.pages, b.rev); } catch (e) { if (!/stale/.test(e.message)) throw e; }
    }
    throw new Error("agent never saved");
  })();
  await agent;
  await tick();
  hostEd.sync.pull();
  benEd.sync.pull();
  await tick();
  const want = ["A by host", "B by Ben", "h", "ben", "Ben's agent"];
  assert.deepEqual(label(host.items).sort(), [...want].sort());
  assert.deepEqual(label(hostEd.items), label(host.items));
  assert.deepEqual(label(benEd.items), label(host.items));
  // The joining app's copy is the host's board, at the host's revision.
  assert.deepEqual(copy.items, host.items);
  assert.equal(copy.rev, host.rev);
});

test("after the share ends the copy stays as it was and refuses edits", async () => {
  const { host, copy, joined } = setup();
  await joined.get();
  await joined.put([...copy.items, note("c", "C")], [], copy.rev);
  host.ended = true;
  const kept = await joined.get();
  assert.equal(copy.ended, true);
  assert.deepEqual(label(kept.items), ["A", "B", "C"]);
  await assert.rejects(joined.put([], [], kept.rev), /read-only/);
  assert.deepEqual(label(copy.items), ["A", "B", "C"]);
});
