// What the page still holds of a chat once its lock closes (T320).
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const src = new URL("../src", import.meta.url).pathname;
const { outputFiles } = await build({
  stdin: { contents: `export { useApp } from "@/store/app"; export { useTts } from "@/store/tts"; export { setUnlocked } from "@/lib/chatLock"; export { dropTranscripts } from "@/components/Chat/LockGate";`, resolveDir: src, loader: "ts" },
  bundle: true, write: false, format: "esm", platform: "browser", jsx: "automatic", alias: { "@": src }, define: { "import.meta.env": "{}" }, loader: { ".css": "empty" }, logLevel: "silent",
});
const answers = {};
globalThis.localStorage = { getItem: () => null, setItem() {}, removeItem() {}, key: () => null, length: 0 };
globalThis.window = globalThis;
globalThis.location = new URL("tauri://localhost/");
globalThis.document = { visibilityState: "visible", hasFocus: () => true, addEventListener() {}, createElement: () => ({ style: {} }), documentElement: { toggleAttribute() {}, setAttribute() {}, style: {} } };
globalThis.addEventListener ??= () => {}; globalThis.removeEventListener ??= () => {};
globalThis.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
const later = globalThis.setTimeout;
globalThis.setTimeout = (f, ms, ...a) => { const t = later(f, ms, ...a); if (ms > 1000) t.unref(); return t; };
globalThis.__TAURI_INTERNALS__ = { invoke: async (c, a) => (answers[c] ? answers[c](a) : []), transformCallback: () => 0 };
const { useApp, useTts, setUnlocked, dropTranscripts } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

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
