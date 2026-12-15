import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

// `a:last-child > *` tells the browser that anything inside an element may change when it stops being the last child, so it
// restyles the element's whole subtree, for every element on the page. A dialog added after #root restyled the entire app.
const LOOSE = /:(?:first|last|only|nth|nth-last)-child(?:\([^)]*\))?[^\s>+~,{]*[\s>+~]+(?:\*|:(?!:))[^\s>+~,{]*\s*(?:,|\{)/;

test("no rule restyles a whole subtree when a first or last child changes", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.equal(LOOSE.exec(css)?.[0], undefined);
  assert.ok(LOOSE.test(".s > .p:last-child > *:last-child {"), "the pattern still finds the rule this was written for");
  assert.ok(!LOOSE.test(".s > .p > *:last-child {"));
});

// The right-hand side of a rule is checked against every element that could match it, and checking `a ~ *` marks the
// element's parent for good: from then on anything put in before the end of it restyles all of it. The launch screen's
// `.mz-splash ~ *` made every message put in above a long chat restyle the chat, long after the launch screen had gone.
const SIBLING = /[~+]\s*(?:\*|:(?!:))[^\s>+~,{]*\s*(?:,|\{)/;

test("no rule is about any sibling of something", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.equal(SIBLING.exec(css)?.[0], undefined);
  assert.ok(SIBLING.test('.mz-splash[data-state="in"] ~ * {') && !SIBLING.test(".a ~ .b {"));
});

// In WebKit (the Mac window) taking a style element away restyles the whole app: closing Settings cost 100 ms. Onboarding shows
// once, and the background effect stays up.
test("no panel brings a style element of its own, and #root is not the last thing in the page", () => {
  const dir = new URL("../src/components/", import.meta.url), own = [];
  for (const f of readdirSync(dir, { recursive: true })) if (f.endsWith(".tsx") && readFileSync(new URL(f.replaceAll("\\", "/"), dir), "utf8").includes("<style>{`")) own.push(f.split(/[\\/]/).pop());
  assert.deepEqual(own.sort(), ["BackgroundEffect.tsx", "Onboarding.tsx"]);
  assert.match(readFileSync(new URL("../index.html", import.meta.url), "utf8").replace(/<!--[\s\S]*?-->/g, ""), /<div id="root"><\/div>\s*<div hidden><\/div>/);
});

test("the chat thread is not a CSS container: WebKit restyles all of it at every new width", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.doesNotMatch(css, /\.mz-thread\s*\{[^}]*container/);
});
