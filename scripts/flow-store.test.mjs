// An open flow and its automation (src/components/Board/flow/store.ts): what is turned on, run, retried or handed to a chat
// is what you see, never the version from before a save that failed.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const dir = new URL("../src/components/Board/flow/", import.meta.url).pathname;
const stubs = { "@/lib/tauri": "module.exports = globalThis.app;", "../chatCards": "module.exports = globalThis.cards;" };
const { outputFiles } = await build({
  stdin: { contents: `export * from "./store"`, resolveDir: dir, loader: "ts" }, bundle: true, write: false, format: "esm", alias: { "@": new URL("../src", import.meta.url).pathname },
  plugins: [{ name: "stubs", setup(b) {
    b.onResolve({ filter: /^(@\/lib\/tauri|\.\.\/chatCards)$/ }, (a) => ({ path: a.path, namespace: "stub" }));
    b.onLoad({ filter: /.*/, namespace: "stub" }, (a) => ({ contents: stubs[a.path] }));
  } }],
});

console.error = () => {}; // reportError also logs what it shows, here with the whole module in the stack
let opened = 0;
/** What the board was told of a frame's size. */
const sized = [];
/** A flow on automation `on`/off, the app refusing the commands in `refuses`; `calls` is what the app was told to do. `kept`: what this device holds. */
async function open(on, refuses, kept = new Map(), first = {}) {
  const calls = [], handed = [], hears = {}, renewed = [];
  let dead = false;
  let t = { id: "t", name: "N", kind: "webhook", config: {}, prompt: "p", zoneId: null, projectId: null, retries: 0, steps: [], enabled: on, maxPerHour: 5, dailyCapUsd: null, updatedAt: 1, ...first };
  const does = (name, fn = () => null) => async (...a) => { if (refuses.includes(name)) throw new Error("no"); calls.push(name); return fn(...a); };
  globalThis.window = globalThis;
  globalThis.addEventListener = (k, fn) => { hears[k] = fn; }; globalThis.removeEventListener = () => {};
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v), removeItem: (k) => kept.delete(k) } });
  globalThis.app = {
    upsertTrigger: does("save", ({ unfinished, updatedAt, ...i }) => {
      if (!i.id) return { ...i, id: "new" };
      assert.ok(!("enabled" in i), "a save says nothing about the switch");
      if (dead || updatedAt !== t.updatedAt) throw new Error("conflict: stale: changed meanwhile");
      t = { ...t, ...i, updatedAt: t.updatedAt + 1, missing: unfinished ? "something" : null, enabled: t.enabled && !unfinished };
      if (refuses.includes("answer lost")) throw new TypeError("Failed to fetch");
      return t;
    }),
    listTriggers: async () => (dead ? [] : [t]), setTriggerEnabled: does("switch", (_, enabled) => (t = { ...t, enabled, updatedAt: t.updatedAt + 1 })),
    fireTrigger: does("run"), retryTriggerRun: does("retry"), answerTriggerApproval: does("answer"), stopTriggerRun: does("stop"),
  };
  globalThis.cards = { autoFor: () => ({ t: dead ? null : t, gone: dead, runs: [{ id: "r", status: "failed", steps: [] }] }), autoWatch: new Set(), readAutos() {} };
  const { makeFlow } = await import("data:text/javascript;base64," + Buffer.from(`${outputFiles[0].text}\n//${++opened}`).toString("base64")); // a module of its own: it keeps the app it was loaded with
  const f = makeFlow("t", { hand: (...a) => handed.push(a), fit: (np, size, _, grow) => sized.push({ np, size, grow }) }, () => {}, (...a) => renewed.push(a));
  const said = async () => { await new Promise((r) => setTimeout(r, 5)); return f.get().note?.text; };
  const elsewhere = (x) => { t = { ...t, ...x, updatedAt: t.updatedAt + 1 }; }; // another window's change, or the app's own
  return { f, calls, handed, renewed, drop: () => { dead = true; }, said, refuses, kept, hears, elsewhere, now: () => t, read: () => globalThis.cards.autoWatch.forEach((w) => w()), name: () => f.get().flow.name };
}

test("after a save that failed nothing of the old version is turned on, retried or handed on", async () => {
  const { f, calls, handed, said } = await open(false, ["save"]);
  f.change((x) => ({ ...x, name: "New" }));
  f.turn(true, "Each time"); f.get().ask.run();
  assert.match(await said(), /^Couldn't turn it on: its last change isn't saved/);
  f.retry();
  assert.match(await said(), /^Couldn't try again/);
  f.hand("s1", { id: "c", title: "Chat" });
  assert.match(await said(), /doesn't get it/);
  assert.deepEqual([calls, handed], [[], []]);
});
test("off is off, saved or not", async () => {
  const { f, calls, said } = await open(true, ["save"]);
  f.change((x) => ({ ...x, name: "New" }));
  f.turn(false);
  assert.match(await said(), /^Off/);
  assert.deepEqual(calls, ["switch"]);
});
test("turn it off, then do it: nothing is done when it can't be turned off", async () => {
  for (const refuses of [["switch"], []]) {
    const { f, said } = await open(true, refuses);
    const steps = f.get().flow.steps.length;
    f.addStep({ id: "x", kind: "run", name: "Extra", prompt: "p" }, null);
    f.get().ask.also.run();
    const text = await said();
    assert.equal(f.get().flow.steps.length, steps + (refuses.length ? 0 : 1), text);
    if (refuses.length) assert.match(text, /^Nothing was changed/);
  }
});

const named = (name) => (x) => ({ ...x, name });
test("a change made elsewhere is shown and never undone by an old undo", async () => {
  const { f, read, elsewhere, name } = await open(false, []);
  f.live(); f.change(named("Mine")); await f.save();
  assert.equal(f.get().back.length, 1);
  elsewhere({ name: "Theirs" }); read();
  assert.deepEqual([name(), f.get().back.length], ["Theirs", 0]);
});
test("two windows change it: the first save stays, the second is one Undo away and nothing runs on it", async () => {
  const { f, calls, said, elsewhere, now, name } = await open(false, []);
  f.change(named("Mine")); elsewhere({ name: "Theirs" });
  f.turn(true, "Each time"); f.get().ask.run();
  assert.match(await said(), /^Couldn't turn it on: it was changed in another window/);
  assert.deepEqual([calls.includes("switch"), now().name, name()], [false, "Theirs", "Theirs"]);
  f.undo(); await f.save();
  assert.deepEqual([now().name, f.get().note], ["Mine", null]);
});
test("another cap or a pause meanwhile doesn't get in the way, and isn't undone", async () => {
  const { f, elsewhere, now } = await open(true, []);
  f.change(named("Mine")); elsewhere({ dailyCapUsd: 2, enabled: false });
  await f.save();
  assert.deepEqual([now().name, now().dailyCapUsd, now().enabled], ["Mine", 2, false]);
});
test("what wasn't saved as the page went is back when it is opened again, unless it was changed since", async () => {
  const a = await open(false, ["save"]);
  a.f.live(); a.f.change(named("Mine")); a.hears.pagehide();
  assert.equal(a.kept.size, 1);
  const b = await open(false, [], a.kept);
  assert.deepEqual([b.name(), await b.said()], ["Mine", "What wasn't saved before is back"]);
  await b.f.save();
  assert.deepEqual([b.now().name, a.kept.size], ["Mine", 0]);
  // It did land and only the answer was lost: nothing to say.
  const c = await open(false, ["save"]);
  c.f.live(); c.f.change(named("N2")); c.hears.pagehide(); await c.said();
  const key = [...c.kept.keys()][0], left = JSON.parse(c.kept.get(key));
  const d = await open(false, [], new Map([[key, JSON.stringify({ ...left, flow: { ...left.flow, name: "N" } })]]));
  assert.deepEqual([d.name(), await d.said(), d.kept.size], ["N", undefined, 0]);
  // Changed since: theirs, and yours with Undo.
  const e = await open(false, [], new Map([[key, JSON.stringify({ ...left, base: 0 })]]));
  assert.deepEqual([e.name(), e.f.get().back[0].name, e.kept.size], ["N", "N2", 0]);
  assert.match(await e.said(), /^It was changed since/);
});
test("a save that landed unheard is this window's own: what was done after it goes on top, nobody else is blamed (T333)", async () => {
  const lost = async () => { const o = await open(false, ["answer lost"]); o.f.live(); o.f.change(named("One")); await o.f.save(); assert.equal(o.now().name, "One"); o.f.change(named("Two")); return o; };
  const a = await lost();
  a.refuses.length = 0;
  await a.f.save(); await a.said();
  assert.deepEqual([a.now().name, a.name(), a.f.get().back.length, a.kept.size], ["Two", "Two", 2, 0]);
  assert.doesNotMatch(a.f.get().note?.text ?? "", /another window/);
  // The page went meanwhile.
  const b = await lost(); b.hears.pagehide();
  const c = await open(false, [], b.kept, { name: "One", updatedAt: 2 });
  assert.deepEqual([c.name(), await c.said()], ["Two", "What wasn't saved before is back"]);
  await c.f.save();
  assert.deepEqual([c.now().name, c.kept.size], ["Two", 0]);
});
test("a save that fails as the tab closes is kept, and one that works leaves nothing behind", async () => {
  for (const refuses of [["save"], []]) {
    const { f, kept, said } = await open(false, refuses);
    const shut = f.live(); f.change(named("Mine")); shut();
    await said();
    assert.equal(kept.size, refuses.length);
  }
});
test("what a step left unfinished switched off is offered back on when it is finished", async () => {
  const { f, said, calls } = await open(true, []);
  f.live(); f.set({ open: "s2" });
  f.change((x) => ({ ...x, steps: [...x.steps, { id: "s2", kind: "run", name: "", prompt: "" }], lines: [...x.lines, { id: "l", from: "s1", port: "", to: "s2" }] }));
  await f.save();
  assert.match(await said(), /^Turned off, because it isn't finished/);
  f.setStep("s2", { prompt: "p" }); await f.save();
  assert.equal(f.get().ask, null, "not while you are in it");
  f.set({ open: null });
  assert.match(f.get().ask.words, /Turn it back on\?.*spends/);
  f.get().ask.run(); await said();
  assert.ok(calls.includes("switch") && f.get().t.enabled);
});
test("yes to a run that waits goes after the save; no and Stop don't wait for it", async () => {
  const { f, calls, said } = await open(false, []);
  f.change(named("Mine")); f.answer({ n: 1 }, true); await said();
  assert.deepEqual(calls, ["save", "answer"]);
  f.change(named("More")); f.stop(); f.answer({ n: 1 }, false); await said();
  assert.deepEqual(calls.slice(2), ["stop", "answer"]);
});
test("what another window left unsaved goes with the automation when it is deleted", async () => {
  const { f, drop, read, kept } = await open(false, []);
  f.live(); kept.set("mz.flow.unsaved.t", JSON.stringify({ base: 1, flow: f.get().flow }));
  drop(); read();
  assert.equal(kept.size, 0);
});
test("one deleted elsewhere is never made again unasked; asked, it is a new one, off, with what you typed", async () => {
  for (const heard of [true, false]) { // the board hears of it first, or the save finds out
    const { f, calls, said, drop, read, renewed, kept } = await open(true, []);
    f.live(); f.change(named("Mine")); drop();
    if (heard) read(); else await f.save();
    await said();
    assert.deepEqual([f.get().t, f.get().gone, calls.length, kept.size], [null, true, heard ? 0 : 1, 0]);
    f.asNew(); f.asNew(); await said();
    assert.equal(renewed.length, 1, "one press, one automation");
    const [from, to] = renewed[0];
    assert.deepEqual([from, to.id, to.name, to.enabled, to.updatedAt], ["t", "new", "Mine", false, undefined]);
  }
});
test("a frame another window sized only grows here until its automation comes, or something is changed here", async () => {
  const { f, elsewhere, read, now } = await open(false, []), pos = {}, off = f.live();
  const grow = () => { f.fit(f.get().flow.at, [600, 200], pos); return sized.at(-1).grow; };
  assert.equal(grow(), false, "opened: as big as its steps need");
  f.elsewhere({ s2: [700, 40] });
  assert.equal(grow(), true);
  assert.deepEqual(sized.at(-1).np, { s2: [700, 40] }, "with the places that came with it");
  f.placed({ s2: [700, 40] });
  assert.equal(grow(), true, "the board tells it again");
  elsewhere({ maxPerHour: 9 }); read();
  assert.equal(f.get().t, now());
  assert.equal(grow(), true, "the same steps with another cap");
  elsewhere({ steps: [{ id: "s2", prompt: "more" }] }); read();
  assert.equal(grow(), false, "the new steps are here");
  f.elsewhere({}); f.change((x) => ({ ...x, at: { s1: [400, 40] } }));
  assert.equal(grow(), false, "a step dragged here");
  off();
});
test("steps placed in one window stay where they are when another, out of sight, gets the new steps", async () => {
  const { f, elsewhere, read } = await open(false, []), off = f.live(), fit = () => { f.fit(f.get().flow.at, [600, 200], {}); return sized.at(-1).np; };
  // Opened, then out of sight: nothing is drawn there, so the frame never tells it (placed) where the steps are.
  f.placed({}); assert.deepEqual(fit(), {});
  const at = { on: [24, 104], s1: [344, 344], s2: [900, 456] };
  f.elsewhere(at); // the board, 40 ms after the step was placed
  elsewhere({ steps: [{ id: "s2", prompt: "more" }] }); read(); // the automation, after 500
  assert.deepEqual(fit(), at);
  // Tidied there, back to the places this window had first: those hold too.
  f.elsewhere({}); assert.deepEqual(fit(), {});
  off();
});
test("an older word of the frame, its steps in another order, never moves a step that was dragged since", async () => {
  const { f } = await open(false, []), off = f.live(), fit = () => f.fit(f.get().flow.at, [600, 200], {});
  const put = (at) => { f.change((x) => ({ ...x, at })); fit(); };
  f.placed({}); fit();
  put({ on: [24, 104], a1: [344, 344] });
  put({ on: [24, 104], a1: [344, 500] });
  f.placed({ a1: [344, 344], on: [24, 104] }); // the first of the two, as the app gives it back
  assert.deepEqual(f.get().flow.at.a1, [344, 500]);
  f.placed({ a1: [344, 500], on: [24, 104] });
  put({ on: [24, 104], a1: [344, 700] });
  f.elsewhere({ a1: [8, 8], on: [24, 104] }); // from another window
  put({ on: [24, 104], a1: [344, 900] });
  f.placed({ a1: [344, 700], on: [24, 104] }); f.placed({ a1: [8, 8], on: [24, 104] }); // both told late
  assert.deepEqual(f.get().flow.at.a1, [344, 900]);
  off();
});
test("changed elsewhere, a yes asked for or a place picked before goes: it was about the steps as they were (T287)", async () => {
  const { f, elsewhere, read } = await open(true, []), off = f.live();
  f.addStep({ id: "x", kind: "run", name: "Extra", prompt: "p" }, null);
  assert.ok(f.get().ask, "it is on, so it asks first");
  elsewhere({ steps: [{ id: "s2", prompt: "more" }] }); read();
  assert.equal(f.get().ask, null);
  off();
});
