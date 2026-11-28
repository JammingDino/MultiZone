// Inline citations: which tool results become sources.

import test from "node:test";
import assert from "node:assert/strict";
import { collectCitations } from "../src/lib/citations.ts";

const step = (name, result) => ({
  kind: "step",
  step: { kind: "tool", toolCall: { function: { name } }, toolResult: { content: JSON.stringify([{ type: "text", text: JSON.stringify(result) }]) } },
});

test("a page smart_fetch read is a source under its ref; a re-read or a skipped page is not (0.22.x)", () => {
  const list = collectCitations([
    // A research run's search: hits, not results, so no sources.
    step("smart_search", { query: "q", hits: [{ title: "lead", url: "https://lead.example" }] }),
    step("smart_fetch", { results: [
      { ref: 1, url: "https://a.example", title: "A" },
      { ref: 2, url: "https://b.example", title: "B" },
    ] }),
    step("smart_fetch", { results: [
      { url: "https://a.example", already_read_as: 1 },
      { url: "https://c.example", skipped: "The page budget is used up." },
      { ref: 3, url: "https://d.example", title: "D" },
    ] }),
  ]);
  assert.deepEqual(list.map((c) => [c.refs, c.url]), [[[1], "https://a.example"], [[2], "https://b.example"], [[3], "https://d.example"]]);
});
