// A rename or a tool given to a zone writes only that: what was changed elsewhere since the page read the zone stays.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const src = new URL("../src", import.meta.url).pathname;
const { outputFiles } = await build({
  stdin: { contents: `export { changeZone } from "@/lib/changeZone"; export { updateFromLibrary } from "@/lib/zoneLibrary";`, resolveDir: src, loader: "ts" },
  bundle: true, write: false, format: "esm", alias: { "@": src }, logLevel: "silent",
  plugins: [{ name: "computer", setup(b) {
    b.onResolve({ filter: /lib\/tauri$/ }, () => ({ path: "api", namespace: "stub" }));
    b.onLoad({ filter: /.*/, namespace: "stub" }, () => ({ contents: "module.exports = globalThis.computer;" }));
  } }],
});
let there;
globalThis.computer = {
  listZones: async () => (there ? [there] : []),
  upsertZone: async (zone, readAt) => {
    if (readAt !== there?.updatedAt) throw new Error("stale: this zone was changed meanwhile, so nothing was saved. Read it again first.");
    there = { ...zone, updatedAt: readAt + 1 };
  },
};
const { changeZone, updateFromLibrary } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

test("a zone changed elsewhere meanwhile keeps that change", async () => {
  const read = { id: "z", name: "Coder", systemPrompt: "old", toolsEnabled: "[]", updatedAt: 1 };
  there = { ...read, systemPrompt: "written by an agent", toolsEnabled: '["calc"]', updatedAt: 5 };
  await changeZone(read, () => ({ name: "Builder" }));
  assert.deepEqual(there, { ...read, name: "Builder", systemPrompt: "written by an agent", toolsEnabled: '["calc"]', updatedAt: 6 });
  await changeZone(read, (now) => ({ toolsEnabled: JSON.stringify([...JSON.parse(now.toolsEnabled), "mail"]) }));
  assert.equal(there.toolsEnabled, '["calc","mail"]', "worked out from what it has now");
});

test("Update from library keeps a name, a model and a connected app's tool given to the zone while it asked", async () => {
  const read = { id: "z", name: "Critic", model: "a", systemPrompt: "mine", toolsEnabled: '["calc"]', toolConfig: "{}", updatedAt: 1 };
  there = { ...read, name: "Renamed", model: "b", toolsEnabled: '["calc","mcp__mail__read"]', updatedAt: 5 };
  await updateFromLibrary(read, { id: "e", systemPrompt: "theirs", toolsEnabled: '["web"]', toolConfig: "{}" });
  assert.deepEqual([there.name, there.model, there.systemPrompt, there.toolsEnabled], ["Renamed", "b", "theirs", '["web","mcp__mail__read"]']);
});

test("a zone deleted meanwhile is not made again", async () => {
  there = undefined;
  await assert.rejects(changeZone({ id: "z", name: "Coder", updatedAt: 1 }, () => ({ name: "Builder" })), /stale/);
});
