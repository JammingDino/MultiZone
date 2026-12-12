import test from "node:test";
import assert from "node:assert/strict";
import { zoneGuestTools, setZoneGuestTools, allowedFolders, addAllowedFolder, removeAllowedFolder, folderProblem } from "../src/lib/zoneGuestSandbox.ts";

test("guest tools: no key follows the app; empty list is no tools; null clears", () => {
  assert.equal(zoneGuestTools("{}"), null);
  const c = setZoneGuestTools('{"a":1}', []);
  assert.deepEqual(zoneGuestTools(c), []);
  assert.equal(JSON.parse(c).a, 1);
  assert.equal(setZoneGuestTools(c, null), '{"a":1}');
});
test("folders: add, no duplicates, trailing slash trimmed, remove drops the key", () => {
  let c = addAllowedFolder("{}", " /Volumes/out/ ");
  c = addAllowedFolder(c, "/Volumes/out");
  assert.deepEqual(allowedFolders(c), ["/Volumes/out"]);
  assert.equal(removeAllowedFolder(c, "/Volumes/out"), "{}");
});
test("folder checks", () => {
  assert.ok(folderProblem("out"));
  assert.ok(folderProblem("/"));
  assert.equal(folderProblem("/Volumes/x"), null);
  assert.equal(folderProblem("C:\\work"), null);
});
test("broken JSON is left alone", () => {
  assert.equal(addAllowedFolder("{oops", "/a/b"), "{oops");
  assert.equal(zoneGuestTools("{oops"), null);
});
