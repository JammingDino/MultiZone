// The study tab (components/Study/StudyTab.tsx) and the blocks it shares with the chat.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(`../src/components/${f}`, import.meta.url), "utf8");
const tab = read("Study/StudyTab.tsx"), blocks = read("Renderers/StudyBlocks.tsx");

test("only a real 'not found' says a set is gone: a busy app or a dropped link doesn't", () => {
  for (const src of [tab, blocks]) assert.doesNotMatch(src, /catch\(\(\) => live && setMissing/);
  assert.match(tab, /if \(isNotFound\(e\)\) setMissing\(true\)/);
  assert.equal(blocks.match(/live && isNotFound\(e\) && setMissing\(true\)/g)?.length, 2);
});

test("an answer that wasn't saved is taken off the screen and can be given again", () => {
  assert.match(blocks, /setChoices\(\(\{ \[q\.id\]: _, \.\.\.rest \}\) => rest\);\s*reportError\("Couldn't save the answer"\)/);
});

test("a sheet's unsaved edit outlives its tab, and is never stored", () => {
  assert.match(tab, /const unsaved = new Map/);
  assert.match(tab, /useState\(!!kept\)/);
  assert.doesNotMatch(tab, /keepDraft/);
});

test("Space or Enter on a button reached by keyboard presses that button", () => {
  assert.match(tab, /byKey\.current && \(e\.key === " " \|\| e\.key === "Enter"\) && t\.closest\("button/);
});
