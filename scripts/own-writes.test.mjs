// A change made elsewhere shows even right after this window's own: nothing is skipped by time (lib/ownWrites.ts),
// and a board card's read is made again when the thing changed while it was out.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";
import { ownWrites } from "../src/lib/ownWrites.ts";

const store = "{ getState: () => ({ chats: [], theme: {}, pendingApprovalByChat: {}, questionsByChat: {}, streamingByChat: {}, appSettings: {} }), subscribe: () => () => {} }";
const stubs = { // what draws or asks the app
  "@/store/app": `export const useApp = ${store}; export const cardScale = () => 1;`,
  "@/lib/chatLock": "export const isLockedNow = () => false; export const useChatLocks = { getState: () => ({ unlocked: {} }), subscribe: () => () => {} };",
  "@/lib/tauri": "module.exports = globalThis.app;",
  "@/lib/gridTheme": "export const LOOK_RADIUS = {}, wornLook = 'chat', lookOf = () => 'chat', paletteOf = () => ({}), wearTheme = () => {};",
  "@/lib/appActivity": "export const appActivity = () => ({}), onAppActivity = () => () => {}, whenSeen = (read) => read;",
  "@/lib/reportError": "export const reportError = () => () => {};",
  "@/lib/remote/phone": "export const phoneStandalone = () => false;",
  "@/lib/notebooks": "export const noteOf = () => ({}), noteWatch = new Set(), seenNote = () => {};",
  "@/lib/notebookRec": "export const pageRecs = () => new Map();",
  "@/components/Goals/openGoals": "export const openGoals = () => {};",
  "./CardThread": "export const threadIn = () => null;",
};

const tick = () => new Promise((r) => setTimeout(r));
const later = () => { let done; const p = new Promise((r) => { done = r; }); return [p, done]; };

test("a row is read only after this window's own writes, and again if one is sent while it is read", async () => {
  const rows = ownWrites(), asked = [];
  const ask = () => { const [p, done] = later(); asked.push(done); return p; };
  const [first, saved] = later();
  void rows.write("theme", first);
  let got = null;
  void rows.read("theme", ask).then((v) => { got = v; });
  await tick();
  assert.equal(asked.length, 0, "waits for the save");
  saved(); await tick();
  const [second, savedToo] = later();
  void rows.write("theme", second); // the user moved on while the read was out
  asked[0]("older"); await tick();
  assert.equal(got, null);
  savedToo(); await tick();
  asked[1]("newest, with the API's change"); await tick();
  assert.equal(got, "newest, with the API's change");
});

test("a failed save or another row's save doesn't hold a read", async () => {
  const rows = ownWrites();
  rows.write("a", Promise.reject(new Error("no"))).catch(() => {});
  rows.write("b", new Promise(() => {}));
  assert.equal(await rows.read("a", async () => 1), 1);
  assert.equal(await rows.read("c", async () => 2), 2);
});

test("a goal that changes while a card's read is out is read again", async () => {
  const reads = []; let changed;
  globalThis.app = { getGoal: () => { const [p, done] = later(); reads.push(done); return p; }, onGoalsChanged: (f) => { changed = f; return Promise.resolve(() => {}); } };
  globalThis.window ??= globalThis; globalThis.document ??= { activeElement: null };
  globalThis.addEventListener ??= () => {}; globalThis.matchMedia ??= () => ({ matches: false });
  const src = new URL("../src", import.meta.url).pathname;
  const { outputFiles } = await build({
    stdin: { contents: `export { goalFor } from "@/components/Board/chatCards"`, resolveDir: src, loader: "ts" }, bundle: true, write: false, format: "esm", alias: { "@": src }, logLevel: "silent",
    plugins: [{ name: "stubs", setup(b) {
      b.onResolve({ filter: /.*/ }, (a) => (stubs[a.path] ? { path: a.path, namespace: "stub" } : undefined));
      b.onLoad({ filter: /.*/, namespace: "stub" }, (a) => ({ contents: stubs[a.path] }));
    } }],
  });
  const { goalFor } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));
  goalFor("g");
  changed({ id: "g" }); // no board open: marked, to be read when next shown
  reads[0]({ title: "old" }); await tick();
  goalFor("g");
  assert.equal(reads.length, 2);
  reads[1]({ title: "new" }); await tick();
  assert.equal(goalFor("g").g.title, "new");
});
