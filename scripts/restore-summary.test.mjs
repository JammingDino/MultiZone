import test from "node:test";
import assert from "node:assert/strict";
import { restoreSummary } from "../src/lib/restoreSummary.ts";
import { filesAndFolders, under } from "../src/lib/filesAndFolders.ts";
import { changesAfter } from "../src/lib/changesAfter.ts";

test("a file changed over two turns is one file, not two", () => {
  const r = (path, outcome) => ({ files: [{ path, outcome }] });
  assert.equal(restoreSummary([r("a", "restored"), r("a", "restored")]), "1 restored");
  assert.equal(restoreSummary([r("a", "restored"), r("a", "deleted")]), "1 deleted");
  assert.equal(restoreSummary([r("a", "conflict"), r("a", "unchanged"), r("b", "restored")]), "1 conflict, 1 restored");
  assert.equal(restoreSummary([]), "Nothing to change.");
});

test("a folder is counted as one", () => {
  const of = (...paths) => filesAndFolders(paths.map((displayPath) => ({ displayPath })));
  assert.deepEqual([of("a"), of("a", "b/c"), of("b/"), of("a", "b/", "b/c/"), of()], ["1 file", "2 files", "1 folder", "1 file and 2 folders", "0 files"]);
});

test("a folder is shown from the working folder, on Windows too", () => {
  assert.equal(under("C:/work/tides/", "C:\\work\\tides\\new\\sub/"), "new/sub/");
  assert.equal(under("/work/tides/", "/work/tides/new/"), "new/");
  for (const [root, path] of [["/work/tides/", "/work/tides/"], ["/work/tides/", "/other/new/"], ["", "C:\\new/"]]) assert.equal(under(root, path), path);
});

test("History counts every change a rewind would take back", () => {
  const messages = [{ id: "a", createdAt: 10 }, { id: "b", createdAt: 20 }, { id: "c", createdAt: 30 }];
  const cp = (id, messageId, createdAt, label = "edit") => ({ id, messageId, createdAt, label, files: [] });
  const checkpoints = [
    cp("of c", "c", 29),
    cp("of b", "b", 21), // b's own, though made after b was
    cp("applied from the queue", null, 25, "write"),
    cp("earlier", null, 15, "write"),
    cp("its message was deleted", "gone", 40),
    { ...cp("made beside messages dated ahead", null, 1), place: 26 },
    cp("mark", "b", 50, "rewind"),
    cp("undo", null, 50, "revert"),
  ];
  const at = (id) => changesAfter(checkpoints, messages, id).map((c) => c.id);
  assert.deepEqual(at("b"), ["of c", "applied from the queue", "its message was deleted", "made beside messages dated ahead"]);
  assert.deepEqual(at("c"), ["its message was deleted"]);
  assert.deepEqual([at("not loaded"), changesAfter(undefined, messages, "b"), changesAfter(checkpoints, undefined, "b")], [[], [], []]);
});
