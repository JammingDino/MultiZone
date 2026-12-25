// A file or a study sheet saved over a bad link: the save lands, its answer doesn't, and more is typed before the next one (T333).
import test from "node:test";
import assert from "node:assert/strict";
import { baseOf, saveText } from "../src/lib/unheardText.ts";

/** A file on the computer. `drop`: answers lost before the link is back, the read that follows a failed save included. */
function disk(content, drop = 0) {
  const f = { content, modifiedMs: 1 }, down = { drop };
  const answer = () => { if (down.drop-- > 0) throw new Error("Failed to fetch"); return { ...f }; };
  const write = (text) => async (at) => {
    if (at !== null && at !== f.modifiedMs) throw new Error("409");
    f.content = text; f.modifiedMs++;
    return answer();
  };
  return { f, save: (text, at, tried, failed = () => {}) => saveText({ read: async () => answer(), write: write(text) }, text, at, tried, failed) };
}

test("a file's next save goes over its own unheard one, a change back too", async () => {
  for (const next of ["one two three", "one"]) {
    const d = disk("one", 2), heard = [];
    await assert.rejects(d.save("one two", 1, [], (now) => heard.push(now)));
    assert.deepEqual([d.f.content, heard], ["one two", [null]]);
    assert.equal((await d.save(next, 1, ["one two"])).content, next);
    assert.equal(d.f.content, next);
  }
});

test("a file changed by something else is still not written over", async () => {
  const d = disk("one"), heard = [];
  d.f.content = "theirs"; d.f.modifiedMs = 5;
  await assert.rejects(d.save("mine", 1, ["one two"], (now) => heard.push(now.content)), /409/);
  assert.deepEqual([d.f.content, heard], ["theirs", ["theirs"]]);
});

test("a sheet's next save starts from its own unheard one, and keeps what was added below", () => {
  assert.equal(baseOf("A\nmore", "A", ["A\nmore"]), "A\nmore");
  assert.equal(baseOf("A\nmore\n\nAdded", "A", ["A\nmore"]), "A\nmore");
  assert.equal(baseOf("A", "A\nB", ["A"]), "A"); // it took lines away
  assert.equal(baseOf("A\n\nAdded", "A", ["A\nmore"]), "A"); // it never landed
  assert.equal(baseOf("Rewritten", "A", ["A\nmore"]), "A"); // the app refuses this one
});
