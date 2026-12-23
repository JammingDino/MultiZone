// The notebooks a window holds (src/lib/notebooks.ts): what is kept once nothing shows one, and after a gap in the events.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const tick = () => new Promise((r) => setTimeout(r));

test("a notebook read as its card went is read again by the next one, and after a gap in the events", async () => {
  const asked = [], mounts = [];
  globalThis.window = globalThis;
  globalThis.noteApi = {
    getNotebook: (id) => new Promise((r) => asked.push((words) => r({ id, title: words, lines: [words], segments: [], timeline: [], entries: [] }))),
    listNotebooks: async () => [],
    onNotebooksChanged: async () => () => {},
    onBoardsChanged: async () => () => {},
  };
  const stubs = { react: "export const useEffect = (f) => globalThis.effect(f), useSyncExternalStore = (_, get) => get();", "./tauri": "module.exports = globalThis.noteApi;" };
  const { outputFiles } = await build({
    entryPoints: ["src/lib/notebooks.ts"], bundle: true, format: "esm", write: false,
    plugins: [{ name: "stubs", setup(b) {
      b.onResolve({ filter: /.*/ }, (a) => (a.path in stubs ? { path: a.path, namespace: "stub" } : undefined));
      b.onLoad({ filter: /.*/, namespace: "stub" }, (a) => ({ contents: stubs[a.path] }));
    } }],
  });
  const { useNote, noteOf, rereadNotes } = await import(`data:text/javascript;base64,${Buffer.from(outputFiles[0].text).toString("base64")}`);
  globalThis.effect = (f) => mounts.push(f());
  const show = () => { useNote("n"); return mounts.pop(); };

  const hide = show();
  hide(); // closed before its words came
  asked[0]("old"); await tick();
  assert.deepEqual([noteOf("n").nb.title, noteOf("n").full, noteOf("n").nb.lines], ["old", false, []]);

  show();
  assert.equal(asked.length, 2, "read again");
  asked[1]("new"); await tick();
  assert.deepEqual([noteOf("n").full, noteOf("n").nb.lines], [true, ["new"]]);

  rereadNotes();
  assert.equal(asked.length, 3);
});
