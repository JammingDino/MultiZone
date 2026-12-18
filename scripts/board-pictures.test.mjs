// Pictures kept beside the board (R30 option B): an item's src may be `blob:<sha256>`; paint.ts fetches it once, an export
// waits for it, and a picture just pasted is never fetched back.
import test from "node:test";
import assert from "node:assert/strict";
import { build } from "esbuild";

const made = [];
globalThis.Image = class {
  constructor() { made.push(this); }
  set src(v) { this._src = v; queueMicrotask(() => this.onload?.()); }
  get src() { return this._src; }
  decode() { return this._src?.startsWith("data:") ? Promise.resolve() : Promise.reject(new Error("not a picture")); }
};
const root = new URL("..", import.meta.url).pathname;
const { outputFiles } = await build({
  stdin: { contents: `export { picturesIn, setPictureSource, knownPicture, onImageLoaded } from "@/components/Board/paint"`, resolveDir: root, loader: "ts" },
  bundle: true, write: false, format: "esm", alias: { "@": root + "src" }, external: ["mermaid", "function-plot"], logLevel: "silent",
});
const { picturesIn, setPictureSource, knownPicture, onImageLoaded } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

const ref = (c) => "blob:" + c.repeat(64);
const img = (src) => ({ t: "image", x: 0, y: 0, w: 1, h: 1, src });

test("a picture by reference is fetched once, and an export waits until it is in", async () => {
  const asked = [];
  let give;
  setPictureSource((h) => { asked.push(h); return new Promise((r) => { give = r; }); });
  const loaded = [];
  const stop = onImageLoaded((s) => loaded.push(s));
  let done = false;
  const waiting = picturesIn([img(ref("a")), img(ref("a")), { t: "note" }]).then(() => { done = true; });
  await new Promise((r) => setTimeout(r, 5));
  assert.equal(done, false, "not before the picture came");
  assert.deepEqual(asked, ["a".repeat(64)], "asked for once");
  give("data:image/png;base64,AAAA");
  await waiting;
  assert.equal(made.at(-1).src, "data:image/png;base64,AAAA", "drawn from the picture itself");
  assert.deepEqual(loaded, [ref("a")], "told by the reference the items hold");
  stop();
});

test("a picture just pasted is known under its reference and never fetched back; a data URL is drawn as before", async () => {
  const asked = [];
  setPictureSource((h) => { asked.push(h); return Promise.resolve("data:x"); });
  knownPicture(ref("b"), "data:image/png;base64,BBBB");
  await picturesIn([img(ref("b")), img("data:image/png;base64,CCCC")]);
  assert.deepEqual(asked, []);
  assert.ok(made.some((m) => m.src === "data:image/png;base64,CCCC"));
});

test("one that cannot be fetched does not hold an export up", async () => {
  setPictureSource(() => Promise.reject(new Error("gone")));
  await picturesIn([img(ref("c"))]); // resolves
  assert.ok(true);
});
