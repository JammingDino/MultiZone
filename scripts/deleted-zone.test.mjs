// An answer beside the chat's own keeps its place when its zone is deleted: headed "A zone not on this computer", with nothing to ask again.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { build } from "esbuild";

const root = new URL("..", import.meta.url).pathname;
const src = (f) => readFileSync(`${root}src/${f}`, "utf8");

test("a zone is gone only once the zones are here and none is it", async () => {
  const { outputFiles } = await build({
    stdin: { contents: 'export * from "@/lib/zoneById"', resolveDir: root, loader: "ts" }, bundle: true, write: false, format: "esm", alias: { "@": root + "src" }, logLevel: "silent",
    plugins: [{ name: "store", setup(b) {
      b.onResolve({ filter: /store\/app$/ }, () => ({ path: "store", namespace: "stub" }));
      b.onLoad({ filter: /.*/, namespace: "stub" }, () => ({ contents: "export const useApp = () => []" }));
    } }],
  });
  const { zoneGone, goneZoneName } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));
  const s = { zones: [{ id: "a" }], chatOnlyZones: [{ id: "one-chats" }] };
  assert.deepEqual(["a", "one-chats", "deleted", null].map((id) => zoneGone(s, id)), [false, false, true, false]);
  assert.equal(zoneGone({ zones: [], chatOnlyZones: [] }, "a"), false, "still loading");
  assert.equal(goneZoneName(), "A zone not on this computer"); // deleted, or a phone's own: both true
});

test("its column and its error card offer no second answer, and a file has its name", () => {
  const message = src("components/Message/Message.tsx");
  assert.match(message, /canRegenerate=\{canRegenerate && !gone\}/);
  assert.match(message, /gone \? goneZoneName\(\) : fallbackName/);
  const card = src("components/Chat/TurnErrorNotice.tsx");
  assert.match(card, /action = gone \? null : f\.action/);
  assert.match(card, /!gone\.includes\(e\.zoneId \?\? ""\) && classifyUnreachable/);
  assert.match(src("lib/useChatExport.ts"), /if \(m\.zoneId\) zonesById\[m\.zoneId\] = \{ name: goneZoneName\(\)/);
});
