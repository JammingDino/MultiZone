// Copy and paste between a board and the system clipboard (`src/lib/boardClip.ts`).
import test from "node:test";
import assert from "node:assert/strict";
import { clipWords, isOurs, readClip, wrapWords } from "../src/lib/boardClip.ts";

const item = (data) => ({ types: Object.keys(data), getType: async (t) => new Blob([data[t]], { type: t }) });
const no = async () => { throw new Error("NotAllowedError"); };

test("a screenshot is read as a picture, also when words came with it", async () => {
  const r = await readClip({ read: async () => [item({ "text/plain": "x", "image/png": "png" })], readText: no });
  assert.equal(r.image.type, "image/png");
});

test("words are read, by readText alone when read() is refused", async () => {
  assert.deepEqual(await readClip({ read: async () => [item({ "text/plain": "hi" })], readText: no }), { text: "hi" });
  assert.deepEqual(await readClip({ read: no, readText: async () => "hi" }), { text: "hi" });
});

test("empty is not the same as not allowed to look", async () => {
  assert.deepEqual(await readClip({ read: async () => [], readText: no }), {});
  assert.deepEqual(await readClip({ read: no, readText: no }), { blocked: true });
  assert.deepEqual(await readClip(undefined), { blocked: true }, "a page over plain http has no clipboard");
});

test("items copied on a board are known again after Windows has changed the line ends", () => {
  const put = clipWords([{ t: "text", s: "one\ntwo" }, { t: "note", s: "three" }]);
  assert.equal(put, "one\ntwo\nthree");
  assert.ok(isOurs("one\r\ntwo\r\nthree", put));
  assert.ok(!isOurs("something newer", put));
  assert.ok(!isOurs("", ""), "nothing copied on a board yet");
  assert.equal(clipWords([{ t: "stroke" }, { t: "stroke" }]), "[2 board items]");
});

test("long pasted lines wrap at words; short ones and their indents stay", () => {
  const out = wrapWords(`  indented\n${"word ".repeat(40)}`).split("\n");
  assert.equal(out[0], "  indented");
  assert.ok(out.length > 3 && out.every((l) => l.length <= 60));
  assert.equal(wrapWords("x".repeat(200)), "x".repeat(200), "a long link is left whole");
});
