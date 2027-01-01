// What Escape closes, a phone's Back closes too: one registration puts a layer in both (useDismissOnEscape.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const on = {}, effects = [];
let entries = 0;
globalThis.window = { addEventListener: (type, fn) => (on[type] = fn) };
globalThis.history = { pushState: () => entries++, back: () => { entries--; on.popstate(); } };
globalThis.react = { useRef: (current) => ({ current }), useEffect: (fn) => effects.push(fn()) };
const root = new URL("..", import.meta.url).pathname;
const { outputFiles } = await build({
  stdin: { contents: `export * from "@/lib/useDismissOnEscape"`, resolveDir: root, loader: "ts" }, bundle: true, write: false, format: "esm", alias: { "@": root + "src" },
  plugins: [{ name: "react", setup: (b) => { b.onResolve({ filter: /^react$/ }, () => ({ path: "react", namespace: "stub" })); b.onLoad({ filter: /.*/, namespace: "stub" }, () => ({ contents: "export const { useRef, useEffect } = globalThis.react;" })); } }],
});
const { useDismissOnEscape, layerOpen } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

test("Back and Escape each close the top layer and leave both stacks level", () => {
  const closed = [];
  useDismissOnEscape(true, () => closed.push("dialog"));
  const shutDialog = effects.splice(0);
  useDismissOnEscape(true, () => closed.push("menu"));
  const shutMenu = effects.splice(0);
  assert.equal(entries, 2);
  on.popstate(); entries--; // Back
  assert.deepEqual(closed, ["menu"]);
  shutMenu.forEach((f) => f?.());
  on.keydown({ key: "Escape", preventDefault() {}, stopPropagation() {} });
  assert.deepEqual(closed, ["menu", "dialog"]);
  shutDialog.forEach((f) => f?.());
  assert.equal(entries, 0);
  assert.equal(layerOpen(), false);
});
