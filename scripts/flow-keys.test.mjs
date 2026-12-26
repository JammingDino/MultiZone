// The automation editor's keys and a finger's taps (src/components/Board/flow): small faults that must stay fixed (T379).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { build } from "esbuild";

const dir = new URL("../src/components/Board/flow/", import.meta.url).pathname;
const stubs = {
  "@/store/app": "export const cardScale = () => 1;",
  "react": "export const useRef = (v) => ({ current: v }); export const useEffect = (f) => f();",
  "lucide-react": "export const Ban = 0, Link2 = 0;",
  "./store": "export const useF = () => globalThis.F; export const useFlow = () => null;",
};
const { outputFiles } = await build({
  stdin: { contents: `export * from "./link"`, resolveDir: dir, loader: "ts" }, bundle: true, write: false, format: "esm", jsx: "automatic", external: ["react/jsx-runtime"],
  plugins: [{ name: "stubs", setup(b) {
    b.onResolve({ filter: /^(@\/store\/app|react|lucide-react|\.\/store)$/ }, (a) => ({ path: a.path, namespace: "stub" }));
    b.onResolve({ filter: /^react\/jsx-runtime$/ }, () => ({ path: import.meta.resolve("react/jsx-runtime"), external: true }));
    b.onLoad({ filter: /.*/, namespace: "stub" }, (a) => ({ contents: stubs[a.path] }));
  } }],
});
const hears = {};
globalThis.window = globalThis;
globalThis.addEventListener = (type, f) => { (hears[type] ??= []).push(f); };
const { flowKeys, useOpenFocus, lastAt } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

test("a key pressed in a menu or panel drawn elsewhere on the page is not the editor's", () => {
  let undone = 0;
  const press = (inside) => flowKeys({ undo: () => undone++ }, { key: "z", ctrlKey: true, target: {}, currentTarget: { contains: () => inside }, preventDefault() {}, stopPropagation() {} });
  press(false);
  assert.equal(undone, 0);
  press(true);
  assert.equal(undone, 1);
  assert.match(readFileSync(dir + "canvas.tsx", "utf8"), /e\.key === "Escape" && !e\.defaultPrevented && keyInside\(e\)/);
  assert.ok(!readFileSync(dir + "bar.tsx", "utf8").includes("onKeyDown={(e) => e.stopPropagation()}"), "it kept Escape from the menu itself");
});

test("the click of the tap that opened a step presses nothing that came up under the finger", () => {
  globalThis.F = { root: { querySelector: () => ({ focus() {}, contains: () => true }) } };
  const click = () => { let stopped = false; for (const f of hears.click) f({ target: { closest: () => ({}) }, preventDefault: () => { stopped = true; }, stopPropagation() {} }); return stopped; };
  lastAt.type = "touch";
  assert.equal(click(), false, "a tap that opened nothing");
  useOpenFocus("s1");
  assert.equal(click(), true);
  lastAt.type = "mouse";
  assert.equal(click(), false);
});

test("a phone colours the dots of its last runs, and an open step keeps the colour of what it asks", () => {
  assert.match(readFileSync(dir + "flow.css", "utf8"), /\n\.fe-phone \{ --on: var\(--color-text\);/);
  assert.match(readFileSync(dir + "list.tsx", "utf8"), /data-tone=\{open && \(!d \|\| d\.state === "done"\) \? "done" : toneOf\(d\)\}/);
});
