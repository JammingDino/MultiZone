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

let opened = 0;
/** A flow on automation `on`/off, the app refusing the commands in `refuses`; `calls` is what the app was told to do. */
async function open(on, refuses) {
  const calls = [], handed = [];
  let t = { id: "t", name: "N", kind: "webhook", config: {}, prompt: "p", zoneId: null, projectId: null, retries: 0, steps: [], enabled: on, maxPerHour: 5, dailyCapUsd: null, updatedAt: 1 };
  const does = (name, fn = () => null) => async (...a) => { if (refuses.includes(name)) throw new Error("no"); calls.push(name); return fn(...a); };
  globalThis.window = globalThis;
  globalThis.app = {
    upsertTrigger: does("save", (i) => (t = { ...t, ...i, updatedAt: t.updatedAt + 1 })), setTriggerEnabled: does("switch", (_, enabled) => (t = { ...t, enabled, updatedAt: t.updatedAt + 1 })),
    fireTrigger: does("run"), retryTriggerRun: does("retry"),
  };
  globalThis.cards = { autoFor: () => ({ t, gone: false, runs: [{ id: "r", status: "failed", steps: [] }] }), autoWatch: new Set(), readAutos() {} };
  const { makeFlow } = await import("data:text/javascript;base64," + Buffer.from(`${outputFiles[0].text}\n//${++opened}`).toString("base64")); // a module of its own: it keeps the app it was loaded with
  const f = makeFlow("t", { hand: (...a) => handed.push(a) }, () => {});
  const said = async () => { await new Promise((r) => setTimeout(r, 5)); return f.get().note.text; };
  return { f, calls, handed, said, name: () => f.get().flow.name };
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
