// What is said into a message box is not lost: a card in the box's place, words typed before (Chat/useDictation.tsx).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(`../src/components/Chat/${f}`, import.meta.url), "utf8");

test("a card in the box's place ends the recording and keeps its words, rather than throwing it away", () => {
  assert.match(read("ChatPanel.tsx"), /cardIn=\{cardIn\}/);
  assert.match(read("useDictation.tsx"), /cardIn\?\.current === cancelKey\) \{[^}]*\};\s*void endDictation\(\);/);
});

test("a send stops when what was said couldn't be read, and the home screen makes no chat of nothing", () => {
  assert.equal(read("InputBar.tsx").match(/finishForSend\(\).*;\n\s*if \(dictated === false\) return;/g)?.length, 2);
  assert.match(read("HomeScreen.tsx"), /if \(dictated === false\) return;\n\s*if \(!\(dictated \?\? text\)\.trim\(\) && pending\.length === 0\) return;/);
});

test("conversation mode sends what the box reads, not only the new words", () => {
  const src = read("useDictation.tsx");
  assert.equal(src.match(/onCommit\(composed\)/g)?.length, 2);
  assert.doesNotMatch(src, /onCommit\(final\)/);
});
