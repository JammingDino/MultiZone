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
  stdin: { contents: `export { paintGrid, picturesIn, setPictureSource, knownPicture, onImageLoaded } from "@/components/Board/paint"; export { setPictureRules } from "@/lib/webPictures"`, resolveDir: root, loader: "ts" },
  bundle: true, write: false, format: "esm", alias: { "@": root + "src" }, external: ["mermaid", "function-plot"], logLevel: "silent",
});
const { paintGrid, picturesIn, setPictureSource, knownPicture, onImageLoaded, setPictureRules } = await import("data:text/javascript;base64," + Buffer.from(outputFiles[0].text).toString("base64"));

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

test("a guest's web picture is not fetched when the board is drawn or exported", async () => {
  setPictureRules("show", []);
  const before = made.length;
  await picturesIn([{ ...img("https://guest.example/p.png"), ask: true }]);
  assert.ok(made.slice(before).every((i) => i.src === undefined));
  await picturesIn([img("https://host.example/p.png")]);
  assert.equal(made.at(-1).src, "https://host.example/p.png", "the host's own is");
});

test("dotted paper on a pane squeezed to nothing draws nothing, and doesn't throw", () => {
  for (const [w, h] of [[0, 600], [800, 0]]) assert.doesNotThrow(() => paintGrid(/** @type {any} */ ({}), "dots", { x: 0, y: 0, z: 1 }, 1, w, h, "#000"));
});

test("one that failed is asked for again after a moment, and then longer (T480)", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let asked = 0;
  setPictureSource(() => { asked++; return Promise.reject(new Error("dropped")); });
  const told = [];
  const stop = onImageLoaded((s) => told.push(s));
  const draw = () => picturesIn([img(ref("d"))]);
  await draw();
  await draw();
  assert.equal(asked, 1, "not once a frame");
  t.mock.timers.tick(2000);
  assert.deepEqual(told, [ref("d")], "the boards are told to draw again");
  await draw();
  assert.equal(asked, 2);
  t.mock.timers.tick(2000);
  await draw();
  assert.equal(asked, 2, "the second wait is longer");
  stop();
});
