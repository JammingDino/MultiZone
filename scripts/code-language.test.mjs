// Code after ```py, ```sh or ```c# gets its colours whatever was drawn before it (src/lib/codeLanguage.ts).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { codeLanguage } from "../src/lib/codeLanguage.ts";

test("each short name stands for a language the highlighter can load", () => {
  const loaders = readFileSync(new URL("../node_modules/react-syntax-highlighter/dist/esm/async-languages/prism.js", import.meta.url), "utf8");
  const known = new Set([...loaders.matchAll(/^\s+"?([\w-]+)"?: create/gm)].map((m) => m[1]));
  const src = readFileSync(new URL("../src/lib/codeLanguage.ts", import.meta.url), "utf8");
  const names = [...src.matchAll(/(?:"([^"]+)"|(\w+)): "(\w+)"/g)].map((m) => [m[1] ?? m[2], m[3]]);
  assert.ok(names.length > 40);
  for (const [from, to] of names) {
    assert.ok(known.has(to), to);
    assert.equal(codeLanguage(from), to);
  }
  assert.equal(codeLanguage("Python"), "python");
  assert.equal(codeLanguage("constructor"), "constructor");
});

test("the name after the fence is kept whole", () => {
  const md = readFileSync(new URL("../src/components/Renderers/Markdown.tsx", import.meta.url), "utf8");
  assert.ok(md.includes("/language-(\\S+)/"));
});
