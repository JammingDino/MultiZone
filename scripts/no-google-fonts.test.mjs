// A default start asks Google for nothing: Inter ships with the app (docs/PRIVACY.md).
import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { pickedFontHref } from "../src/lib/fontHref.ts";

const root = new URL("../", import.meta.url);
const read = (p) => readFileSync(new URL(p, root), "utf8");

test("the default font, and Inter by name, request no stylesheet", () => {
  const fallback = read("src/lib/types.ts").match(/^ {2}fontFamily: "(.*)",$/m)[1];
  for (const f of [fallback, undefined, "Inter", "inter"]) assert.equal(pickedFontHref(f), "");
  assert.match(pickedFontHref("Fira Code"), /^https:\/\/fonts\.googleapis\.com\/css2\?family=Fira%20Code:/);
});

test("nothing else in the pages names a Google Fonts address", () => {
  const files = ["index.html", "guest-board.html", "guest-chat.html", ...readdirSync(new URL("src/", root), { recursive: true }).filter((f) => /\.(tsx?|css|html)$/.test(f)).map((f) => `src/${f}`)];
  assert.deepEqual(files.filter((f) => /fonts\.(googleapis|gstatic)\.com/.test(read(f))), ["src/lib/fontHref.ts"]);
});

test("a launch snapshot kept by an older version does not fetch Inter again; a picked font is replayed", () => {
  const script = read("index.html").match(/<script>([\s\S]*?)<\/script>/)[1];
  const replay = (fontHref) => {
    const added = [];
    const document = { documentElement: { setAttribute() {} }, head: { appendChild: (el) => added.push(el.href) }, createElement: () => ({}) };
    new Function("localStorage", "document", script)({ getItem: () => JSON.stringify({ fontHref }) }, document);
    return added;
  };
  const old = "https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;700&display=swap";
  assert.deepEqual(replay(old), []);
  assert.deepEqual(replay(pickedFontHref("Lato")), [pickedFontHref("Lato")]);
});

test("Inter is in the app, with its licence", () => {
  const faces = [...read("src/assets/fonts/inter.css").matchAll(/url\("\.\/([^"]+)"\)/g)].map((m) => m[1]);
  assert.equal(faces.length, 7);
  for (const f of faces) assert.equal(readFileSync(new URL(`src/assets/fonts/${f}`, root)).subarray(0, 4).toString(), "wOF2");
  assert.match(read("public/fonts/Inter-OFL.txt"), /SIL OPEN FONT LICENSE Version 1\.1/);
});
