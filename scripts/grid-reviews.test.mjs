// The board's review cards (src/components/Board/chatCards.ts): one goes as soon as nothing waits any more.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const dir = new URL("../src/components/Board/", import.meta.url).pathname;
const store = "{ getState: () => ({ chats: [], theme: {}, pendingApprovalByChat: {}, questionsByChat: {}, streamingByChat: {}, appSettings: {} }), subscribe: () => () => {} }";
const stubs = { // what draws or asks the app
  "@/store/app": `export const useApp = ${store}; export const cardScale = () => 1;`,
  "@/lib/chatLock": "export const isLockedNow = () => false; export const useChatLocks = { getState: () => ({ unlocked: {} }), subscribe: () => () => {} };",
  "@/lib/tauri": "module.exports = { pendingQuestions: async () => [] };",
  "@/lib/gridTheme": "export const LOOK_RADIUS = {}, wornLook = 'chat', lookOf = () => 'chat', paletteOf = () => ({}), wearTheme = () => {};",
  "@/lib/appActivity": "export const appActivity = () => ({}), onAppActivity = () => () => {}, whenSeen = (read) => read;",
  "@/lib/reportError": "export const reportError = () => () => {};",
  "@/lib/remote/phone": "export const phoneStandalone = () => false;",
  "@/lib/notebooks": "export const noteOf = () => ({}), noteWatch = new Set(), seenNote = () => {};",
  "@/lib/notebookRec": "export const pageRecs = () => new Map();",
  "@/components/Goals/openGoals": "export const openGoals = () => {};",
  "./CardThread": "export const threadIn = () => null;",
};
globalThis.window ??= globalThis; globalThis.document ??= { activeElement: null };
globalThis.addEventListener ??= () => {}; globalThis.removeEventListener ??= () => {};
globalThis.matchMedia ??= () => ({ matches: false });
const { outputFiles } = await build({
  stdin: { contents: `export { ChatCards } from "./chatCards"`, resolveDir: dir, loader: "ts" }, bundle: true, write: false, format: "esm", alias: { "@": new URL("../src", import.meta.url).pathname },
  plugins: [{ name: "stubs", setup(b) {
    b.onResolve({ filter: /.*/ }, (a) => (stubs[a.path] ? { path: a.path, namespace: "stub" } : undefined));
    b.onLoad({ filter: /.*/, namespace: "stub" }, (a) => ({ contents: stubs[a.path] }));
  } }],
});
const { ChatCards } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

test("a review card goes when what it was for is answered or open, also right after the board's items changed", () => {
  const c = new ChatCards({}, {}); let shown = 1;
  c.kick = c.placeReviews = () => {}; c.emitReviews = () => { shown = c.revs.size; };
  c.revs.set("q|chat", { ofAt: "", chat: "chat", el: { contains: () => false, remove() {} } });
  c.setItems([]); // has everything placed again; nothing waits now
  assert.equal(c.revs.size, 0); assert.equal(shown, 0);
});

test("sending from a review card takes it out once, though that ends the typing in it and places the cards again", () => {
  const c = new ChatCards({}, {}); let out = 0;
  c.kick = c.placeReviews = c.emitReviews = () => {};
  c.revs.set("g|card", { ofAt: "", chat: "", el: { contains: () => false, remove() { if (out++) throw new Error("taken out twice"); c.revSig = null; c.changed(); } } });
  c.setItems([]);
  assert.equal(out, 1);
});
