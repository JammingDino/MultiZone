// What the page still holds of a chat once its lock closes (T320).
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const src = new URL("../src", import.meta.url).pathname;
const { outputFiles } = await build({
  stdin: { contents: `export { useApp } from "@/store/app"; export { useTts } from "@/store/tts"; export { setUnlocked, useChatLocks } from "@/lib/chatLock"; export { dropTranscripts, watchIdle } from "@/components/Chat/LockGate";`, resolveDir: src, loader: "ts" },
  bundle: true, write: false, format: "esm", platform: "browser", jsx: "automatic", alias: { "@": src }, define: { "import.meta.env": "{}" }, loader: { ".css": "empty" }, logLevel: "silent",
});
const answers = {};
const stored = {}, seen = {};
globalThis.localStorage = { getItem: (k) => stored[k] ?? null, setItem() {}, removeItem() {}, key: () => null, length: 0 };
globalThis.window = globalThis;
globalThis.location = new URL("tauri://localhost/");
globalThis.document = { visibilityState: "visible", hasFocus: () => true, addEventListener: (type, f) => (seen[type] ??= []).push(f), createElement: () => ({ style: {} }), documentElement: { toggleAttribute() {}, setAttribute() {}, style: {} } };
globalThis.addEventListener = (type, f) => (seen[type] ??= []).push(f); globalThis.removeEventListener ??= () => {};
globalThis.PointerEvent ??= class {};
globalThis.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
const later = globalThis.setTimeout;
globalThis.setTimeout = (f, ms, ...a) => { const t = later(f, ms, ...a); if (ms > 1000) t.unref(); return t; };
globalThis.__TAURI_INTERNALS__ = { invoke: async (c, a) => (answers[c] ? answers[c](a) : []), transformCallback: () => 0 };
const { useApp, useTts, setUnlocked, useChatLocks, dropTranscripts, watchIdle } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

const app = useApp.getState;
const chats = [{ id: "shut", title: "t", lockKind: "chat" }, { id: "branch", title: "t", parentChatId: "shut" }, { id: "free", title: "t" }];
useApp.setState({ refreshChats: async () => {} });
const msg = (id, chatId) => ({ id, chatId, role: "assistant", content: "[]", createdAt: 1, zoneId: null, toolCalls: null });
function open(speaking, replayChatId) {
  setUnlocked("shut", true);
  const each = (v) => Object.fromEntries(chats.map((c) => [c.id, v(c.id)]));
  useApp.setState({ chats, chatsLoaded: true, replayChatId, messagesByChat: each((id) => [msg(`m-${id}`, id)]), reviewsByChat: each(() => []), unsentByChat: each(() => [{ id: "u", at: 1, input: [] }]) });
  useTts.setState({ activeMessageId: speaking, status: "playing" });
}

test("a lock that closes takes its chats' messages, replay and voice off the page, and nothing the user hasn't sent", () => {
  open("m-branch", "branch");
  dropTranscripts("shut");
  assert.deepEqual(Object.keys(app().messagesByChat), ["free"]);
  assert.deepEqual(Object.keys(app().reviewsByChat), ["free"]);
  assert.equal(app().replayChatId, null);
  assert.equal(useTts.getState().activeMessageId, null);
  assert.deepEqual(Object.keys(app().unsentByChat), ["shut", "branch", "free"]);
});

test("another chat's replay and voice go on", () => {
  open("m-free", "free");
  dropTranscripts("shut");
  assert.equal(app().replayChatId, "free");
  assert.equal(useTts.getState().activeMessageId, "m-free");
});

test("a chat locked while it was being read stays off the page", async () => {
  open(null, null);
  let give;
  answers.get_messages = () => new Promise((r) => (give = r));
  const reading = app().loadMessages("shut");
  dropTranscripts("shut");
  give([msg("m", "shut")]);
  await reading;
  assert.equal(app().messagesByChat.shut, undefined);
});

test("a chat given a lock on another screen leaves this page too: its messages, its replay, and what a search found in it", () => {
  const before = [{ id: "own", title: "t" }, { id: "free", title: "t" }];
  useApp.setState({ chats: before, replayChatId: "own", messagesByChat: { own: [msg("m", "own")], free: [msg("n", "free")] } });
  assert.equal(useChatLocks.getState().shut.has("own"), false);
  useApp.setState({ chats: [{ ...before[0], lockKind: "app" }, before[1]] });
  assert.deepEqual(Object.keys(app().messagesByChat), ["free"]);
  assert.equal(app().replayChatId, null);
  assert.deepEqual([...useChatLocks.getState().shut], ["own"]);
  setUnlocked("own", true);
  assert.equal(useChatLocks.getState().shut.size, 0);
});

test("a window left alone doesn't close an unlock that another window is using", (t) => {
  t.mock.timers.enable({ apis: ["setInterval", "Date"], now: 1e12 });
  useApp.setState({ chats: [{ id: "own", title: "t", lockKind: "app" }] });
  watchIdle();
  t.mock.timers.setTime(1e12 + 3600_000);
  setUnlocked("own", false);
  setUnlocked("own", true); // here or in another window: someone just typed its password
  const check = () => (seen.visibilitychange.forEach((f) => f()), useChatLocks.getState().unlocked.length);
  assert.equal(check(), 1);
  t.mock.timers.setTime(Date.now() + 16 * 60_000);
  stored["ui.lockActive"] = String(Date.now() - 60_000);
  assert.equal(check(), 1);
  t.mock.timers.setTime(Date.now() + 15 * 60_000);
  assert.equal(check(), 0);
});

test("idle time counts from no later than now", (t) => {
  t.mock.timers.enable({ apis: ["setInterval", "Date"], now: 3e12 });
  setUnlocked("own", false);
  setUnlocked("own", true);
  const check = () => (seen.visibilitychange.forEach((f) => f()), useChatLocks.getState().unlocked.length);
  stored["ui.lockActive"] = String(Date.now());
  t.mock.timers.setTime(2e12);
  assert.equal(check(), 1);
  t.mock.timers.setTime(2e12 + 15 * 60_000);
  assert.equal(check(), 0);
});

test("the first key or touch after a sleep doesn't count as never having left", (t) => {
  t.mock.timers.enable({ apis: ["setInterval", "Date"], now: 4e12 });
  delete stored["ui.lockActive"];
  setUnlocked("own", false);
  setUnlocked("own", true);
  t.mock.timers.setTime(4e12 + 8 * 3600_000); // no timer ran in between
  seen.keydown.forEach((f) => f({}));
  assert.equal(useChatLocks.getState().unlocked.length, 0);
});
