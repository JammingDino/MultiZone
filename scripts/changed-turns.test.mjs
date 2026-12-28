import { test } from "node:test";
import assert from "node:assert/strict";
import { changedTurns } from "../src/lib/changedTurns.ts";

test("an answer carried on after Stop or a close offers undo for each part of it", () => {
  const cp = (turnId, messageId, createdAt, label = "write") => ({ id: `cp-${turnId}`, turnId, messageId, createdAt, label });
  const set = (turnId, messageId, createdAt) => ({ turnId, messageId, createdAt });
  // Newest first, as the app lists them. A turn's checkpoint and its list of files may hang on different messages of it.
  const cps = [cp("mark", "m4", 9, "rewind"), cp("other", "x", 8), cp("two", "m4", 5), cp("one", "m2", 2), cp("none", null, 1)];
  const sets = [set("two", "m3", 6), set("command", "m4", 7), set("one", "m1", 3)];
  const got = changedTurns(["m1", "m2", "m3", "m4"], cps, sets).map((t) => [t.turnId, t.checkpoint?.id, t.changeSet?.turnId]);
  assert.deepEqual(got, [["one", "cp-one", "one"], ["two", "cp-two", "two"], ["command", undefined, "command"]]);
  assert.deepEqual(changedTurns(["m1"]), []);
});
