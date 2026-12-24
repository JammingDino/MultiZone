// Inline citations: which tool results become sources.

import test from "node:test";
import assert from "node:assert/strict";
import { collectCitations, matchedCitations } from "../src/lib/citations.ts";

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

test("a read is marked as a read, a local search hit is not, so Sources can say \"files read\"", () => {
  const list = collectCitations([
    step("read", { source: "/repo/src/cli.ts", ref: 1 }),
    step("search_local_files", { results: [{ ref: 2, source: "docs/a.md" }] }),
  ]);
  assert.deepEqual(list.map((c) => [c.path, c.read]), [["/repo/src/cli.ts", true], ["docs/a.md", undefined]]);
});

test("a team lead's split result makes its parts' pages sources under their numbers (0.23.3)", () => {
  const text = "The 2 parts are back. Their pages are numbered for your answer below: cite them as [n].\n\n## Part 1: UK\n- grants [1]\n\n## Pages\n[1] Boiler Upgrade Scheme — https://gov.uk/bus\n[2]  — https://kfw.de/458\n[x] not a page — https://no.example";
  const list = collectCitations([
    { kind: "step", step: { kind: "tool", toolCall: { function: { name: "research_split" } }, toolResult: { content: JSON.stringify([{ type: "text", text }]) } } },
    step("smart_fetch", { results: [{ ref: 3, url: "https://lead.example", title: "Lead" }] }),
  ]);
  assert.deepEqual(list.map((c) => [c.index, c.refs, c.url, c.title]), [
    [1, [1], "https://gov.uk/bus", "Boiler Upgrade Scheme"],
    [2, [2], "https://kfw.de/458", "kfw.de"],
    [3, [3], "https://lead.example", "Lead"],
  ]);
});

test("a part's page title with a line break keeps its chip (sweep 7)", () => {
  const text = "The 2 parts are back.\n## Pages\n[1] Heat pumps:\n  a guide — https://a.example/hp\n[2] Grants — https://b.example/g";
  const list = collectCitations([
    { kind: "step", step: { kind: "tool", toolCall: { function: { name: "research_split" } }, toolResult: { content: JSON.stringify([{ type: "text", text }]) } } },
  ]);
  assert.deepEqual(list.map((c) => [c.index, c.url, c.title]), [
    [1, "https://a.example/hp", "Heat pumps: a guide"],
    [2, "https://b.example/g", "Grants"],
  ]);
});

test("a page smart_crawl read is a source under its ref; a page that failed is not (sweep 34)", () => {
  const list = collectCitations([
    step("smart_search", { results: [{ ref: 1, url: "https://s.example", title: "S" }] }),
    step("smart_crawl", { seed: "https://site.example/", pages: [
      { ref: 2, url: "https://site.example/", title: "Root" },
      { ref: 3, url: "https://site.example/missing", error: "HTTP 404 — page not found." },
      { ref: 4, url: "https://site.example/a", title: "A" },
    ] }),
    step("smart_fetch", { results: [{ ref: 5, url: "https://gone.example", error: "HTTP 410 — page not found." }] }),
  ]);
  assert.deepEqual(list.map((c) => [c.refs, c.url]), [[[1], "https://s.example"], [[2], "https://site.example/"], [[4], "https://site.example/a"]]);
});

test("a number in brackets inside code is no citation", () => {
  const pool = [{ index: 1, refs: [1], kind: "web", title: "A", url: "https://a.test" }];
  const said = (text) => matchedCitations(pool, [{ kind: "text", text }]).length;
  assert.equal(said("Use `args[1]`:\n```js\nargs[1]\n```"), 0);
  assert.equal(said("It is so [1]."), 1);
});
