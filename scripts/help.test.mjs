// The in-app help (`src/help/help.md`): split into topics and searchable. The same file feeds `GET /api/help` (Rust test in help.rs).
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fold, splitAtFound } from "../src/lib/foldText.ts";

// help.ts imports the markdown with Vite's ?raw; here the same text is read from disk and run through its logic.
const md = readFileSync(new URL("../src/help/help.md", import.meta.url), "utf8");
const src = readFileSync(new URL("../src/lib/help.ts", import.meta.url), "utf8").replace(/^import .*\n/, `const helpMd = ${JSON.stringify(md)};\n`).replace(/^import .*foldText.*\n/m, "").replace(/export (interface [^\n]*)\n/, "").replace(/export /g, "");
const { HELP_TOPICS, helpLine, searchHelp } = new Function("fold", "splitAtFound", src.replace(/: HelpTopic\[\]/g, "").replace(/\((t): string\)/g, "($1)").replace(/: string(\[\])?/g, "").replace(/: HelpTopic\b/g, "").replace(/: HelpTopic\[\] = HELP_TOPICS/g, " = HELP_TOPICS") + "\nreturn { HELP_TOPICS, helpLine, searchHelp };")(fold, splitAtFound);

test("every topic has a title, an id and text", () => {
  assert.ok(HELP_TOPICS.length >= 9);
  for (const t of HELP_TOPICS) assert.ok(t.id && t.title && t.body.length > 20, t.title);
  assert.equal(HELP_TOPICS[0].id, "zones");
});
test("search needs every word and ignores case", () => {
  assert.deepEqual(searchHelp("TAILSCALE pairing").map((t) => t.id), ["phone-and-pairing"]);
  assert.equal(searchHelp("").length, HELP_TOPICS.length);
  assert.equal(searchHelp("zzzz-nothing").length, 0);
});
test("what a new person looks for has an answer", () => {
  for (const [q, id] of [["api key", "models-and-keys"], ["attach file drag", "files-in-a-chat"], ["new project folder", "projects"], ["remember", "memory"], ["skill instructions", "skills"], ["tool server", "tool-servers"]])
    assert.ok(searchHelp(q).some((t) => t.id === id), q);
});
test("a match shows its topic from the sentence that says it, with the words cut out", () => {
  const t = { id: "a", title: "A", body: "First one. **Undo** puts it (back). Undo twice.\n\nLast." };
  assert.deepEqual(helpLine(t, "undo (BACK)"), ["", "Undo", " puts it ", "(back)", ". ", "Undo", " twice. Last."]);
  assert.deepEqual(helpLine(t, "zebra"), ["First one. Undo puts it (back). Undo twice. Last."]); // only its title says it: from the start
  for (const x of HELP_TOPICS) assert.ok(helpLine(x, "the").join("").length > 3, x.title);
});

test("an accent typed as two characters finds its topic, and the mark stays on its letter", () => {
  const topics = [{ id: "a", title: "Cafe\u0301", body: "Un cafe\u0301 noir." }];
  assert.equal(searchHelp("café", topics).length, 1);
  assert.deepEqual(helpLine(topics[0], "café"), ["Un ", "cafe\u0301", " noir."]);
});
