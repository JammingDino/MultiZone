// The app's own right-click menu (0.22): what it offers where nothing more specific has one.

import test from "node:test";
import assert from "node:assert/strict";
import { contextItems } from "../src/lib/contextMenu.ts";

const base = { editable: false, readOnly: false, hasSelection: false, hasText: false, link: false };

test("a text field offers cut, copy and paste around its selection", () => {
  assert.deepEqual(contextItems({ ...base, editable: true, hasSelection: true, hasText: true }), ["cut", "copy", "paste", "selectAll"]);
  assert.deepEqual(contextItems({ ...base, editable: true }), ["paste"]);
  assert.deepEqual(contextItems({ ...base, editable: true, hasText: true }), ["paste", "selectAll"]);
});

test("a read-only field can be copied from, never changed", () => {
  assert.deepEqual(contextItems({ ...base, editable: true, readOnly: true, hasSelection: true, hasText: true }), ["copy", "selectAll"]);
});

test("on the page, a selection or a link; with neither, the app's own ways in", () => {
  assert.deepEqual(contextItems({ ...base, hasSelection: true }), ["copy"]);
  assert.deepEqual(contextItems({ ...base, hasSelection: true, link: true }), ["copy", "copyLink"]);
  assert.deepEqual(contextItems(base), ["newChat", "palette", "settings"]);
});
