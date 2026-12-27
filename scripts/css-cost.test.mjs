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

// React 19 sets the HTML again whenever it is given a new object, the same text or not: a diagram (with a style sheet of its
// own) was read again at every move of the pointer, and three times over each time a card showed it.
test("raw HTML is handed over in an object that is kept", () => {
  const dir = new URL("../src/", import.meta.url), fresh = readdirSync(dir, { recursive: true }).filter((f) => f.endsWith(".tsx") && /dangerouslySetInnerHTML=\{\{/.test(readFileSync(new URL(f.replaceAll("\\", "/"), dir), "utf8")));
  assert.deepEqual(fresh, []);
});

// An element with a registered variable that isn't inherited (Tailwind's outline-none, ring-*, shadow-*) has everything in it
// styled again when its own style changes: 37 ms for a board of 30 cards, each time the keys came or went.
test("the board itself sets none of Tailwind's variables", () => {
  const own = /className=\{`(overflow-clip [^`]*)`\}/.exec(readFileSync(new URL("../src/components/Board/BoardTab.tsx", import.meta.url), "utf8"))?.[1];
  assert.ok(own);
  assert.doesNotMatch(own, /(?:^|[\s:"])(?:outline-|ring|shadow|border-(?!0)|translate|scale|rotate|blur|leading-|tracking-|font-)/);
});

// `::highlight(x)` with nothing before it is for every element, so the browser works out a second style for each, highlighted or
// not: the two for Find in a chat were a third of what styling anything cost (T388).
test("a highlight is only for where it is used", () => {
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, ""), BARE = /(?:^|[,}])\s*::highlight\(/;
  assert.match(css, /::highlight\(/);
  assert.doesNotMatch(css, BARE);
  assert.ok(BARE.test("a { }\n::highlight(x) {") && !BARE.test("a { }\n[data-finding] ::highlight(x) {"));
});

// Tailwind 4 moves things with `translate`, `scale` and `rotate`, not `transform`: a list of properties with only `transform` in
// it moved nothing, and the phone's sidebar jumped into place (T395). `width` lays the page out again on every frame.
test("what moves is named by the property that moves it, and nothing glides by its width", () => {
  const dir = new URL("../src/", import.meta.url), bad = [];
  for (const f of readdirSync(dir, { recursive: true })) {
    if (!f.endsWith(".tsx")) continue;
    for (const [list] of readFileSync(new URL(f.replaceAll("\\", "/"), dir), "utf8").matchAll(/\btransition-\[[^\]]*\]/g)) if (/\btransform\b|\bwidth\b/.test(list)) bad.push(`${f}: ${list}`);
  }
  assert.deepEqual(bad, []);
  const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
  assert.match(css, /transition-property: background-color, border-color, color, opacity, transform, translate, scale, rotate/);
});

test("a scroll that slides asks first whether movement is wanted", () => {
  const dir = new URL("../src/", import.meta.url);
  const bare = readdirSync(dir, { recursive: true }).filter((f) => /\.tsx?$/.test(f) && /behavior:\s*"smooth"/.test(readFileSync(new URL(f.replaceAll("\\", "/"), dir), "utf8")));
  assert.deepEqual(bare, []);
});
