// An editor that saves itself loses nothing when it is left, also when a save was refused (T199).
import test from "node:test";
import assert from "node:assert/strict";
import { autosaver } from "../src/lib/useAutosave.ts";
const tick = (ms = 5) => new Promise((r) => setTimeout(r, ms));

/** An editor on item "a" whose saves fail while `disk.full`. */
function editor(limit) {
  const disk = { full: false, saved: [] };
  const said = [];
  const saver = autosaver((e) => said.push(e.message), limit);
  const write = (v) => async () => { if (disk.full) throw new Error("disk full"); disk.saved.push(v); };
  return { disk, said, saver, write };
}

test("a change waiting for its beat is written when the editor closes or moves on", async () => {
  const { disk, saver, write } = editor();
  saver.next("a", write("a1"), 1000)?.();
  saver.next("b", write("b1"), 1000)?.();
  await tick();
  assert.deepEqual(disk.saved, ["a1"]);
  saver.leave();
  await tick();
  assert.deepEqual(disk.saved, ["a1", "b1"]);
});

test("a refused save is tried again when the editor closes, once", async () => {
  const { disk, said, saver, write } = editor();
  disk.full = true;
  saver.next("a", write("a1"), 1);
  await tick();
  disk.full = false;
  saver.leave();
  await tick();
  assert.deepEqual(disk.saved, ["a1"]);
  saver.leave();
  await tick();
  assert.deepEqual([disk.saved, said], [["a1"], []]);
});

test("a save that still fails with the editor gone is said", async () => {
  const { disk, said, saver, write } = editor();
  disk.full = true;
  saver.next("a", write("a1"), 1);
  await tick();
  saver.leave();
  await tick();
  assert.deepEqual(said, ["disk full"]);
});

test("the newest change is the one tried again, and a deleted item is not written back", async () => {
  const { disk, saver, write } = editor();
  disk.full = true;
  saver.next("a", write("a1"), 1);
  await tick();
  saver.next("a", write("a2"), 1000)?.();
  disk.full = false;
  saver.leave();
  await tick();
  assert.deepEqual(disk.saved, ["a2"]);
  saver.next("a", write("a3"), 1000)?.();
  saver.drop();
  saver.leave();
  await tick();
  assert.deepEqual(disk.saved, ["a2"]);
});

test("an earlier save that fails late, or lands late, never goes over a newer one", async () => {
  const { disk, said, saver, write } = editor();
  let settle;
  const slow = (v, fail) => () => new Promise((ok, no) => { settle = () => (fail ? no(new Error("busy")) : (disk.saved.push(v), ok())); });
  for (const fail of [true, false]) {
    disk.saved.length = 0;
    saver.next("a", slow("a1", fail), 1);
    await tick();
    saver.next("a", write("a2"), 1);
    await tick();
    settle();
    await tick();
    saver.leave();
    await tick();
    assert.equal(disk.saved.at(-1), "a2", `a1 ${fail ? "failed" : "landed"} after a2 was asked for`);
  }
  assert.deepEqual(said, []);
});

test("a save under way when its item is deleted doesn't bring it back", async () => {
  const { disk, said, saver, write } = editor();
  let refuse;
  let tries = 0;
  saver.next("a", () => (tries++ ? write("a1")() : new Promise((_, no) => { refuse = no; })), 1);
  await tick();
  saver.drop();
  refuse(new Error("busy"));
  await tick();
  saver.leave();
  await tick();
  assert.deepEqual([disk.saved, said, tries], [[], [], 1]);
});

test("a save that never answers holds up neither the next change nor another item", async () => {
  const { disk, said, saver, write } = editor(200);
  // The limit leaves room for the three ticks before it on a busy machine.
  const never = () => new Promise(() => {});
  saver.next("a", never, 1);
  await tick();
  saver.next("a", write("a2"), 1);
  await tick();
  saver.next("b", write("b1"), 1);
  await tick();
  assert.deepEqual(disk.saved, ["b1"], "another item doesn't wait");
  await tick(300);
  assert.deepEqual(disk.saved, ["b1", "a2"], "given up on, the newest goes next");
  saver.next("c", never, 1);
  await tick();
  saver.leave();
  await tick(300);
  assert.equal(said.length, 1, "one that never answers with its editor gone is said");
});

test("a switch in Settings whose save fails says so: it only snapped back", async () => {
  const src = (await import("node:fs")).readFileSync(new URL("../src/store/app.ts", import.meta.url), "utf8");
  for (const f of ["setAppSettings: inOrder", "setTheme: inOrder", "async setDefaultZone(id) {"]) {
    const at = src.indexOf(f);
    assert.match(src.slice(at, src.slice(at).search(/\n  \}\)?,/) + at), /catch \(e\) \{[^]*reportError\("Your change wasn't saved"\)\(e\)/, f);
  }
});

test("the app is told of a change from the key until it is saved or refused, so quitting can wait for it", async () => {
  let on = 0;
  const saver = autosaver(() => {}, undefined, (n) => { on += n; });
  let landed;
  const slow = () => new Promise((r) => { landed = r; });
  saver.next("a", slow, 1000)?.();
  assert.equal(on, 0, "each key ends the beat of the one before");
  saver.next("a", slow, 1);
  assert.equal(on, 1);
  await tick();
  assert.equal(on, 1, "asked for, not answered yet");
  landed();
  await tick();
  assert.equal(on, 0);
  saver.next("a", async () => { throw new Error("disk full"); }, 1);
  await tick();
  assert.equal(on, 0, "a refused one waits for the next change: quitting does not wait for it");
});
