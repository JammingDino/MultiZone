import { test } from "node:test";
import assert from "node:assert/strict";
import { barePaths, breakable, cut, inOrder, isolated, startsRtl } from "../src/lib/scripts.ts";
import { askedOf, askTitle, callText } from "../src/components/Message/visuals/families.ts";

test("a cut never splits a letter from its marks, or an emoji", () => {
  assert.equal(cut("abc👨‍👩‍👧‍👦", 6), "abc");
  assert.equal(cut("ab👍🏽", 4), "ab");
  assert.equal(cut("कि", 1), "");
  assert.equal(cut("e\u0301x", 1), "");
  assert.equal(cut("short", 10), "short");
});

test("a right-to-left name keeps its place; a command keeps its order", () => {
  assert.equal(isolated("notes.txt"), "notes.txt");
  assert.equal(isolated("a\u202Eb"), "\u2068a\u202Eb\u2069");
  assert.equal(isolated("א\u2069\u202Eב"), "\u2068א\u202Eב\u2069");
  assert.equal(isolated("א/ב.txt", true), "\u2066א\u200E/ב.txt\u2069");
  assert.equal(inOrder("ls א ב"), "ls \u2068א\u2069 \u2068ב\u2069");
  assert.equal(inOrder("ls a b"), "ls a b");
  assert.ok(startsRtl("`(2) שלום") && !startsRtl("src/ראשי"));
});

test("a name in an approval's heading is cut when long, in any script", () => {
  const mark = "\u0301", heading = (name) => askTitle("read", JSON.stringify({ path: `/a/${name}` }));
  assert.equal(heading("कि".repeat(60)), `Read “${"कि".repeat(24)}…${"कि".repeat(14)}”`);
  assert.ok(heading(`e${mark.repeat(5000)}.txt`).length < 50);
});

test("lines wrap inside Japanese and Thai, between words elsewhere", () => {
  assert.deepEqual(breakable("two words"), ["two ", "words"]);
  const ja = "今日は「東京」に行きました。";
  assert.equal(breakable(ja).join(""), ja);
  assert.ok(breakable(ja).length > 3 && breakable(ja).every((p) => !/^[。」]/.test(p) && !/「$/.test(p)));
  assert.ok(breakable("ภาษาไทยไม่มีการเว้นวรรค").length > 3);
});

test("a bare path in Hebrew or Arabic is set apart, and only there", () => {
  assert.deepEqual(barePaths("في /usr/local/bin."), ["في ", "/usr/local/bin", "."]);
  assert.deepEqual(barePaths("בקובץ src/a.ts ו ~/x/ ב C:\\a\\b"), ["בקובץ src/a.ts ו ", "~/x/", " ב ", "C:\\a\\b", ""]);
  assert.deepEqual(barePaths("run /usr/bin"), ["run /usr/bin"]);
});

test("an approval keeps a right-to-left file name, command and app's reason in their places", () => {
  assert.equal(askTitle("read", JSON.stringify({ path: "/a/חשבון.txt" })), "Read “\u2066חשבון.txt\u2069”");
  assert.equal(callText("bash", { command: "ls א ב" }), "ls \u2068א\u2069 \u2068ב\u2069");
  assert.equal(askedOf("read", JSON.stringify({ path: "a", submits: "Opens “\u2068א\u2069”" })).said, "Opens “\u2068א\u2069”");
});
