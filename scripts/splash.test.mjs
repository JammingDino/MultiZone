// The start-up animations (src/lib/splash.ts): what an unknown setting falls back to, and that all of them end the same way.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { ANIMATIONS, STARTUP_ANIMATIONS, appOpacity, drawSplash, lengthOf, playSplash, startupAnimation } from "../src/lib/splash.ts";

const names = Object.keys(ANIMATIONS);
/** A canvas that keeps what is asked of it, and how solid. */
function paper() {
  const did = [], at = { globalAlpha: 1, globalCompositeOperation: "source-over" }, stack = [];
  const c = new Proxy(at, {
    get: (o, k) => (k === "save" ? () => stack.push({ ...o }) : k === "restore" ? () => Object.assign(o, stack.pop()) : k in o ? o[k]
      : (...a) => { did.push([k, ...a.map((v) => Math.round(v * 1000) / 1000)]); if (k === "stroke") did.push(["with", o.strokeStyle, o.lineWidth, Math.round(o.globalAlpha * 1000) / 1000]); }),
    set: (o, k, v) => { o[k] = v; return true; },
  });
  return { c, did, stack };
}
const col = { accent: [79, 156, 249], bg: [11, 13, 16], light: false };
const frame = (name, t, calm) => { const p = paper(); drawSplash(p.c, name, t, 1600, 1067, col, calm); assert.equal(p.stack.length, 0); return p.did; };

test("a setting that names no animation is Still, and the choices are the backend's", () => {
  for (const v of [undefined, null, "", "through", 3, "toString"]) assert.equal(startupAnimation(v), "still");
  for (const [k] of STARTUP_ANIMATIONS) assert.equal(startupAnimation(k), k);
  const rust = readFileSync(new URL("../src-tauri/src/theme.rs", import.meta.url), "utf8").match(/STARTUP_ANIMATIONS: &\[&str\] = &\[(.*?)\]/)[1];
  assert.deepEqual([...rust.matchAll(/"(\w+)"/g)].map((m) => m[1]), STARTUP_ANIMATIONS.map(([k]) => k));
});

test("every animation finishes on the same mark, holds it without moving, and fades it as the app comes up", () => {
  for (const name of names) {
    const { at } = ANIMATIONS[name], end = lengthOf(name);
    for (const calm of [false, true]) for (const into of [0, 0.1, 0.2]) assert.deepEqual(frame(name, at + into, calm), frame("still", ANIMATIONS.still.at + into, calm), `${name} at ${into}`);
    assert.deepEqual(frame(name, at - 0.001).filter(([k]) => k === "with"), frame(name, at).filter(([k]) => k === "with"), `${name}: nothing jumps where it waits`);
    assert.equal(appOpacity(name, 0), 0); assert.equal(appOpacity(name, at), 0);
    assert.equal(appOpacity(name, end), 1); assert.equal(appOpacity(name, 99), 1);
    assert.ok(frame(name, end).filter(([k]) => k === "with").every((s) => s[3] === 0), `${name}: the mark is gone`);
  }
});

test("with reduced motion the mark does not grow as it goes", () => {
  const scale = (calm) => frame("still", 0.6, calm).find(([k]) => k === "scale")[1], held = frame("still", 0.44).find(([k]) => k === "scale")[1];
  assert.equal(scale(true), held); assert.ok(scale(false) > held);
});

test("a window that gets no frames while nobody sees it still says its picture is up, once", async () => {
  const waiting = [], { c, did } = paper();
  globalThis.requestAnimationFrame = (f) => waiting.push(f);
  let told = 0;
  playSplash({ getContext: () => c }, { name: "still", from: 0.12, calm: false, light: false, W: 1600, H: 1067, dpr: 1, accent: "#4f9cf9", bg: "#0b0d10" }, () => told++);
  await new Promise((r) => setTimeout(r, 220));
  assert.equal(told, 1);
  assert.ok(did.length > 1, "and it is drawn");
  for (let i = 0; i < 3; i++) waiting.shift()(i * 16);
  assert.equal(told, 1, "frames that come later say nothing new");
  delete globalThis.requestAnimationFrame;
});
