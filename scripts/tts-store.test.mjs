// Reading aloud (src/store/tts.ts): a sentence that comes back in several parts (long text from a server whose sound isn't MP3)
// is heard whole and in order, and pause, stop and another reading work between its parts as they do between sentences (T489).
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const dir = new URL("../src/store/", import.meta.url).pathname;
const stubs = { "@/lib/tauri": "module.exports = globalThis.app;", "@/store/app": "module.exports = { useApp: { getState: () => ({ appSettings: { ttsPrefetch: 2 } }) } };" };
const { outputFiles } = await build({
  stdin: { contents: `export * from "./tts"`, resolveDir: dir, loader: "ts" }, bundle: true, write: false, format: "esm", alias: { "@": new URL("../src", import.meta.url).pathname },
  plugins: [{ name: "stubs", setup(b) {
    b.onResolve({ filter: /^@\/(lib\/tauri|store\/app)$/ }, (a) => ({ path: a.path, namespace: "stub" }));
    b.onLoad({ filter: /.*/, namespace: "stub" }, (a) => ({ contents: stubs[a.path] }));
  } }],
});

/** Every sound made so far; a sound ends when the test says so. */
let sounds = [];
globalThis.Audio = class {
  constructor(src) { this.name = src.split(",")[1]; this.src = src; this.playing = false; sounds.push(this); }
  async play() { this.playing = true; }
  pause() { this.playing = false; }
};
const wav = (audio) => ({ audio, mime: "audio/wav", parts: [] });
globalThis.app = {
  synthesizeSpeech: async (text) => (text.startsWith("Long") ? { audio: "", mime: "audio/wav", parts: [wav("one"), wav("two"), wav("three")] } : wav(text.split(" ")[0])),
};
const { useTts } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));
const rest = (ms = 200) => new Promise((r) => setTimeout(r, ms));
const heard = () => sounds.map((s) => s.name);
const now = () => sounds.filter((s) => s.playing).map((s) => s.name);
const end = async () => { const s = sounds.at(-1); s.playing = false; s.onended?.(); await rest(); };
const read = async (id, text) => { sounds = []; void useTts.getState().readAloud(id, "c", text, null); await rest(); };

test("a sentence in parts is heard whole, in its place", async () => {
  await read("a", "First sentence. Long sentence. Last sentence.");
  for (const name of ["First", "one", "two", "three", "Last"]) {
    assert.deepEqual([now(), useTts.getState().status, useTts.getState().activeMessageId], [[name], "playing", "a"]);
    await end();
  }
  assert.deepEqual(heard(), ["First", "one", "two", "three", "Last"]);
  assert.deepEqual([useTts.getState().status, useTts.getState().activeMessageId], ["idle", null]);
});

test("pause holds a part, and the next one", async () => {
  await read("b", "Long sentence.");
  useTts.getState().pause();
  assert.deepEqual([now(), useTts.getState().status], [[], "paused"]);
  useTts.getState().resume();
  assert.deepEqual([now(), useTts.getState().status], [["one"], "playing"]);
  // Its sound had just ended when pause was pressed.
  sounds[0].playing = false;
  sounds[0].onended();
  useTts.getState().pause();
  await rest(300);
  assert.deepEqual([now(), useTts.getState().status], [[], "paused"]);
  useTts.getState().resume();
  await rest();
  assert.deepEqual([now(), useTts.getState().status], [["two"], "playing"]);
  useTts.getState().stop();
});

test("stop leaves the other parts unsaid, and another reading starts at its own beginning", async () => {
  await read("c", "Long sentence. Last sentence.");
  useTts.getState().stop();
  await rest();
  assert.deepEqual([heard(), now(), useTts.getState().status], [["one"], [], "idle"]);
  await read("d", "Long sentence.");
  void useTts.getState().readAloud("e", "c", "Other sentence.", null);
  await rest();
  assert.deepEqual([heard(), now(), useTts.getState().activeMessageId], [["one", "Other"], ["Other"], "e"]);
  await end();
  assert.equal(useTts.getState().status, "idle");
});
