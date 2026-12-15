import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

// `a:last-child > *` tells the browser that anything inside an element may change when it stops being the last child, so it
// restyles the element's whole subtree, for every element on the page. A dialog added after #root restyled the entire app.
const LOOSE = /:(?:first|last|only|nth|nth-last)-child(?:\([^)]*\))?[^\s>+~,{]*[\s>+~]+(?:\*|:(?!:))[^\s>+~,{]*\s*(?:,|\{)/;

test("no rule restyles a whole subtree when a first or last child changes", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.equal(LOOSE.exec(css)?.[0], undefined);
  assert.ok(LOOSE.test(".s > .p:last-child > *:last-child {"), "the pattern still finds the rule this was written for");
  assert.ok(!LOOSE.test(".s > .p > *:last-child {"));
});
