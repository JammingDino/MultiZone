// Arabic and Hebrew paragraphs run right to left in an answer, a sent message and a text box (styles.css, Markdown.tsx).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

test("each paragraph takes the direction of its own words", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  assert.match(css, /\.markdown :is\(p, li,[^{]*\.mz-own-words, textarea \{\s*unicode-bidi: plaintext;/);
  const md = readFileSync(new URL("../src/components/Renderers/Markdown.tsx", import.meta.url), "utf8");
  for (const tag of ["ul", "ol", "blockquote"]) assert.ok(md.includes(`<${tag} dir="auto"`), tag);
});
