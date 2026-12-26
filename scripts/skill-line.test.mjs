import { test } from "node:test";
import assert from "node:assert/strict";
import { nameRank, skillLine, skillNeeds } from "../src/lib/skillFile.ts";

test("a skill's model-facing description reads as one short line", () => {
  for (const [from, to] of [
    ["Use when the question is about MultiZone — the app this conversation is in — whether the user names it or not.", "About MultiZone"],
    ["Use when the user asks for structured data, an API-shaped response. Load this to return strict JSON.", "Structured data, an API-shaped response"],
    ["Turn arbitrary text — an article, notes — into a faceless explainer video: there is no site.", "Turn arbitrary text into a faceless explainer video"],
    ["How to write commit messages (Conventional Commits with type(scope) prefixes) for a project. Use whenever committing.", "How to write commit messages for a project"],
    ["Helps users find skills when they ask how.", "Helps users find skills"],
    ["Version 2.0 notes", "Version 2.0 notes"],
    ["", ""],
  ]) assert.equal(skillLine(from), to);
});

test("a new skill needs a name, when to use it, and what to do", () => {
  const s = { name: "notes", description: "Use for release notes", content: "List what changed." };
  assert.equal(skillNeeds(s), null);
  assert.deepEqual(["name", "description", "content"].map((k) => skillNeeds({ ...s, [k]: " " })), ["Give it a name.", "Say when an agent should use it.", "Write its instructions."]);
});

test("typing / puts the names that start with the words first", () => {
  const names = ["embedded-captions", "notes for a bed", "other", "Bed notes"];
  assert.deepEqual(names.sort((a, b) => nameRank(a, "bed") - nameRank(b, "bed")), ["Bed notes", "notes for a bed", "embedded-captions", "other"]);
});
