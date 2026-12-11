// Speakable chunks (`src/lib/speechChunks.ts`): first sentence out first, long runs split.
import test from "node:test";
import assert from "node:assert/strict";
import { cleanForSpeech, drainSentences } from "../src/lib/speechChunks.ts";

test("sentences come out one by one; the unfinished tail waits unless forced", () => {
  assert.deepEqual(drainSentences("One. Two! Thr", false), [["One.", "Two!"], "Thr"]);
  assert.deepEqual(drainSentences("One. Two! Thr", true), [["One.", "Two!", "Thr"], ""]);
});

test("a long sentence with no stop is split at a space", () => {
  const [out] = drainSentences(("word ".repeat(120)).trim(), true);
  assert.ok(out.length > 1 && out.every((c) => c.length <= 245));
});

test("markdown is stripped before speaking", () => {
  assert.equal(cleanForSpeech("# Hi\n\n**bold** [link](http://x) `c`"), "Hi. bold link c");
  assert.match(cleanForSpeech("a\n```js\nx\n```\nb"), /code omitted/);
});

test("a code block is never cut or read; an unfinished one waits", () => {
  const t = "Try:\n```js\nconsole.log(1.5);\n```\nDone.";
  const [out] = drainSentences(t, true);
  assert.equal(out.map(cleanForSpeech).join(" "), "Try: (code omitted) Done.");
  assert.deepEqual(drainSentences("Hi. ```js\nx.y();", false), [["Hi."], "```js\nx.y();"]);
  assert.equal(cleanForSpeech("a\n```js\nx"), "a. (code omitted)");
});

test("list items are read one by one without doubled stops", () => {
  assert.equal(cleanForSpeech("Steps:\n- one\n- two.\n\nEnd"), "Steps: one. two. End");
});
