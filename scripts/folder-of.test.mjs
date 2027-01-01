import test from "node:test";
import assert from "node:assert/strict";
import { baseName, folderOf } from "../src/lib/folderOf.ts";

test("a file's folder, at the root of a drive too", () => {
  for (const [path, folder] of [["/a/b.txt", "/a"], ["/b.txt", "/"], ["C:\\notes.txt", "C:\\"], ["C:/notes.txt", "C:/"], ["C:\\a\\notes.txt", "C:\\a"], ["\\\\box\\share\\n.txt", "\\\\box\\share"]])
    assert.equal(folderOf(path), folder);
});

test("a path's last part, whichever way its slashes lean", () => {
  assert.equal(baseName("/a/b/notes.md"), "notes.md");
  assert.equal(baseName("C:\\Users\\x\\folder\\"), "folder");
  assert.equal(baseName("plain"), "plain");
  assert.equal(baseName("/"), "/");
});
