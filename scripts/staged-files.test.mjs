import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dropStaged, edits, orphanedEdits, pastedPictures, savingEdits, stage, stagedOf, watchStaged } from "../src/lib/stagedFiles.ts";

const src = (p) => readFileSync(new URL(`../src/${p}`, import.meta.url), "utf8");

test("a box's files outlive the box, and a file still being read lands when it is gone", () => {
  let told = 0;
  const stop = watchStaged(() => told++);
  assert.equal(stagedOf("a"), stagedOf("b"), "nothing attached is one same list, or the box would redraw for ever");
  stage("a", [{ id: "1", fileName: "x.pdf", fileType: "pdf", payload: [], progress: { page: 0, total: 0 } }]);
  stop(); // the box went: an approval card took its place
  stage("a", (p) => p.map((x) => ({ ...x, payload: ["page"], progress: undefined })));
  assert.deepEqual(stagedOf("a")[0].payload, ["page"]);
  assert.equal(told, 1);
  edits.set("edit:a:m", { words: "half made", was: "" });
  edits.set("edit:b:m", { words: "another chat's", was: "" });
  dropStaged((box) => box === "a" || box.split(":")[1] === "a");
  assert.deepEqual(stagedOf("a"), []);
  assert.deepEqual([...edits.keys()], ["edit:b:m"], "a deleted chat's edits go too");
  assert.match(src("lib/remote/transport.ts"), /signOutThisBrowser[\s\S]{0,800}dropStaged\(\(\) => true\)/);
});

const clip = (types, text, files) => ({
  types, getData: (t) => (t === "text/plain" ? text : ""),
  items: files.map((f) => ({ type: f.type, getAsFile: () => f })),
});
const png = (name) => new File(["x"], name, { type: "image/png" });

test("words copied from a sheet or a page paste as words; pictures and copied files attach, all of them", () => {
  assert.equal(pastedPictures(clip(["text/plain", "text/html", "Files"], "1\t2", [png("image.png")])).length, 0);
  assert.equal(pastedPictures(clip(["text/html", "Files"], "", [png("image.png")])).length, 1, "a picture copied from a page");
  const two = pastedPictures(clip(["text/plain", "Files"], "a.png", [png("a.png"), png("image.png"), png("image.png")]), 7);
  assert.deepEqual(two.map((f) => f.name), ["a.png", "pasted-7-2.png", "pasted-7-3.png"]);
});

test("words typed in an edit come back when its message goes, in view or not", () => {
  edits.clear();
  edits.set("edit:c:gone", { words: " new words ", was: "old" });
  edits.set("edit:c:same", { words: "old", was: "old" });
  edits.set("edit:c:kept", { words: "typing", was: "old" });
  edits.set("edit:c:sent", { words: "being saved", was: "old" });
  savingEdits.add("edit:c:sent");
  assert.deepEqual(orphanedEdits("c", (id) => id === "kept"), ["new words"]);
  assert.deepEqual([...edits.keys()], ["edit:c:kept", "edit:c:sent"]);
  assert.deepEqual(orphanedEdits("c", () => true), []);
  savingEdits.clear();
});
