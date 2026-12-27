import test from "node:test";
import assert from "node:assert/strict";
import { maxZoom } from "../src/lib/diagramZoom.ts";

test("a very wide diagram can be read, an ordinary one zooms as before (T426)", () => {
  assert.ok(maxZoom(6000, 600) >= 10); // its own size is 10x fit-to-width: reachable, and beyond
  assert.equal(maxZoom(1500, 600), 6);
  assert.equal(maxZoom(0, 600), 6); // not laid out yet
});
