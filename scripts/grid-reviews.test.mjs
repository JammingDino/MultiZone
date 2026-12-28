// The board's review cards (src/components/Board/chatCards.ts): one goes as soon as nothing waits any more.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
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
  "@/lib/today": "export const onNewDay = () => () => {};", // its timer would keep the test from ending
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

test("on the way in, what is far already is laid out for the glide's end as well", () => {
  const c = new ChatCards({}, {}), far = { x: 0, y: 0, z: 0.1 }, near = { x: 0, y: 0, z: 1 }, placed = [];
  const card = (x) => ({ lv: 0, S: far, el: {}, it: { x, y: 0, w: 400, h: 300 } }), here = card(100), beside = card(600), away = card(5000);
  c.own = (v) => v; c.kick = c.placeFrames = () => {}; c.place = (k) => { placed.push(k.it.x); k.S = c.spot(k.el, k.it, false).S; };
  c.cards = new Map([here, beside, away].entries()); c.W = 1280; c.H = 800; c.V = far; c.L = { S: far };
  c.ahead(near);
  assert.deepEqual([...placed, ...c.todo.map((k) => k.it.x)].sort(), [100, 600], "those in sight at its end: one now, the rest a frame each");
  assert.equal(beside.S.z, 1, "the one nearest its middle first");
  assert.match(c.spot({}, here.it, false).at(0, 0), /scale\(0\.1\)/, "so is a goal or a widget there, scaled as a picture until then");
  c.early.clear(); c.ahead({ x: 0, y: 0, z: 0.05 }); // on the way out it stays the picture it was
  assert.deepEqual(c.todo, []); assert.equal(c.spot({}, here.it, false).S.z, 0.1);
});

test("in and straight back out to the very view it left, what was laid out for the way in is laid out again", () => {
  const c = new ChatCards({}, {}), far = { x: 0, y: 0, z: 0.1 }, near = { x: 0, y: 0, z: 1 }, placed = [];
  const card = { lv: 0, S: far, el: {}, it: { x: 100, y: 0, w: 400, h: 300 } };
  c.own = (v) => v; c.kick = c.placeFrames = c.frameBadges = c.ripenWins = c.placeNotes = c.rezoom = () => {}; c.place = (k) => { k.S = c.spot(k.el, k.it, false).S; placed.push(k.S.z); };
  c.cards = new Map([["a", card]]); c.W = c.lastW = 1280; c.H = c.lastH = 800; c.V = { ...far }; c.L = card.L = { S: far }; c.laid = { ...far }; c.beats = 1;
  c.ahead(near); assert.equal(card.S.z, 1);
  c.V = { ...far }; c.moved = -Infinity; c.frame(1000);
  assert.deepEqual([...placed, card.S.z], [1, 0.1, 0.1]);
});

test("whatever is laid out ahead is scaled from its top left corner, where its place is counted from", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  for (const kind of [".mz-gc", ".mz-goal", ".mz-rc"]) assert.match(css.split(`\n${kind} {`)[1].split("}")[0], /transform-origin: 0 0/, kind);
});
