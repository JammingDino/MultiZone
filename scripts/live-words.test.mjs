import test from "node:test";
import assert from "node:assert/strict";
import { liveJoin, liveLast } from "../src/lib/liveWords.ts";

test("live words join what was settled with the newest guess and drop silence markers", () => {
  assert.equal(liveJoin("", "hello there"), "hello there");
  assert.equal(liveJoin("hello there", " how are you "), "hello there how are you");
  assert.equal(liveJoin("hello", "[BLANK_AUDIO]"), "hello");
  assert.equal(liveJoin("hello", ""), "hello");
});

test("live words show only the last words, from a whole word", () => {
  assert.equal(liveLast("one two three four five six", 12), "…five six");
  assert.equal(liveLast("short"), "short");
});
