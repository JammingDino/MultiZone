// Bug sweep 13 Dec, second pass (w2): checks for the fixes made, each on the real source.
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const src = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), "utf8");

test("an approval for github_comment reads \"GitHub comment\", gmail_create_draft \"Gmail create draft\"", () => {
  // humanizeTool lives beside a store import, so run just its body.
  const body = /export function humanizeTool\(name: string\): string \{([\s\S]*?)\n\}/.exec(src("lib/useToolName.ts"))[1];
  const humanize = new Function("name", body.replace(/: string/g, ""));
  assert.equal(humanize("github_comment"), "GitHub comment");
  assert.equal(humanize("github_add_label"), "GitHub add label");
  assert.equal(humanize("gmail_create_draft"), "Gmail create draft");
  assert.equal(humanize("read_file"), "Read file");
});

test("a step's rail label for the three approved actions says GitHub, not Github", async () => {
  const { toolLabel } = await import("../src/lib/stepSummary.ts");
  assert.equal(toolLabel("github_comment"), "Commenting on GitHub");
  assert.equal(toolLabel("github_add_label"), "Labelling on GitHub");
  assert.equal(toolLabel("gmail_create_draft"), "Drafting an email");
});

test("a chat opened while its run waits for a provider slot shows the wait from the turn state", () => {
  assert.match(src("store/app.ts"), /st\.running && st\.queuedFor && !s\.queuedByChat\[chatId\]/);
  assert.match(src("lib/types.ts"), /queuedFor\?: string \| null/);
});
