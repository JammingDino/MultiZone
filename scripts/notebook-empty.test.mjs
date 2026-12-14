// What's New's "New notebook" reuses a blank notebook; one with audio, lines or entries is not blank.
import test from "node:test";
import assert from "node:assert/strict";
import { isEmptyNotebook } from "../src/lib/notebookEmpty.ts";

const nb = { status: "new", hasAudio: false, segments: [], entries: [] };

test("blank is blank; audio, lines, entries or a later status are not", () => {
  assert.equal(isEmptyNotebook(nb), true);
  assert.equal(isEmptyNotebook({ ...nb, hasAudio: true }), false);
  assert.equal(isEmptyNotebook({ ...nb, segments: [{}] }), false);
  assert.equal(isEmptyNotebook({ ...nb, entries: [{}] }), false);
  assert.equal(isEmptyNotebook({ ...nb, status: "ready" }), false);
});
