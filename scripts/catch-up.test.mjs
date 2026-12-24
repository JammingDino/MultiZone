import test from "node:test";
import assert from "node:assert/strict";
import { caughtUp, withPiece } from "../src/lib/catchUp.ts";

const fresh = (messageId) => ({ messageId, content: "", reasoning: "" });
const add = (live, ...pieces) => pieces.reduce((l, [delta, at]) => withPiece(l, "content", delta, at), live);
const w = (messageId, content, reasoning = "") => ({ zoneId: null, messageId, content, reasoning });

test("a piece lost to a dropped link is a gap, not glued shut, and is filled in", () => {
  const cut = add(fresh("m"), ["one ", 0], ["two ", 4], ["four ", 14], ["five ", 19]);
  assert.equal(cut.content, "one two ");
  assert.equal(cut.ahead.length, 1, "what comes after waits, in one piece");
  // The computer was asked before "five" was written: what came since goes on after what it says.
  const back = caughtUp(cut, w("m", "one two three four "));
  assert.equal(back.content, "one two three four five ");
  assert.equal(back.ahead, undefined);
  assert.equal(add(back, ["six", 24]).content, "one two three four five six");
});

test("a chat opened part-way through starts with the beginning", () => {
  const joined = add(fresh("joined:c"), ["the end.", 10]);
  assert.equal(joined.content, "");
  const all = caughtUp(joined, w("m", "And so to the end.", "Let me see."));
  assert.deepEqual([all.messageId, all.content, all.reasoning], ["m", "And so to the end.", "Let me see."]);
});

test("said twice is shown once, and the link going again in between waits again", () => {
  const live = caughtUp(fresh("joined:c"), w("m", "one two "));
  assert.equal(add(live, ["two ", 4], ["three", 8]).content, "one two three");
  const twice = caughtUp(add(live, ["four", 14], ["six", 23]), w("m", "one two three four"));
  assert.equal(twice.content, "one two three four");
  assert.equal(twice.ahead.length, 1);
});

test("nothing missing changes nothing, and a later step does not take the last one's words", () => {
  const live = add(fresh("m"), ["one two", 0]);
  assert.equal(caughtUp(live, w("m", "one")), live);
  assert.equal(caughtUp(live, w("n", "new")), live, "an answer from before this step began");
  assert.equal(caughtUp(add(live, ["er", 20]), w("n", "and the lat")).content, "and the lat", "the gap reached into the next step");
  assert.equal(add(fresh("m"), ["old ", undefined], ["app", undefined]).content, "old app");
});
