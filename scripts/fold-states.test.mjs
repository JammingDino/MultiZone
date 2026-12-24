// What opens and closes in an answer says so to a screen reader, and a failed load is asked for once (Message/).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (f) => readFileSync(new URL(`../src/components/Message/${f}`, import.meta.url), "utf8");

test("every fold in an answer has aria-expanded", () => {
  for (const f of ["CitationSources.tsx", "StackTrace.tsx", "visuals/AgentVisual.tsx", "visuals/HttpVisual.tsx", "visuals/Shaped.tsx"]) {
    const src = read(f);
    const folds = src.match(/onClick=\{\(\) => set(?:Open|Expanded|ShowAll|OpenTranscript)\(/g)?.length;
    assert.equal(src.match(/aria-expanded=/g)?.length, folds, f);
  }
});

test("the agents' tree is not read again because reading it failed", () => {
  assert.match(read("StackTrace.tsx"), /\}, \[open, chatId, spawned\]\);/);
});

test("an answered question and a plan's steps say how they stand in words", () => {
  const drawn = (f) => readFileSync(new URL(`../src/components/Renderers/${f}`, import.meta.url), "utf8");
  assert.match(drawn("StudyBlocks.tsx"), /role="status" className="sr-only">\s*\{done && \(chosen === q\.answerIndex/);
  assert.match(drawn("PlanBlock.tsx"), /className="sr-only"> \(\{s\.status/);
});
